use super::{
    parse_key, shortcut_id, AppHandle, BTreeMap, Desired, Manager, ShortcutRuntime, NO_PORTAL,
};
use ashpd::desktop::global_shortcuts::{BindShortcutsOptions, GlobalShortcuts, NewShortcut};
use ashpd::desktop::{CreateSessionOptions, Session};
use futures_channel::mpsc::UnboundedReceiver;
use futures_util::future::{select, Either};
use futures_util::stream::{self, BoxStream};
use futures_util::StreamExt;
use std::future::{pending, ready};
use std::pin::pin;
use std::time::Duration;

/// Pause before the portal is asked again after it failed. It doubles up to
/// the longest one, so a desktop without the portal is hardly bothered.
const FIRST_RETRY: Duration = Duration::from_secs(10);
const LONGEST_RETRY: Duration = Duration::from_secs(300);

pub(super) fn next_retry(last: Option<Duration>) -> Duration {
    last.map_or(FIRST_RETRY, |last| (last * 2).min(LONGEST_RETRY))
}

#[derive(Debug)]
pub(super) enum Next {
    Changed(BTreeMap<String, Desired>),
    Retry,
    PortalGone,
    Ended,
}

/// An item each time the portal ends, as in an update or a crash. The next one
/// knows neither the app nor its session.
async fn portal_ends(portal: &GlobalShortcuts) -> BoxStream<'static, ()> {
    match portal.receive_owner_changed().await {
        Ok(owners) => owners
            .filter(|owner| ready(owner.is_none()))
            .map(|_| ())
            .chain(stream::pending())
            .boxed(),
        Err(error) => {
            tracing::warn!("could not watch the shortcuts portal: {error}");
            stream::pending().boxed()
        }
    }
}

/// Wait for a change of the shortcuts, for the end of the portal, or for
/// `retry` when the portal failed.
pub(super) async fn next(
    receiver: &mut UnboundedReceiver<BTreeMap<String, Desired>>,
    retry: Option<Duration>,
    ends: &mut BoxStream<'static, ()>,
) -> Next {
    let pause = pin!(async {
        let Some(pause) = retry else {
            return pending().await;
        };
        let _ = tauri::async_runtime::spawn_blocking(move || std::thread::sleep(pause)).await;
    });
    let failed = select(pause, ends.next());
    match select(receiver.next(), failed).await {
        Either::Left((desired, _)) => desired.map_or(Next::Ended, Next::Changed),
        Either::Right((Either::Left(_), _)) => Next::Retry,
        Either::Right((Either::Right(_), _)) => Next::PortalGone,
    }
}

/// What the portal worker needs from the app around it.
pub(super) trait Host {
    /// Open the portal and listen for the shortcuts it reports.
    async fn open(&self) -> Result<GlobalShortcuts, ashpd::Error>;
    /// Tell the portal which app this is.
    async fn register(&self) -> Result<(), String>;
    /// Show whether the desktop has the portal.
    fn supported(&self, supported: bool);
    /// Show the trigger the desktop gave a shortcut.
    fn bound(&self, key: &str, trigger: Option<String>);
    /// Show why a shortcut is not bound.
    fn failed(&self, key: &str, error: String);
    /// The pause before the next try, after one of `last`.
    fn pause(&self, last: Option<Duration>) -> Duration {
        next_retry(last)
    }
}

/// The running app.
pub(super) struct Desktop {
    pub(super) app: AppHandle,
    pub(super) runtime: ShortcutRuntime,
}

impl Host for Desktop {
    async fn open(&self) -> Result<GlobalShortcuts, ashpd::Error> {
        let portal = GlobalShortcuts::new().await?;
        spawn_listeners(self.app.clone(), self.runtime.clone());
        Ok(portal)
    }

    async fn register(&self) -> Result<(), String> {
        register(&self.app).await
    }

    fn supported(&self, supported: bool) {
        if supported {
            self.runtime.mark_supported(&self.app);
        } else {
            self.runtime.mark_unsupported(&self.app, NO_PORTAL);
        }
    }

    fn bound(&self, key: &str, trigger: Option<String>) {
        self.runtime.set_row_binding(&self.app, key, trigger);
    }

    fn failed(&self, key: &str, error: String) {
        self.runtime.set_row_error(&self.app, key, Some(error));
    }
}

/// Keep the shortcuts bound through the portal. At login the portal can start
/// after Neutrafi, and later it can restart, so a failure is tried again.
pub(super) async fn run(
    host: impl Host,
    mut receiver: UnboundedReceiver<BTreeMap<String, Desired>>,
) {
    let mut opened: Option<GlobalShortcuts> = None;
    let mut session: Option<Session<GlobalShortcuts>> = None;
    let mut wanted: BTreeMap<String, String> = BTreeMap::new();
    let mut bound: BTreeMap<String, String> = BTreeMap::new();
    let mut registered = false;
    let mut retry = None;
    let mut ends = stream::pending().boxed();

    loop {
        match next(&mut receiver, retry, &mut ends).await {
            Next::Changed(desired) => {
                wanted = desired
                    .into_iter()
                    .map(|(key, shortcut)| (key, shortcut.command))
                    .collect();
            }
            Next::Retry => {}
            Next::PortalGone => {
                registered = false;
                session = None;
                // Nothing is bound after a refusal, and that stays so.
                if !std::mem::take(&mut bound).is_empty() {
                    retry = Some(host.pause(None));
                }
                continue;
            }
            Next::Ended => return,
        }
        let portal = match opened.take() {
            Some(portal) => opened.insert(portal),
            None => match host.open().await {
                Ok(portal) => {
                    ends = portal_ends(&portal).await;
                    opened.insert(portal)
                }
                Err(error) => {
                    tracing::warn!("global shortcuts portal unavailable: {error}");
                    host.supported(false);
                    retry = Some(host.pause(retry));
                    continue;
                }
            },
        };
        if wanted != bound {
            // The portal binds once per session, so a change needs a new one.
            if let Some(old) = session.take() {
                if let Err(error) = old.close().await {
                    tracing::warn!("could not close the shortcuts portal session: {error}");
                }
            }
            bound.clear();
        }
        if wanted == bound {
            host.supported(true);
            retry = None;
            continue;
        }
        if !registered {
            registered = true;
            if let Err(error) = host.register().await {
                tracing::warn!("shortcuts portal app registration failed: {error}");
            }
        }
        let current = match portal.create_session(CreateSessionOptions::default()).await {
            Ok(current) => session.insert(current),
            Err(error) => {
                tracing::warn!("could not create a shortcuts portal session: {error}");
                host.supported(false);
                // A portal that starts later does not know the app yet.
                registered = false;
                retry = Some(host.pause(retry));
                continue;
            }
        };
        host.supported(true);
        let answer = match select(pin!(bind(portal, current, &wanted)), ends.next()).await {
            Either::Left((answer, _)) => answer,
            // The portal ended before the user answered it.
            Either::Right(_) => {
                registered = false;
                Err(ashpd::Error::NoResponse)
            }
        };
        match answer {
            Ok(mut reported) => {
                for key in wanted.keys() {
                    host.bound(key, reported.remove(key));
                }
                bound.clone_from(&wanted);
                retry = None;
            }
            // Nothing is bound, so the same set can be bound again. A user who
            // refused is not asked again before the set changes.
            Err(error) => {
                let refused = matches!(error, ashpd::Error::Response(_));
                retry = (!refused).then(|| host.pause(retry));
                let error = bind_error_text(error);
                for key in wanted.keys() {
                    host.failed(key, error.clone());
                }
            }
        }
    }
}

/// The text a user sees when the desktop refuses or fails a bind. The raw
/// error is logged here.
pub(super) fn bind_error_text(error: ashpd::Error) -> String {
    tracing::warn!("global shortcuts bind failed: {error}");
    match error {
        ashpd::Error::Response(_) => {
            "The desktop did not allow the shortcut. Change it to try again.".into()
        }
        _ => "The desktop shortcut service failed. Try again.".into(),
    }
}

/// Tell the portal which app this is. It only knows ids that have a desktop
/// file, and a build without a package has none: add a hidden one then.
pub(super) async fn register(app: &AppHandle) -> Result<(), String> {
    let id: ashpd::AppID = app
        .config()
        .identifier
        .parse()
        .map_err(|error| format!("{error}"))?;
    let Err(mut error) = ashpd::register_host_app(id.clone()).await else {
        return Ok(());
    };
    write_desktop_file(app).map_err(|error| error.to_string())?;
    // The portal notices the new file a moment later.
    for _ in 0..10 {
        let _ = tauri::async_runtime::spawn_blocking(|| {
            std::thread::sleep(std::time::Duration::from_millis(200));
        })
        .await;
        match ashpd::register_host_app(id.clone()).await {
            Ok(()) => return Ok(()),
            Err(next) => error = next,
        }
    }
    Err(error.to_string())
}

pub(super) fn write_desktop_file(app: &AppHandle) -> std::io::Result<()> {
    let folder = app
        .path()
        .data_dir()
        .map_err(std::io::Error::other)?
        .join("applications");
    let program = crate::launch_at_login::program()?;
    std::fs::create_dir_all(&folder)?;
    std::fs::write(
        folder.join(format!("{}.desktop", app.config().identifier)),
        desktop_file(&program.to_string_lossy()),
    )
}

pub(super) fn desktop_file(program: &str) -> String {
    let mut exec = String::new();
    for character in program.chars() {
        match character {
            '"' | '`' | '$' | '\\' => exec.extend(['\\', '\\', character]),
            '%' => exec.push_str("%%"),
            _ => exec.push(character),
        }
    }
    format!("[Desktop Entry]\nType=Application\nName=Neutrafi\nExec=\"{exec}\"\nNoDisplay=true\n")
}

/// Bind every shortcut and return the trigger text the desktop gave each key.
pub(crate) async fn bind(
    portal: &GlobalShortcuts,
    session: &Session<GlobalShortcuts>,
    items: &BTreeMap<String, String>,
) -> Result<BTreeMap<String, String>, ashpd::Error> {
    let mut ids = BTreeMap::new();
    let mut shortcuts = Vec::new();
    for (key, command) in items {
        let id = shortcut_id(key);
        ids.insert(id.clone(), key.clone());
        let trigger = parse_key(key)
            .map(|combo| combo.portal_trigger())
            .unwrap_or_default();
        shortcuts.push(
            NewShortcut::new(id, format!("Neutrafi: {command}"))
                .preferred_trigger(Some(trigger.as_str())),
        );
    }
    let request = portal
        .bind_shortcuts(session, &shortcuts, None, BindShortcutsOptions::default())
        .await?;
    let response = request.response()?;
    Ok(response
        .shortcuts()
        .iter()
        .filter_map(|shortcut| {
            let key = ids.get(shortcut.id())?.clone();
            Some((key, shortcut.trigger_description().to_string()))
        })
        .collect())
}

pub(super) fn spawn_listeners(app: AppHandle, runtime: ShortcutRuntime) {
    let activated_app = app.clone();
    let activated_runtime = runtime.clone();
    tauri::async_runtime::spawn(async move {
        let Ok(portal) = GlobalShortcuts::new().await else {
            return;
        };
        let Ok(mut stream) = portal.receive_activated().await else {
            return;
        };
        while let Some(event) = stream.next().await {
            activated_runtime.portal_activated(&activated_app, event.shortcut_id());
        }
    });
    tauri::async_runtime::spawn(async move {
        let Ok(portal) = GlobalShortcuts::new().await else {
            return;
        };
        let Ok(mut stream) = portal.receive_shortcuts_changed().await else {
            return;
        };
        while let Some(event) = stream.next().await {
            for shortcut in event.shortcuts() {
                if let Some(key) = runtime.portal_key_for_id(shortcut.id()) {
                    let trigger = shortcut.trigger_description().to_string();
                    runtime.set_row_binding(&app, &key, Some(trigger));
                }
            }
        }
    });
}

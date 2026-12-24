//! The portal worker against a stand-in for the desktop portal. Each test has
//! a D-Bus daemon of its own that starts no services, so no test reaches the
//! real portal.

use super::super::portal::{run, Host};
use super::super::{desired_from_config, Desired, ShortcutsConfig};
use ashpd::desktop::global_shortcuts::GlobalShortcuts;
use ashpd::zbus::wire::{ObjectPath, OwnedVariant, Variant};
use ashpd::zbus::{connection, Connection, Message, MessageStream};
use futures_channel::mpsc::{unbounded, UnboundedReceiver, UnboundedSender};
use futures_util::StreamExt;
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::time::{sleep, timeout};

const NAME: &str = "org.freedesktop.portal.Desktop";
const REFUSED: &str = "The desktop did not allow the shortcut. Change it to try again.";
const BROKEN: &str = "The desktop shortcut service failed. Try again.";

struct Bus {
    folder: PathBuf,
    daemon: Child,
}

impl Bus {
    /// `None`, after saying why, when the computer has no `dbus-daemon`.
    fn start() -> Option<Self> {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let folder = std::env::temp_dir().join(format!("nf-portal-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let config = folder.join("bus.conf");
        let text = format!(
            "<busconfig><type>session</type><listen>unix:path={}</listen>\
             <policy context=\"default\"><allow send_destination=\"*\" eavesdrop=\"true\"/>\
             <allow eavesdrop=\"true\"/><allow own=\"*\"/></policy></busconfig>",
            folder.join("bus").display()
        );
        std::fs::write(&config, text).unwrap();
        let daemon = Command::new("dbus-daemon")
            .args(["--nofork", "--nopidfile", "--config-file"])
            .arg(config)
            .stdin(Stdio::null())
            .spawn();
        let Ok(daemon) = daemon else {
            eprintln!("skipping the portal test: dbus-daemon is not installed");
            return None;
        };
        let bus = Self { folder, daemon };
        for _ in 0..100 {
            if bus.folder.join("bus").exists() {
                return Some(bus);
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        panic!("the private bus did not start");
    }

    async fn connect(&self) -> Connection {
        let address = format!("unix:path={}", self.folder.join("bus").display());
        let builder = connection::Builder::address(address.as_str());
        builder.build().await.unwrap()
    }
}

impl Drop for Bus {
    fn drop(&mut self) {
        let _ = self.daemon.kill();
        let _ = self.daemon.wait();
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

/// What the stand-in does with a `BindShortcuts`.
#[derive(Clone, Copy, PartialEq)]
enum Answer {
    Bound,
    Refused,
    /// The service fails, as while the part of the desktop behind it starts.
    Broken,
    /// The desktop still asks the user.
    Asking,
}

struct Portal {
    connection: Connection,
    binds: Arc<AtomicU32>,
}

impl Portal {
    /// Answers the first binds with `answers` and every later one with success.
    async fn start(bus: &Bus, answers: &'static [Answer]) -> Self {
        let connection = bus.connect().await;
        let calls = MessageStream::from(&connection);
        connection.request_name(NAME).await.unwrap();
        let portal = Self {
            connection: connection.clone(),
            binds: Arc::default(),
        };
        let binds = portal.binds.clone();
        tauri::async_runtime::spawn(async move {
            let mut calls = calls;
            while let Some(Ok(call)) = calls.next().await {
                let header = call.header();
                match header.member().map(|member| member.as_str()) {
                    Some("CreateSession") => {
                        create_session(&connection, &call).await;
                    }
                    Some("BindShortcuts") => {
                        let bind = binds.fetch_add(1, Ordering::SeqCst) as usize;
                        let answer = answers.get(bind).copied().unwrap_or(Answer::Bound);
                        answer_bind(&connection, &call, answer).await;
                    }
                    Some("Close") => connection.reply(&header, &()).await.unwrap(),
                    Some("Get") => connection
                        .reply(&header, &Variant::from(1_u32))
                        .await
                        .unwrap(),
                    Some("GetAll") => {
                        let properties: HashMap<_, _> = [("version", Variant::from(1_u32))].into();
                        connection.reply(&header, &properties).await.unwrap();
                    }
                    _ => {}
                }
            }
        });
        portal
    }

    /// Ends the portal as a crash does: its name goes and nobody is told.
    async fn quit(self) {
        self.connection.close().await.unwrap();
    }
}

type Options = HashMap<String, OwnedVariant>;

/// The object that belongs to the caller's `token`, as the portal names it.
fn object(call: &Message, kind: &str, options: &Options, token: &str) -> String {
    let header = call.header();
    let sender = header.sender().unwrap().as_str();
    let sender = sender.trim_start_matches(':').replace('.', "_");
    let token = options[token].downcast_ref::<&str>().unwrap();
    format!("/org/freedesktop/portal/desktop/{kind}/{sender}/{token}")
}

/// Answers `call` with its request and then with the result of the request.
async fn respond(
    connection: &Connection,
    call: &Message,
    options: &Options,
    result: Option<(u32, HashMap<&str, Variant<'_>>)>,
) {
    let header = call.header();
    let request = object(call, "request", options, "handle_token");
    let path = ObjectPath::try_from(request.as_str()).unwrap();
    connection.reply(&header, &path).await.unwrap();
    if let Some(result) = result {
        let interface = "org.freedesktop.portal.Request";
        connection
            .emit_signal(header.sender(), &path, interface, "Response", &result)
            .await
            .unwrap();
    }
}

async fn create_session(connection: &Connection, call: &Message) {
    let body = call.body();
    let options: Options = body.deserialize().unwrap();
    let session = object(call, "session", &options, "session_handle_token");
    let result = [("session_handle", Variant::from(session.as_str()))].into();
    respond(connection, call, &options, Some((0, result))).await;
}

async fn answer_bind(connection: &Connection, call: &Message, answer: Answer) {
    type Body<'a> = (ObjectPath<'a>, Vec<(String, Options)>, String, Options);
    let body = call.body();
    let (_, shortcuts, _, options): Body<'_> = body.deserialize().unwrap();
    let result = match answer {
        Answer::Broken => {
            let error = "org.freedesktop.portal.Error.Failed";
            let header = call.header();
            return connection.reply_error(&header, error, &"no").await.unwrap();
        }
        Answer::Asking => None,
        Answer::Refused => Some((1, HashMap::new())),
        Answer::Bound => {
            let rows: Vec<(String, HashMap<&str, Variant<'_>>)> = shortcuts
                .into_iter()
                .map(|(id, _)| {
                    let row = ["description", "trigger_description"];
                    (id, row.map(|name| (name, Variant::from("F13"))).into())
                })
                .collect();
            Some((0, [("shortcuts", Variant::from(rows))].into()))
        }
    };
    respond(connection, call, &options, result).await;
}

/// The app around the worker: it notes what it is told.
struct App {
    connection: Connection,
    told: UnboundedSender<String>,
}

impl App {
    fn tell(&self, text: String) {
        let _ = self.told.unbounded_send(text);
    }
}

impl Host for App {
    async fn open(&self) -> Result<GlobalShortcuts, ashpd::Error> {
        GlobalShortcuts::with_connection(self.connection.clone()).await
    }

    async fn register(&self) -> Result<(), String> {
        self.tell("registered".into());
        Ok(())
    }

    fn supported(&self, _supported: bool) {}

    fn bound(&self, _key: &str, trigger: Option<String>) {
        self.tell(format!("bound to {}", trigger.unwrap_or_default()));
    }

    fn failed(&self, _key: &str, error: String) {
        self.tell(error);
    }

    fn pause(&self, _last: Option<Duration>) -> Duration {
        Duration::from_millis(200)
    }
}

/// The worker with one shortcut to bind, and what it told the app.
struct Worker {
    _shortcuts: UnboundedSender<BTreeMap<String, Desired>>,
    told: UnboundedReceiver<String>,
}

impl Worker {
    async fn start(bus: &Bus) -> Self {
        let (shortcuts, receiver) = unbounded();
        let (sender, told) = unbounded();
        let connection = bus.connect().await;
        let app = App {
            connection,
            told: sender,
        };
        tauri::async_runtime::spawn(run(app, receiver));
        let config = ShortcutsConfig([("F13".to_string(), "status".to_string())].into());
        shortcuts
            .unbounded_send(desired_from_config(&config))
            .unwrap();
        Self {
            _shortcuts: shortcuts,
            told,
        }
    }

    /// Waits for `wanted`, in this order. The worker registers once more for
    /// each try while no portal runs.
    async fn hears(&mut self, wanted: &[&str]) {
        for wanted in wanted {
            loop {
                let heard = timeout(Duration::from_secs(5), self.told.next()).await;
                let heard = heard.ok().flatten().unwrap_or("nothing".into());
                if heard == *wanted {
                    break;
                }
                assert_eq!(heard, "registered", "instead of {wanted}");
            }
        }
    }
}

#[test]
fn a_bind_that_failed_is_tried_again() {
    let Some(bus) = Bus::start() else { return };
    tauri::async_runtime::block_on(async {
        let _portal = Portal::start(&bus, &[Answer::Broken]).await;
        let mut worker = Worker::start(&bus).await;
        worker.hears(&["registered", BROKEN, "bound to F13"]).await;
    });
}

#[test]
fn a_refused_bind_never_asks_the_user_again() {
    let Some(bus) = Bus::start() else { return };
    tauri::async_runtime::block_on(async {
        let portal = Portal::start(&bus, &[Answer::Refused]).await;
        let mut worker = Worker::start(&bus).await;
        worker.hears(&["registered", REFUSED]).await;
        sleep(Duration::from_millis(600)).await;
        assert_eq!(portal.binds.load(Ordering::SeqCst), 1);
        portal.quit().await;
        let portal = Portal::start(&bus, &[]).await;
        sleep(Duration::from_millis(600)).await;
        assert_eq!(portal.binds.load(Ordering::SeqCst), 0, "after a restart");
    });
}

#[test]
fn a_portal_that_restarts_gets_the_shortcuts_again() {
    let Some(bus) = Bus::start() else { return };
    tauri::async_runtime::block_on(async {
        let portal = Portal::start(&bus, &[]).await;
        let mut worker = Worker::start(&bus).await;
        worker.hears(&["registered", "bound to F13"]).await;
        portal.quit().await;
        let portal = Portal::start(&bus, &[Answer::Asking]).await;
        // The new portal does not know the app, and it goes too while it asks.
        worker.hears(&["registered"]).await;
        while portal.binds.load(Ordering::SeqCst) == 0 {
            sleep(Duration::from_millis(20)).await;
        }
        portal.quit().await;
        let _portal = Portal::start(&bus, &[]).await;
        worker.hears(&[BROKEN, "registered", "bound to F13"]).await;
    });
}

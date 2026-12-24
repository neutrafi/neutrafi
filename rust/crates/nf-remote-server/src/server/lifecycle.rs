use super::{percent_encode, Inner, JoinedPhones, RemoteServer, ServerError};
use crate::advertise::{Advertisement, AdvertisementConfig};
use crate::backend::RemoteBackend;
use crate::config;
use crate::config::RemoteServerConfig;
use crate::live::{LiveConnections, LiveSnapshot, OpenSockets};
use crate::pairing::{PairingManager, PairingTicket};
use crate::store::{DeviceStore, PairedDevice};
use crate::tls;
use crate::tls::TlsIdentity;
use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use tokio::net::TcpListener;
use tokio::sync::{broadcast, watch, Notify};
use tokio_rustls::TlsAcceptor;

/// A phone cannot reach loopback, so a LAN bind without a private address
/// fails instead of listening where no phone can connect.
fn lan_bind_ips(found: Vec<Ipv4Addr>) -> Result<Vec<IpAddr>, ServerError> {
    if found.is_empty() {
        return Err(ServerError::NoLocalNetwork);
    }
    Ok(found.into_iter().map(IpAddr::from).collect())
}

/// One listener per address, all on the same port. The first one is needed;
/// `warn` hears of another that fails.
async fn open_listeners(
    ips: &[IpAddr],
    mut port: u16,
    warn: impl Fn(&str),
) -> Result<Vec<TcpListener>, ServerError> {
    let mut listeners = Vec::new();
    for ip in ips {
        match TcpListener::bind(SocketAddr::new(*ip, port)).await {
            Ok(listener) => {
                port = listener.local_addr()?.port();
                listeners.push(listener);
            }
            Err(error) if listeners.is_empty() => return Err(error.into()),
            Err(error) => warn(&format!("phones cannot connect to {ip}: {error}")),
        }
    }
    Ok(listeners)
}

/// Whether a listener on `bound` should start anew on `preferred`, the
/// addresses a new start would pick: when its first one is gone, or when nobody
/// is connected.
fn should_move_from(bound: &[IpAddr], preferred: &[Ipv4Addr], gone: bool, connected: bool) -> bool {
    let same = preferred
        .iter()
        .copied()
        .map(IpAddr::from)
        .eq(bound.iter().copied());
    !same && (gone || !connected)
}

#[cfg(test)]
mod tests;

impl RemoteServer {
    /// Start the server. The caller must stop it with [`RemoteServer::shutdown`]
    /// (or drop the process).
    pub async fn start(
        config: RemoteServerConfig,
        backend: Arc<dyn RemoteBackend>,
    ) -> Result<Arc<Self>, ServerError> {
        config.validate()?;
        tls::install_crypto_provider();

        let bind_ips = match config.bind_addr {
            Some(ip) => vec![ip],
            None => match config.bind {
                config::BindMode::Loopback => vec![IpAddr::from(Ipv4Addr::LOCALHOST)],
                config::BindMode::Lan => lan_bind_ips(config::lan_ipv4s())?,
                config::BindMode::Any => vec![IpAddr::from(Ipv4Addr::UNSPECIFIED)],
            },
        };
        let listeners = open_listeners(&bind_ips, config.port, |text| backend.warn(text)).await?;
        let local_addr = listeners[0].local_addr()?;

        let identity = TlsIdentity::load_or_generate(&config.data_dir, &config::local_ipv4s())?;
        let acceptor = TlsAcceptor::from(identity.server_config()?);
        let devices = DeviceStore::open(&config.data_dir)?;
        if let Some(error) = identity.damage() {
            backend.warn(&format!(
                "the certificate was damaged ({error}) and is replaced; phones must pair again"
            ));
        }
        if let Some(error) = devices.damage() {
            backend.warn(&format!(
                "the paired phones were unreadable ({error}); phones must pair again"
            ));
        }
        let advertised_host = config::advertised_host(&config, local_addr.ip());

        let advertisement = if config.advertise {
            Advertisement::start(AdvertisementConfig {
                desktop_name: config.desktop_name.clone(),
                app_version: config.app_version.clone(),
                address: local_addr.ip(),
                port: local_addr.port(),
                path: config.path.clone(),
                fingerprint: format!("sha256:{}", identity.fingerprint_hex()),
            })
            .ok()
        } else {
            None
        };
        let advertisement_error = Mutex::new(None);
        if config.advertise && advertisement.is_none() {
            if let Ok(mut slot) = advertisement_error.lock() {
                *slot = Some("mDNS advertisement could not start".to_string());
            }
        }

        let (state_tx, _) = broadcast::channel(64);
        let (accepting_tx, accepting_rx) = watch::channel(());
        let status_backend = Arc::clone(&backend);
        let live = Arc::new(LiveConnections::new(Some(Arc::new(move || {
            status_backend.status_changed();
        }))));
        let inner = Arc::new(Inner {
            pairing: PairingManager::new(config.pairing_window),
            code_pairing: Mutex::new(None),
            config,
            backend,
            identity,
            acceptor,
            devices,
            advertisement: Mutex::new(advertisement),
            advertisement_error,
            advertised_host,
            state_tx,
            stream_tx: broadcast::channel(16).0,
            remote_view_tx: watch::channel(None).0,
            position_tx: watch::channel(None).0,
            seq: AtomicU64::new(0),
            message_seq: AtomicU64::new(0),
            connection_seq: AtomicU64::new(0),
            phones: Mutex::new(JoinedPhones::default()),
            bypass_holder: Mutex::new(None),
            last_action: Mutex::new(None),
            next_stream_no: AtomicU32::new(0),
            shutdown: AtomicBool::new(false),
            shutdown_notify: Notify::new(),
            accepting: accepting_rx,
            auth_windows: Mutex::new(HashMap::new()),
            hello_windows: Mutex::new(HashMap::new()),
            sessions: Mutex::new(HashMap::new()),
            live,
            sockets: Arc::new(OpenSockets::default()),
        });
        let server = Arc::new(Self {
            inner,
            local_addr,
            bind_ips,
        });
        let accept_server = server.clone();
        tokio::spawn(async move {
            accept_server.accept_loop(listeners).await;
            drop(accepting_tx);
        });
        Ok(server)
    }

    /// Bound listener address on the local network (port may be ephemeral when
    /// configured as 0).
    pub fn local_addr(&self) -> SocketAddr {
        self.local_addr
    }

    /// Whether the computer's addresses changed, so phones look for this
    /// desktop elsewhere. The listener does not move by itself: start a new one.
    pub fn should_move(&self) -> bool {
        let config = &self.inner.config;
        if config.bind_addr.is_some() || !matches!(config.bind, config::BindMode::Lan) {
            return false;
        }
        should_move_from(
            &self.bind_ips,
            &config::lan_ipv4s(),
            config::address_gone(self.local_addr.ip()),
            self.live_connections().connections > 0,
        )
    }

    /// `sha256:<64 lowercase hex>` pin for the QR/TXT.
    pub fn pin(&self) -> String {
        self.inner.identity.pin()
    }

    /// WebSocket path, normally `/v1`.
    pub fn path(&self) -> &str {
        &self.inner.config.path
    }

    /// Name shown on the phone.
    pub fn desktop_name(&self) -> &str {
        &self.inner.config.desktop_name
    }

    /// Host a phone should use. This is the same value placed in the QR URI.
    pub fn advertised_host(&self) -> &str {
        &self.inner.advertised_host
    }

    /// Arm a new 120 s pairing window and return its code/token.
    ///
    /// Returns [`ServerError::PairingUnavailable`] after 10 sessions in an
    /// hour, or when the OS RNG fails closed.
    pub fn start_pairing(&self) -> Result<PairingTicket, ServerError> {
        let ticket = self
            .inner
            .pairing
            .arm()
            .ok_or(ServerError::PairingUnavailable)?;
        self.update_advertisement(true, self.survey_active());
        self.inner.backend.status_changed();
        Ok(ticket)
    }

    /// Current pairing ticket while the window is open.
    pub fn pairing_status(&self) -> Option<PairingTicket> {
        if self.inner.pairing.expire_if_due() {
            self.pairing_closed();
        }
        self.inner.pairing.current()
    }

    /// Whether a pairing window is currently armed.
    pub fn pairing_armed(&self) -> bool {
        self.inner.pairing.is_armed()
    }

    /// Absolute URI the QR encodes (`neutrafi://pair?...`).
    pub fn pairing_uri(&self, ticket: &PairingTicket) -> String {
        let mut uri = format!(
            "neutrafi://pair?v=1&host={}&port={}&fp={}&token={}",
            percent_encode(&self.inner.advertised_host),
            self.local_addr.port(),
            percent_encode(&self.pin()),
            percent_encode(&ticket.token),
        );
        let name = percent_encode(&self.inner.config.desktop_name);
        uri.push_str("&name=");
        uri.push_str(&name);
        uri
    }

    /// Paired devices, without their token hashes.
    pub fn devices(&self) -> Result<Vec<PairedDevice>, ServerError> {
        Ok(self.inner.devices.list()?)
    }

    /// Forget a device. `true` means a row was removed. Its session tokens are
    /// dropped and any open connection is closed on its next tick.
    pub fn revoke_device(&self, id: &str) -> Result<bool, ServerError> {
        let revoked = self.inner.devices.revoke(id)?;
        if let Ok(mut sessions) = self.inner.sessions.lock() {
            sessions.retain(|_, session| session.device_id != id);
        }
        if revoked {
            self.inner.backend.status_changed();
        }
        Ok(revoked)
    }

    /// Authenticated phone connections right now. Sockets that have not
    /// completed `auth` are never counted.
    pub fn live_connections(&self) -> LiveSnapshot {
        self.inner.live.snapshot()
    }

    /// Whether mDNS is currently registered.
    pub fn advertised(&self) -> bool {
        self.inner
            .advertisement
            .lock()
            .map(|slot| slot.is_some())
            .unwrap_or(false)
    }

    /// Last mDNS failure, for diagnostics. Contains no secrets.
    pub fn advertisement_error(&self) -> Option<String> {
        self.inner
            .advertisement_error
            .lock()
            .ok()
            .and_then(|slot| slot.clone())
    }

    /// Stop accepting new connections and close the mDNS registration.
    pub fn shutdown(&self) {
        self.inner.shutdown.store(true, Ordering::SeqCst);
        self.inner.shutdown_notify.notify_waiters();
        if let Ok(mut advertisement) = self.inner.advertisement.lock() {
            *advertisement = None;
        }
    }

    /// Wait until a server that was shut down has given its port back.
    pub async fn closed(&self) {
        let mut accepting = self.inner.accepting.clone();
        while accepting.changed().await.is_ok() {}
    }
}

/// Read-only identity details for the desktop status command.
#[derive(Debug, Clone)]
pub struct ServerInfo {
    /// Bound address.
    pub local_addr: SocketAddr,
    /// Certificate pin.
    pub pin: String,
    /// WebSocket path.
    pub path: String,
    /// Desktop display name.
    pub desktop_name: String,
    /// Host to put in the QR URI.
    pub advertised_host: String,
    /// Whether mDNS registered successfully.
    pub advertised: bool,
}

impl RemoteServer {
    /// Snapshot of identity fields for the desktop UI.
    pub fn info(&self) -> ServerInfo {
        ServerInfo {
            local_addr: self.local_addr,
            pin: self.pin(),
            path: self.path().to_string(),
            desktop_name: self.desktop_name().to_string(),
            advertised_host: self.advertised_host().to_string(),
            advertised: self.advertised(),
        }
    }
}

//! Server configuration.
//!
//! The remote server is always opt-in. Constructing a [`RemoteServerConfig`]
//! does not open a socket or advertise anything; [`crate::RemoteServer::start`]
//! does that when the user enables Remote in the desktop UI.

use std::net::{IpAddr, Ipv4Addr, UdpSocket};
use std::path::PathBuf;
use std::time::Duration;

/// Default NFRP TCP port from the specification (§3.1).
pub const DEFAULT_PORT: u16 = 47_931;
/// Default WebSocket path from the specification (§3.2).
pub const DEFAULT_PATH: &str = "/v1";
/// Pairing window from the specification (§4.1 / §11.3).
pub const DEFAULT_PAIRING_WINDOW: Duration = Duration::from_secs(120);
/// Session-token lifetime from the specification (§4.4 / §11.3).
pub const DEFAULT_SESSION_LIFETIME: Duration = Duration::from_secs(600);
/// Server WebSocket ping cadence on a quiet connection (§11.3).
pub const DEFAULT_PING_INTERVAL: Duration = Duration::from_secs(10);
/// Inbound silence that closes a connection (§11.3).
pub const DEFAULT_IDLE_TIMEOUT: Duration = Duration::from_secs(30);

/// Time a client has for TLS and the WebSocket request, and again to sign in.
pub const DEFAULT_SETUP_TIMEOUT: Duration = Duration::from_secs(10);

/// Time to answer whether to let in a phone that sent a right code (§6.1).
pub const DEFAULT_QUESTION_TIMEOUT: Duration = Duration::from_secs(60);

/// How the listener chooses its bind address.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BindMode {
    /// Bind to a loopback address. Useful for tests and for an explicitly
    /// local-only session.
    Loopback,
    /// Bind to the machine's private LAN address, and to its Tailscale address
    /// if it has one (the default). Connections from other peers are rejected
    /// even if the OS routes them here.
    Lan,
    /// Bind every interface. Connections from non-private peers are still
    /// rejected unless `lan_only` is false.
    Any,
}

/// Configuration for one desktop remote server instance.
#[derive(Debug, Clone)]
pub struct RemoteServerConfig {
    /// Human-readable desktop name, shown on the phone and in mDNS TXT.
    pub desktop_name: String,
    /// App version string (1–128 bytes).
    pub app_version: String,
    /// Directory for the TLS identity and the paired-device store.
    pub data_dir: PathBuf,
    /// TCP port. `0` asks the OS for an ephemeral port (tests).
    pub port: u16,
    /// Listener bind strategy.
    pub bind: BindMode,
    /// Optional explicit bind address, overriding `bind`.
    pub bind_addr: Option<IpAddr>,
    /// Reject connections whose peer is not private, loopback, link-local or in
    /// Tailscale's range.
    pub lan_only: bool,
    /// Advertise `_neutrafi._tcp` over mDNS while running. Even when false,
    /// the QR/manual path works.
    pub advertise: bool,
    /// WebSocket path.
    pub path: String,
    /// Pairing window.
    pub pairing_window: Duration,
    /// Session-token lifetime.
    pub session_lifetime: Duration,
    /// WebSocket ping cadence while the connection is quiet.
    pub ping_interval: Duration,
    /// Close a connection when no frame at all arrived for this long.
    pub idle_timeout: Duration,
    /// Close a connection whose TLS and WebSocket request, or whose sign-in,
    /// takes longer than this.
    pub setup_timeout: Duration,
    /// End the question about a phone that sent a right code after this long.
    pub question_timeout: Duration,
    /// Host placed in the QR URI. When absent the advertised local address is
    /// used, which is what a phone on the same LAN needs.
    pub advertised_host: Option<String>,
}

impl RemoteServerConfig {
    /// Off-by-default defaults for an install rooted at `data_dir`.
    pub fn new(data_dir: impl Into<PathBuf>) -> Self {
        Self {
            desktop_name: "Neutrafi".to_string(),
            app_version: env!("CARGO_PKG_VERSION").to_string(),
            data_dir: data_dir.into(),
            port: DEFAULT_PORT,
            bind: BindMode::Lan,
            bind_addr: None,
            lan_only: true,
            advertise: true,
            path: DEFAULT_PATH.to_string(),
            pairing_window: DEFAULT_PAIRING_WINDOW,
            session_lifetime: DEFAULT_SESSION_LIFETIME,
            ping_interval: DEFAULT_PING_INTERVAL,
            idle_timeout: DEFAULT_IDLE_TIMEOUT,
            setup_timeout: DEFAULT_SETUP_TIMEOUT,
            question_timeout: DEFAULT_QUESTION_TIMEOUT,
            advertised_host: None,
        }
    }

    /// Bind to loopback with an ephemeral port and no mDNS. Used by tests.
    pub fn loopback_for_tests(data_dir: impl Into<PathBuf>) -> Self {
        let mut config = Self::new(data_dir);
        config.port = 0;
        config.bind = BindMode::Loopback;
        config.bind_addr = Some(IpAddr::V4(Ipv4Addr::LOCALHOST));
        config.advertise = false;
        config.lan_only = true;
        config
    }

    /// Validate names and path before opening a socket.
    pub(crate) fn validate(&self) -> Result<(), ConfigError> {
        let name_len = self.desktop_name.trim().len();
        if name_len == 0 || name_len > 128 {
            return Err(ConfigError::InvalidDesktopName);
        }
        if self.app_version.is_empty() || self.app_version.len() > 128 {
            return Err(ConfigError::InvalidAppVersion);
        }
        if !self.path.starts_with('/') || self.path.len() > 64 {
            return Err(ConfigError::InvalidPath(self.path.clone()));
        }
        if self.pairing_window < Duration::from_secs(1)
            || self.pairing_window > Duration::from_secs(600)
        {
            return Err(ConfigError::InvalidPairingWindow);
        }
        if self.session_lifetime < Duration::from_secs(60)
            || self.session_lifetime > Duration::from_secs(86_400)
        {
            return Err(ConfigError::InvalidSessionLifetime);
        }
        if self.ping_interval < Duration::from_millis(1)
            || self.ping_interval > Duration::from_secs(3_600)
        {
            return Err(ConfigError::InvalidPingInterval);
        }
        if self.idle_timeout < Duration::from_millis(1)
            || self.idle_timeout > Duration::from_secs(3_600)
        {
            return Err(ConfigError::InvalidIdleTimeout);
        }
        Ok(())
    }
}

/// Configuration problems that prevent the server from starting.
#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    /// `desktop_name` was empty or too long.
    #[error("desktop name must be 1..=128 characters")]
    InvalidDesktopName,
    /// `app_version` was empty or too long.
    #[error("app version must be 1..=128 characters")]
    InvalidAppVersion,
    /// The WebSocket path must begin with `/`.
    #[error("invalid WebSocket path `{0}`")]
    InvalidPath(String),
    /// Pairing window outside 1..=600 s.
    #[error("pairing window must be between 1 and 600 seconds")]
    InvalidPairingWindow,
    /// Session lifetime outside the protocol range.
    #[error("session lifetime must be between 60 and 86400 seconds")]
    InvalidSessionLifetime,
    /// Ping interval outside the accepted range.
    #[error("ping interval must be between 1 ms and 3600 s")]
    InvalidPingInterval,
    /// Idle timeout outside the accepted range.
    #[error("idle timeout must be between 1 ms and 3600 s")]
    InvalidIdleTimeout,
}

/// The host a phone should use. Prefers an explicit override, then the bound
/// address, then the address on the local network.
pub(crate) fn advertised_host(config: &RemoteServerConfig, bound: IpAddr) -> String {
    if let Some(host) = &config.advertised_host {
        return host.clone();
    }
    match bound {
        IpAddr::V4(ip) if ip.is_unspecified() => lan_ipv4s()
            .first()
            .map(|ip| ip.to_string())
            .unwrap_or_else(|| Ipv4Addr::LOCALHOST.to_string()),
        IpAddr::V6(ip) if ip.is_unspecified() => Ipv4Addr::LOCALHOST.to_string(),
        ip => ip.to_string(),
    }
}

/// An address of this computer phones may use, and what tells whether they can
/// reach it.
struct Candidate {
    ip: Ipv4Addr,
    interface: String,
    /// The other end is one machine: a VPN, not the local network.
    tunnel: bool,
}

/// Starts of the interface names Docker, virtual machines, WSL and Hyper-V
/// use. Only this computer and its guests are on these networks.
const VIRTUAL_NETWORKS: [&str; 9] = [
    "docker",
    "br-",
    "veth",
    "virbr",
    "vmnet",
    "vboxnet",
    "vEthernet",
    "VMware",
    "VirtualBox",
];

/// The IPv4 addresses phones reach this computer at: the one on the network
/// they share with it, then its Tailscale address.
pub(crate) fn lan_ipv4s() -> Vec<Ipv4Addr> {
    let candidates: Vec<Candidate> = if_addrs::get_if_addrs()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|interface| match &interface.addr {
            if_addrs::IfAddr::V4(v4) if phones_may_use(v4.ip, v4.prefixlen, &interface.name) => {
                Some(Candidate {
                    ip: v4.ip,
                    // Windows does not mark every VPN as point-to-point.
                    tunnel: interface.is_p2p() || v4.prefixlen >= 31,
                    interface: interface.name,
                })
            }
            _ => None,
        })
        .collect();
    listen_on(&candidates, default_route_ipv4())
}

/// Whether `ip` is in 100.64.0.0/10, the range of Tailscale addresses.
fn is_tailscale(ip: Ipv4Addr) -> bool {
    let [first, second, ..] = ip.octets();
    first == 100 && (64..128).contains(&second)
}

/// Whether to listen on an address of this computer. Internet providers use
/// Tailscale's range too, on mobile broadband for example, and their other
/// customers must not reach Remote. Tailscale gives each computer a network of
/// one address, which providers do only on a dial-up link.
fn phones_may_use(ip: Ipv4Addr, prefixlen: u8, interface: &str) -> bool {
    ip.is_private() || (is_tailscale(ip) && prefixlen == 32 && !interface.starts_with("ppp"))
}

fn listen_on(candidates: &[Candidate], default_route: Option<Ipv4Addr>) -> Vec<Ipv4Addr> {
    let main = reachable(candidates, default_route);
    if default_route.is_none() && main.is_some_and(is_tailscale) {
        // Offline, Tailscale keeps its address, but no phone reaches it.
        return Vec::new();
    }
    let tailscale = candidates
        .iter()
        .map(|candidate| candidate.ip)
        .filter(|ip| is_tailscale(*ip) && Some(*ip) != main);
    main.into_iter().chain(tailscale).collect()
}

/// The candidate a phone most likely reaches: on the default route, else on a
/// real network. A VPN can hold the default route, so it comes last. The
/// system's order decides between equals.
fn reachable(candidates: &[Candidate], default_route: Option<Ipv4Addr>) -> Option<Ipv4Addr> {
    candidates
        .iter()
        .min_by_key(|candidate| {
            let virtual_network = VIRTUAL_NETWORKS
                .iter()
                .any(|name| candidate.interface.starts_with(name));
            (
                candidate.tunnel,
                default_route != Some(candidate.ip),
                virtual_network,
            )
        })
        .map(|candidate| candidate.ip)
}

/// The address this computer uses for the default route. Connecting a UDP
/// socket only looks up the route: it sends nothing.
fn default_route_ipv4() -> Option<Ipv4Addr> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    // An address reserved for documentation, so nobody has it.
    socket.connect((Ipv4Addr::new(192, 0, 2, 1), 9)).ok()?;
    match socket.local_addr().ok()?.ip() {
        IpAddr::V4(ip) => Some(ip),
        IpAddr::V6(_) => None,
    }
}

/// Whether no network interface has `ip` any more.
pub(crate) fn address_gone(ip: IpAddr) -> bool {
    if_addrs::get_if_addrs()
        .is_ok_and(|interfaces| interfaces.iter().all(|interface| interface.ip() != ip))
}

/// All local addresses useful for mDNS/TXT display and certificate SANs.
pub(crate) fn local_ipv4s() -> Vec<Ipv4Addr> {
    let mut addresses = vec![Ipv4Addr::LOCALHOST];
    if let Ok(interfaces) = if_addrs::get_if_addrs() {
        for interface in interfaces {
            if let if_addrs::IfAddr::V4(v4) = interface.addr {
                if !addresses.contains(&v4.ip) {
                    addresses.push(v4.ip);
                }
            }
        }
    }
    addresses
}

/// Whether a peer address belongs to the local network classes NFRP allows, or
/// to Tailscale.
pub(crate) fn is_lan_peer(ip: IpAddr) -> bool {
    let allowed = |v4: Ipv4Addr| {
        v4.is_loopback() || v4.is_private() || v4.is_link_local() || is_tailscale(v4)
    };
    match ip {
        IpAddr::V4(v4) => allowed(v4),
        IpAddr::V6(v6) => {
            v6.is_loopback()
                || v6.is_unique_local()
                || v6.is_unicast_link_local()
                || v6.to_ipv4_mapped().is_some_and(allowed)
        }
    }
}

#[cfg(test)]
mod tests;

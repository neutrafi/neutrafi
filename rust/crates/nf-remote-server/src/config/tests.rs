//! Config validation, advertised host and LAN peer classes.

use super::*;
use std::net::Ipv6Addr;

fn valid() -> RemoteServerConfig {
    RemoteServerConfig::new("/unused")
}

#[test]
fn defaults_validate_and_stay_off_the_public_network() {
    let config = valid();
    assert!(config.validate().is_ok());
    assert_eq!(config.port, DEFAULT_PORT);
    assert_eq!(config.path, "/v1");
    assert!(config.lan_only);
    assert_eq!(config.bind, BindMode::Lan);
}

#[test]
fn validate_rejects_each_out_of_range_field() {
    let cases: Vec<(&str, RemoteServerConfig, &str)> = vec![
        (
            "empty name",
            RemoteServerConfig {
                desktop_name: "  ".into(),
                ..valid()
            },
            "InvalidDesktopName",
        ),
        (
            "129-byte name",
            RemoteServerConfig {
                desktop_name: "n".repeat(129),
                ..valid()
            },
            "InvalidDesktopName",
        ),
        (
            "empty version",
            RemoteServerConfig {
                app_version: String::new(),
                ..valid()
            },
            "InvalidAppVersion",
        ),
        (
            "129-byte version",
            RemoteServerConfig {
                app_version: "v".repeat(129),
                ..valid()
            },
            "InvalidAppVersion",
        ),
        (
            "path without slash",
            RemoteServerConfig {
                path: "v1".into(),
                ..valid()
            },
            "InvalidPath",
        ),
        (
            "65-byte path",
            RemoteServerConfig {
                path: format!("/{}", "a".repeat(64)),
                ..valid()
            },
            "InvalidPath",
        ),
        (
            "zero pairing window",
            RemoteServerConfig {
                pairing_window: Duration::ZERO,
                ..valid()
            },
            "InvalidPairingWindow",
        ),
        (
            "601 s pairing window",
            RemoteServerConfig {
                pairing_window: Duration::from_secs(601),
                ..valid()
            },
            "InvalidPairingWindow",
        ),
        (
            "59 s session",
            RemoteServerConfig {
                session_lifetime: Duration::from_secs(59),
                ..valid()
            },
            "InvalidSessionLifetime",
        ),
        (
            "86401 s session",
            RemoteServerConfig {
                session_lifetime: Duration::from_secs(86_401),
                ..valid()
            },
            "InvalidSessionLifetime",
        ),
        (
            "zero ping",
            RemoteServerConfig {
                ping_interval: Duration::ZERO,
                ..valid()
            },
            "InvalidPingInterval",
        ),
        (
            "3601 s ping",
            RemoteServerConfig {
                ping_interval: Duration::from_secs(3_601),
                ..valid()
            },
            "InvalidPingInterval",
        ),
        (
            "zero idle",
            RemoteServerConfig {
                idle_timeout: Duration::ZERO,
                ..valid()
            },
            "InvalidIdleTimeout",
        ),
        (
            "3601 s idle",
            RemoteServerConfig {
                idle_timeout: Duration::from_secs(3_601),
                ..valid()
            },
            "InvalidIdleTimeout",
        ),
    ];
    for (label, config, expected) in cases {
        let error = config.validate().expect_err(label);
        assert!(
            format!("{error:?}").starts_with(expected),
            "{label}: got {error:?}, want {expected}"
        );
    }
}

#[test]
fn validate_accepts_the_boundary_values() {
    let edges = [
        RemoteServerConfig {
            desktop_name: "n".repeat(128),
            ..valid()
        },
        RemoteServerConfig {
            app_version: "v".repeat(128),
            ..valid()
        },
        RemoteServerConfig {
            path: format!("/{}", "a".repeat(63)),
            ..valid()
        },
        RemoteServerConfig {
            pairing_window: Duration::from_secs(1),
            ..valid()
        },
        RemoteServerConfig {
            pairing_window: Duration::from_secs(600),
            ..valid()
        },
        RemoteServerConfig {
            session_lifetime: Duration::from_secs(60),
            ..valid()
        },
        RemoteServerConfig {
            session_lifetime: Duration::from_secs(86_400),
            ..valid()
        },
        RemoteServerConfig {
            ping_interval: Duration::from_millis(1),
            ..valid()
        },
        RemoteServerConfig {
            idle_timeout: Duration::from_secs(3_600),
            ..valid()
        },
    ];
    for config in edges {
        assert!(config.validate().is_ok(), "{config:?}");
    }
}

#[test]
fn loopback_for_tests_binds_ephemeral_local_without_mdns() {
    let config = RemoteServerConfig::loopback_for_tests("/unused");
    assert_eq!(config.port, 0);
    assert_eq!(config.bind, BindMode::Loopback);
    assert_eq!(config.bind_addr, Some(IpAddr::V4(Ipv4Addr::LOCALHOST)));
    assert!(!config.advertise);
    assert!(config.validate().is_ok());
}

#[test]
fn advertised_host_prefers_the_explicit_override() {
    let config = RemoteServerConfig {
        advertised_host: Some("studio.local".into()),
        ..valid()
    };
    let bound = IpAddr::V4(Ipv4Addr::new(192, 168, 1, 20));
    assert_eq!(advertised_host(&config, bound), "studio.local");
}

#[test]
fn advertised_host_uses_a_concrete_bound_address_verbatim() {
    let cases = [
        (IpAddr::V4(Ipv4Addr::new(10, 0, 0, 7)), "10.0.0.7"),
        (IpAddr::V4(Ipv4Addr::LOCALHOST), "127.0.0.1"),
        (IpAddr::V6(Ipv6Addr::LOCALHOST), "::1"),
    ];
    for (bound, want) in cases {
        assert_eq!(advertised_host(&valid(), bound), want);
    }
}

#[test]
fn advertised_host_never_returns_an_unspecified_address() {
    for bound in [
        IpAddr::V4(Ipv4Addr::UNSPECIFIED),
        IpAddr::V6(Ipv6Addr::UNSPECIFIED),
    ] {
        let host = advertised_host(&valid(), bound);
        assert_ne!(host, "0.0.0.0");
        assert_ne!(host, "::");
        assert!(host.parse::<IpAddr>().is_ok(), "{host} is an IP");
    }
}

#[test]
fn lan_peer_classes_are_private_loopback_link_local_or_tailscale_only() {
    let cases: &[(&str, bool)] = &[
        ("127.0.0.1", true),
        ("10.1.2.3", true),
        ("172.16.0.1", true),
        ("192.168.0.9", true),
        ("169.254.10.10", true),
        ("100.63.255.255", false),
        ("100.64.0.0", true),
        ("100.127.255.255", true),
        ("100.128.0.0", false),
        ("8.8.8.8", false),
        ("1.1.1.1", false),
        ("::1", true),
        ("fd00::5", true),
        ("fe80::1", true),
        ("2001:4860:4860::8888", false),
        ("::ffff:192.168.1.5", true),
        ("::ffff:8.8.4.4", false),
        ("::ffff:100.64.0.1", true),
        ("::ffff:100.128.0.0", false),
    ];
    for (text, want) in cases {
        let ip: IpAddr = text.parse().unwrap();
        assert_eq!(is_lan_peer(ip), *want, "{text}");
    }
}

#[test]
fn lan_ipv4s_are_private_or_tailscale() {
    for ip in lan_ipv4s() {
        assert!(ip.is_private() || is_tailscale(ip), "{ip}");
    }
}

fn candidate(ip: [u8; 4], interface: &str, tunnel: bool) -> Candidate {
    Candidate {
        ip: Ipv4Addr::from(ip),
        interface: interface.to_string(),
        tunnel,
    }
}

#[test]
fn a_phone_gets_the_address_of_the_default_route() {
    let candidates = [
        candidate([172, 17, 0, 1], "docker0", false),
        candidate([192, 168, 1, 20], "eth0", false),
        candidate([192, 168, 1, 21], "wlan0", false),
    ];
    let wifi = Ipv4Addr::new(192, 168, 1, 21);
    assert_eq!(reachable(&candidates, Some(wifi)), Some(wifi));

    // An external Hyper-V switch takes over the real network card.
    let hyper_v = [
        candidate([172, 28, 0, 1], "vEthernet (WSL)", false),
        candidate([192, 168, 1, 20], "vEthernet (External)", false),
    ];
    let lan = Ipv4Addr::new(192, 168, 1, 20);
    assert_eq!(reachable(&hyper_v, Some(lan)), Some(lan));
}

#[test]
fn a_network_of_virtual_machines_is_skipped_without_a_default_route() {
    for name in [
        "docker0",
        "br-c38055c6d409",
        "virbr0",
        "vmnet8",
        "vEthernet (WSL (Hyper-V firewall))",
    ] {
        let candidates = [
            candidate([172, 17, 0, 1], name, false),
            candidate([192, 168, 1, 20], "br0", false),
        ];
        assert_eq!(
            reachable(&candidates, None),
            Some(Ipv4Addr::new(192, 168, 1, 20)),
            "{name}"
        );
    }
}

#[test]
fn a_vpn_that_takes_the_default_route_is_not_the_local_network() {
    let vpn = Ipv4Addr::new(10, 8, 0, 2);
    let candidates = [
        candidate([10, 8, 0, 2], "wg0", true),
        candidate([172, 17, 0, 1], "docker0", false),
        candidate([192, 168, 1, 20], "wlan0", false),
    ];
    assert_eq!(
        reachable(&candidates, Some(vpn)),
        Some(Ipv4Addr::new(192, 168, 1, 20))
    );
    // Nothing else is there: better than refusing to start.
    assert_eq!(reachable(&candidates[..1], Some(vpn)), Some(vpn));
    assert_eq!(reachable(&[], Some(vpn)), None);
}

#[test]
fn phones_reach_the_local_address_first_and_tailscale_as_well() {
    let lan = Ipv4Addr::new(192, 168, 1, 20);
    let tailscale = Ipv4Addr::new(100, 101, 102, 103);
    let candidates = [
        candidate([100, 101, 102, 103], "tailscale0", true),
        candidate([172, 17, 0, 1], "docker0", false),
        candidate([192, 168, 1, 20], "wlan0", false),
    ];
    // With an exit node, Tailscale holds the default route.
    for default_route in [Some(lan), Some(tailscale), None] {
        assert_eq!(listen_on(&candidates, default_route), [lan, tailscale]);
    }
    let public = Some(Ipv4Addr::new(203, 0, 113, 9));
    assert_eq!(listen_on(&candidates[..1], public), [tailscale]);
    assert!(listen_on(&candidates[..1], None).is_empty(), "offline");
    assert_eq!(listen_on(&candidates[1..], None), [lan]);
    assert!(listen_on(&[], None).is_empty());
}

#[test]
fn a_provider_address_in_the_tailscale_range_is_not_listened_on() {
    let cases = [
        ([100, 63, 255, 255], 32, "tailscale0", false),
        ([100, 64, 0, 0], 32, "tailscale0", true),
        ([100, 127, 255, 255], 32, "utun4", true),
        ([100, 128, 0, 0], 32, "tailscale0", false),
        ([100, 70, 1, 2], 30, "wwan0", false),
        ([100, 70, 1, 2], 10, "eth0", false),
        ([100, 70, 1, 2], 32, "ppp0", false),
        ([192, 168, 1, 20], 24, "eth0", true),
        ([10, 8, 0, 2], 32, "wg0", true),
        ([203, 0, 113, 9], 24, "eth0", false),
        ([127, 0, 0, 1], 8, "lo", false),
    ];
    for (ip, prefixlen, interface, want) in cases {
        let ip = Ipv4Addr::from(ip);
        assert_eq!(
            phones_may_use(ip, prefixlen, interface),
            want,
            "{ip}/{prefixlen} on {interface}"
        );
    }
}

#[test]
fn local_ipv4s_starts_with_loopback_and_has_no_duplicates() {
    let addresses = local_ipv4s();
    assert_eq!(addresses.first(), Some(&Ipv4Addr::LOCALHOST));
    let mut unique = addresses.clone();
    unique.sort();
    unique.dedup();
    assert_eq!(unique.len(), addresses.len());
}

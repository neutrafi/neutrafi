use super::*;

#[test]
fn lan_bind_refuses_without_a_private_address() {
    let error = lan_bind_ip(None).unwrap_err();
    assert_eq!(
        error.to_string(),
        "No local network connection found. Connect to Wi-Fi or Ethernet, then turn Remote on."
    );
}

#[test]
fn lan_bind_uses_the_private_address() {
    let ip = lan_bind_ip(Some(std::net::Ipv4Addr::new(192, 168, 1, 20))).unwrap();
    assert_eq!(ip, IpAddr::from([192, 168, 1, 20]));
}

#[test]
fn a_listener_moves_when_its_address_is_gone_or_nobody_uses_it() {
    let old = IpAddr::from([192, 168, 1, 20]);
    let new = std::net::Ipv4Addr::new(10, 0, 0, 7);
    let same = std::net::Ipv4Addr::new(192, 168, 1, 20);
    assert!(!should_move_from(old, Some(same), false, false));
    // Another network, or none at all.
    assert!(should_move_from(old, Some(new), true, true));
    assert!(should_move_from(old, None, true, false));
    // A better address appeared; a phone on the old one stays connected.
    assert!(should_move_from(old, Some(new), false, false));
    assert!(!should_move_from(old, Some(new), false, true));
}

#[test]
fn an_address_is_gone_when_no_interface_has_it() {
    assert!(!config::address_gone(IpAddr::from([127, 0, 0, 1])));
    assert!(config::address_gone(IpAddr::from([203, 0, 113, 9])));
}

use super::*;

#[test]
fn lan_bind_refuses_without_a_private_address() {
    let error = lan_bind_ips(Vec::new()).unwrap_err();
    assert_eq!(
        error.to_string(),
        "No local network connection found. Connect to Wi-Fi or Ethernet, then turn Remote on."
    );
}

#[test]
fn lan_bind_uses_the_private_address() {
    let ips = lan_bind_ips(vec![Ipv4Addr::new(192, 168, 1, 20)]).unwrap();
    assert_eq!(ips, [IpAddr::from([192, 168, 1, 20])]);
}

#[test]
fn a_listener_moves_when_its_address_is_gone_or_nobody_uses_it() {
    let old = &[IpAddr::from([192, 168, 1, 20])];
    let new = &[Ipv4Addr::new(10, 0, 0, 7)];
    let same = Ipv4Addr::new(192, 168, 1, 20);
    assert!(!should_move_from(old, &[same], false, false));
    // Another network, or none at all.
    assert!(should_move_from(old, new, true, true));
    assert!(should_move_from(old, &[], true, false));
    // A better address appeared; a phone on the old one stays connected.
    assert!(should_move_from(old, new, false, false));
    assert!(!should_move_from(old, new, false, true));
    // Tailscale went on.
    let both = &[same, Ipv4Addr::new(100, 101, 102, 103)];
    assert!(should_move_from(old, both, false, false));
    assert!(!should_move_from(old, both, false, true));
}

#[tokio::test]
async fn a_phone_connects_to_each_address_on_the_same_port() {
    let ips = [
        IpAddr::from(Ipv4Addr::LOCALHOST),
        IpAddr::from(std::net::Ipv6Addr::LOCALHOST),
    ];
    let listeners = open_listeners(&ips, 0, |text| panic!("{text}"))
        .await
        .unwrap();
    let port = listeners[0].local_addr().unwrap().port();
    for ip in ips {
        let phone = tokio::net::TcpStream::connect((ip, port)).await.unwrap();
        let (_stream, peer) = super::super::connection::accept_any(&listeners)
            .await
            .unwrap();
        assert_eq!(peer, phone.local_addr().unwrap());
    }
}

#[tokio::test]
async fn only_the_first_address_must_be_free() {
    let ip = IpAddr::from(Ipv4Addr::LOCALHOST);
    let warnings = std::cell::RefCell::new(Vec::new());
    // The second one is taken by the first.
    let listeners = open_listeners(&[ip, ip], 0, |text| {
        warnings.borrow_mut().push(text.to_string());
    })
    .await
    .unwrap();
    assert_eq!(listeners.len(), 1);
    assert_eq!(warnings.borrow().len(), 1);
    assert!(warnings.borrow()[0].starts_with("phones cannot connect to 127.0.0.1: "));

    let port = listeners[0].local_addr().unwrap().port();
    assert!(open_listeners(&[ip], port, |_| {}).await.is_err());
}

#[test]
fn an_address_is_gone_when_no_interface_has_it() {
    assert!(!config::address_gone(IpAddr::from([127, 0, 0, 1])));
    assert!(config::address_gone(IpAddr::from([203, 0, 113, 9])));
}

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

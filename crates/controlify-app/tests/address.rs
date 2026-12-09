use controlify_app::address::{AddressError, parse_address};

fn ok(s: &str) -> (String, u16) {
    parse_address(s).unwrap()
}

#[test]
fn ipv4_default_port() {
    assert_eq!(ok("10.8.0.12"), ("10.8.0.12".into(), 54546));
}

#[test]
fn ipv4_with_port() {
    assert_eq!(ok("10.8.0.12:6000"), ("10.8.0.12".into(), 6000));
}

#[test]
fn hostname() {
    assert_eq!(ok("mac.local"), ("mac.local".into(), 54546));
    assert_eq!(ok("mac.local:7"), ("mac.local".into(), 7));
}

#[test]
fn bracketed_v6_with_port() {
    assert_eq!(ok("[fe80::1]:7000"), ("fe80::1".into(), 7000));
}

#[test]
fn bracketed_v6_without_port() {
    assert_eq!(ok("[fe80::1]"), ("fe80::1".into(), 54546));
}

#[test]
fn bare_v6_default_port() {
    assert_eq!(ok("fe80::1"), ("fe80::1".into(), 54546));
}

#[test]
fn input_is_trimmed() {
    assert_eq!(ok("  mac.local:9 \n"), ("mac.local".into(), 9));
}

#[test]
fn rejects_bad_ports() {
    assert_eq!(parse_address("host:0"), Err(AddressError::BadPort));
    assert_eq!(parse_address("host:abc"), Err(AddressError::BadPort));
    assert_eq!(parse_address("host:70000"), Err(AddressError::BadPort));
    assert_eq!(parse_address("[fe80::1]:0"), Err(AddressError::BadPort));
}

#[test]
fn rejects_empty() {
    assert_eq!(parse_address("  "), Err(AddressError::Empty));
    assert_eq!(parse_address(""), Err(AddressError::Empty));
}

#[test]
fn rejects_empty_host_and_bad_brackets() {
    assert_eq!(parse_address(":6000"), Err(AddressError::Empty));
    assert_eq!(parse_address("[fe80::1"), Err(AddressError::BadHost));
    assert_eq!(parse_address("[]:5"), Err(AddressError::Empty));
}

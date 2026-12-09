use std::net::IpAddr;
use std::time::{Duration, Instant};

use controlify_app::visibility::{DECLINE_IGNORE, DeclineList, RECEIVE_WINDOW, Visibility};

const MIN: Duration = Duration::from_secs(60);

#[test]
fn window_expires_after_10_min() {
    let t0 = Instant::now();
    let mut v = Visibility::new(RECEIVE_WINDOW);
    assert!(!v.is_on());
    v.turn_on(t0);
    assert!(v.is_on());
    assert!(!v.tick(t0 + 9 * MIN));
    assert!(v.is_on());
    assert!(v.tick(t0 + 10 * MIN));
    assert!(!v.is_on());
    assert!(!v.tick(t0 + 11 * MIN), "only reports the turn-off once");
}

#[test]
fn window_expiring_mid_session_waits_for_end() {
    let t0 = Instant::now();
    let mut v = Visibility::new(RECEIVE_WINDOW);
    v.turn_on(t0);
    v.session_started();
    assert!(!v.tick(t0 + 15 * MIN));
    assert!(v.is_on());
    v.session_ended();
    assert!(!v.is_on());
}

#[test]
fn session_end_turns_off_even_with_time_left() {
    let t0 = Instant::now();
    let mut v = Visibility::new(RECEIVE_WINDOW);
    v.turn_on(t0);
    v.session_started();
    v.session_ended();
    assert!(!v.is_on());
    assert!(!v.tick(t0 + MIN));
}

#[test]
fn turn_off_is_manual_and_silent() {
    let t0 = Instant::now();
    let mut v = Visibility::new(RECEIVE_WINDOW);
    v.turn_on(t0);
    v.turn_off();
    assert!(!v.is_on());
    assert!(!v.tick(t0 + 20 * MIN));
}

#[test]
fn turn_on_again_restarts_window() {
    let t0 = Instant::now();
    let mut v = Visibility::new(RECEIVE_WINDOW);
    v.turn_on(t0);
    v.turn_on(t0 + 5 * MIN);
    assert!(!v.tick(t0 + 12 * MIN));
    assert!(v.tick(t0 + 15 * MIN));
}

#[test]
fn custom_window() {
    let t0 = Instant::now();
    let mut v = Visibility::new(Duration::from_millis(50));
    v.turn_on(t0);
    assert!(v.tick(t0 + Duration::from_millis(50)));
}

fn ip(s: &str) -> IpAddr {
    s.parse().unwrap()
}

#[test]
fn decline_ignores_id_or_ip_for_60s() {
    let t0 = Instant::now();
    let mut d = DeclineList::new(DECLINE_IGNORE);
    d.decline("abc", ip("10.0.0.5"), t0);
    let t = t0 + Duration::from_secs(59);
    assert!(d.is_ignored("abc", ip("10.0.0.99"), t), "same id, new ip");
    assert!(d.is_ignored("zzz", ip("10.0.0.5"), t), "new id, same ip");
    assert!(!d.is_ignored("zzz", ip("10.0.0.99"), t));
}

#[test]
fn decline_expires() {
    let t0 = Instant::now();
    let mut d = DeclineList::new(DECLINE_IGNORE);
    d.decline("abc", ip("10.0.0.5"), t0);
    assert!(!d.is_ignored("abc", ip("10.0.0.5"), t0 + MIN));
    assert!(!d.is_ignored("abc", ip("10.0.0.5"), t0 + MIN + MIN));
}

#[test]
fn redecline_extends_ignore() {
    let t0 = Instant::now();
    let mut d = DeclineList::new(DECLINE_IGNORE);
    d.decline("abc", ip("10.0.0.5"), t0);
    d.decline("abc", ip("10.0.0.5"), t0 + Duration::from_secs(50));
    assert!(d.is_ignored("abc", ip("10.0.0.5"), t0 + Duration::from_secs(100)));
}

#[test]
fn deadline_is_window_end_outside_sessions() {
    let t0 = Instant::now();
    let mut v = Visibility::new(RECEIVE_WINDOW);
    assert_eq!(v.deadline(), None);
    v.turn_on(t0);
    assert_eq!(v.deadline(), Some(t0 + RECEIVE_WINDOW));
    v.session_started();
    assert_eq!(v.deadline(), None, "no expiry during a session");
}

mod common;

use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener};
use std::thread;
use std::time::{Duration, Instant};

use common::{TestPeer, WAIT, short_timing};
use controlify_app::runtime::{Failure, RuntimeCommand, RuntimeEvent, Target, Timing};
use controlify_app::sanitize::os_name;
use controlify_net::identity::Identity;
use controlify_net::msg::{Mode, Msg};
use controlify_net::session::{Session, SessionEvent};

fn request(from: &TestPeer, to: SocketAddr) {
    from.send(RuntimeCommand::Connect {
        target: Target::Address(to.to_string()),
        mode: Mode::RemoteControl,
    });
}

fn failed(peer: &mut TestPeer, timeout: Duration) -> Failure {
    match peer.wait_for(timeout, |e| matches!(e, RuntimeEvent::RequestFailed { .. })) {
        RuntimeEvent::RequestFailed { failure, .. } => failure,
        _ => unreachable!(),
    }
}

fn is_incoming(e: &RuntimeEvent) -> bool {
    matches!(e, RuntimeEvent::Incoming { .. })
}

fn with_timing(edit: impl FnOnce(&mut Timing)) -> TestPeer {
    let mut timing = short_timing();
    edit(&mut timing);
    TestPeer::start(timing)
}

#[test]
fn receiving_reports_port_and_off_by_default() {
    let mut a = TestPeer::start(short_timing());
    a.wait_for(WAIT, |e| {
        *e == RuntimeEvent::Receiving {
            on: false,
            addr: None,
        }
    });

    // Nothing listens on a port that was just released.
    let port = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let target = format!("127.0.0.1:{port}");
    a.send(RuntimeCommand::Connect {
        target: Target::Address(target.clone()),
        mode: Mode::FileTransfer,
    });
    assert_eq!(failed(&mut a, WAIT), Failure::Unreachable { addr: target });

    let mut b = TestPeer::start(short_timing());
    b.wait_for(WAIT, |e| {
        matches!(e, RuntimeEvent::Receiving { on: false, .. })
    });
    assert_ne!(b.receive().port(), 0);
}

#[test]
fn request_shows_same_sas_on_both_sides() {
    let mut a = TestPeer::start(short_timing());
    let mut b = TestPeer::start(short_timing());
    let addr = b.receive();
    request(&a, addr);

    let RuntimeEvent::Waiting { name, mode, sas } =
        a.wait_for(WAIT, |e| matches!(e, RuntimeEvent::Waiting { .. }))
    else {
        unreachable!()
    };
    assert_eq!(name, addr.to_string());
    assert_eq!(mode, Mode::RemoteControl);

    let RuntimeEvent::Incoming {
        from,
        mode,
        sas: b_sas,
    } = b.wait_for(WAIT, is_incoming)
    else {
        unreachable!()
    };
    assert_eq!(sas, b_sas);
    assert_eq!(sas.len(), 6);
    assert_eq!(mode, Mode::RemoteControl);
    assert_eq!(from.id, a.id);
    assert_eq!(from.name, format!("peer-{}", a.id));
    assert_eq!(from.os, os_name(std::env::consts::OS));
    assert_eq!(from.ip, Some(IpAddr::V4(Ipv4Addr::LOCALHOST)));
}

#[test]
fn accept_starts_session_both_sides() {
    let mut a = TestPeer::start(short_timing());
    let mut b = TestPeer::start(short_timing());
    request(&a, b.receive());
    b.wait_for(WAIT, is_incoming);
    b.send(RuntimeCommand::Answer { accept: true });

    let RuntimeEvent::SessionStarted {
        mode,
        initiator,
        peer,
    } = a.wait_for(WAIT, |e| matches!(e, RuntimeEvent::SessionStarted { .. }))
    else {
        unreachable!()
    };
    assert!(initiator);
    assert_eq!(mode, Mode::RemoteControl);
    assert_eq!(peer.id, b.id);
    assert_eq!(peer.os, os_name(std::env::consts::OS));

    let RuntimeEvent::SessionStarted {
        initiator, peer, ..
    } = b.wait_for(WAIT, |e| matches!(e, RuntimeEvent::SessionStarted { .. }))
    else {
        unreachable!()
    };
    assert!(!initiator);
    assert_eq!(peer.id, a.id);
}

#[test]
fn decline_reports_declined_and_ignores_for_window() {
    let mut a = TestPeer::start(short_timing());
    let mut c = TestPeer::start(short_timing());
    // Long window: this test outlives the 700 ms ignore period.
    let mut b = with_timing(|t| t.receive_window = Duration::from_secs(30));
    let addr = b.receive();

    request(&a, addr);
    b.wait_for(WAIT, is_incoming);
    b.send(RuntimeCommand::Answer { accept: false });
    assert_eq!(failed(&mut a, WAIT), Failure::Declined);
    let declined_at = Instant::now();

    // Same device again, and a fresh identity from the same IP: silent Declined.
    request(&a, addr);
    assert_eq!(failed(&mut a, WAIT), Failure::Declined);
    request(&c, addr);
    assert_eq!(failed(&mut c, WAIT), Failure::Declined);
    assert!(declined_at.elapsed() < Duration::from_millis(700));
    b.assert_none(Duration::from_millis(100), is_incoming);

    thread::sleep(Duration::from_millis(800).saturating_sub(declined_at.elapsed()));
    request(&a, addr);
    let RuntimeEvent::Incoming { from, .. } = b.wait_for(WAIT, is_incoming) else {
        unreachable!()
    };
    assert_eq!(from.id, a.id);
}

#[test]
fn second_request_while_dialog_open_is_busy() {
    let a = with_timing(|t| t.answer_timeout = Duration::from_secs(10));
    let mut b = TestPeer::start(short_timing());
    let mut c = TestPeer::start(short_timing());
    let addr = b.receive();
    request(&a, addr);
    b.wait_for(WAIT, is_incoming);

    request(&c, addr);
    assert_eq!(failed(&mut c, WAIT), Failure::Busy);
    b.assert_none(Duration::from_millis(200), is_incoming);
}

#[test]
fn requester_cancel_dismisses_dialog() {
    // Long answer timeout, so only the cancel can dismiss the dialog.
    let a = with_timing(|t| t.answer_timeout = Duration::from_secs(10));
    let mut b = TestPeer::start(short_timing());
    request(&a, b.receive());
    b.wait_for(WAIT, is_incoming);

    a.send(RuntimeCommand::CancelOutgoing);
    b.wait_for(Duration::from_secs(3), |e| {
        *e == RuntimeEvent::IncomingCancelled
    });
}

#[test]
fn no_answer_times_out() {
    let mut a = TestPeer::start(short_timing());
    let mut b = TestPeer::start(short_timing());
    request(&a, b.receive());
    b.wait_for(WAIT, is_incoming);

    let started = Instant::now();
    assert_eq!(failed(&mut a, WAIT), Failure::NoAnswer);
    assert!(started.elapsed() < Duration::from_secs(2));
    b.wait_for(WAIT, |e| *e == RuntimeEvent::IncomingCancelled);
}

#[test]
fn hostile_name_is_sanitized() {
    let mut b = TestPeer::start(short_timing());
    let addr = b.receive();
    let (session, _events) = Session::connect(addr, &Identity::generate()).unwrap();
    session
        .send(Msg::Request {
            mode: Mode::FileTransfer,
            device_name: "\u{202E}evil".repeat(5000),
            os: "beos".into(),
        })
        .unwrap();

    let RuntimeEvent::Incoming { from, mode, .. } = b.wait_for(WAIT, is_incoming) else {
        unreachable!()
    };
    assert_eq!(mode, Mode::FileTransfer);
    assert!(from.name.len() <= 64, "{} bytes", from.name.len());
    assert!(!from.name.contains('\u{202E}'));
    assert!(from.name.starts_with("evil"));
    assert_eq!(from.os, "other");
    session.close();
}

#[test]
fn message_before_request_closes_silently() {
    // Long request wait, so only the stray message can close the session.
    let mut b = with_timing(|t| t.request_wait = Duration::from_secs(10));
    let addr = b.receive();
    let (session, events) = Session::connect(addr, &Identity::generate()).unwrap();
    session
        .send(Msg::Key {
            hid_usage: 4,
            down: true,
        })
        .unwrap();

    assert_eq!(
        events.recv_timeout(Duration::from_secs(3)),
        Ok(SessionEvent::Closed { by_peer: true })
    );
    b.assert_none(Duration::from_millis(200), is_incoming);
}

#[test]
fn session_end_turns_receiving_off() {
    let mut a = TestPeer::start(short_timing());
    // Long window: the only turn-off is the session end.
    let mut b = with_timing(|t| t.receive_window = Duration::from_secs(30));
    request(&a, b.receive());
    b.wait_for(WAIT, is_incoming);
    b.send(RuntimeCommand::Answer { accept: true });
    a.wait_for(WAIT, |e| matches!(e, RuntimeEvent::SessionStarted { .. }));
    b.wait_for(WAIT, |e| matches!(e, RuntimeEvent::SessionStarted { .. }));

    b.send(RuntimeCommand::EndSession);
    b.wait_for(WAIT, |e| {
        *e == RuntimeEvent::SessionEnded { by_peer: false }
    });
    b.wait_for(WAIT, |e| {
        *e == RuntimeEvent::Receiving {
            on: false,
            addr: None,
        }
    });
    a.wait_for(WAIT, |e| *e == RuntimeEvent::SessionEnded { by_peer: true });
}

#[test]
fn receive_window_expires() {
    let mut b = TestPeer::start(short_timing());
    b.receive();
    let on_at = Instant::now();
    b.wait_for(WAIT, |e| {
        matches!(e, RuntimeEvent::Receiving { on: false, .. })
    });
    let after = on_at.elapsed();
    assert!(
        after >= Duration::from_millis(900) && after < Duration::from_secs(3),
        "{after:?}"
    );
}

#[test]
fn silent_connection_is_dropped_after_request_wait() {
    let mut b = TestPeer::start(short_timing());
    let addr = b.receive();
    let (_session, events) = Session::connect(addr, &Identity::generate()).unwrap();
    assert_eq!(
        events.recv_timeout(Duration::from_secs(3)),
        Ok(SessionEvent::Closed { by_peer: true })
    );
    b.assert_none(Duration::from_millis(100), is_incoming);

    // B is idle again: a real request gets a dialog, not Busy.
    let a = TestPeer::start(short_timing());
    request(&a, addr);
    b.wait_for(WAIT, is_incoming);
}

#[test]
fn second_message_during_dialog_cancels_it() {
    let mut b = with_timing(|t| t.receive_window = Duration::from_secs(30));
    let addr = b.receive();
    let (session, events) = Session::connect(addr, &Identity::generate()).unwrap();
    let req = Msg::Request {
        mode: Mode::RemoteControl,
        device_name: "x".into(),
        os: "linux".into(),
    };
    session.send(req.clone()).unwrap();
    b.wait_for(WAIT, is_incoming);

    session.send(req).unwrap();
    b.wait_for(WAIT, |e| *e == RuntimeEvent::IncomingCancelled);
    assert_eq!(
        events.recv_timeout(Duration::from_secs(3)),
        Ok(SessionEvent::Closed { by_peer: true })
    );
    b.assert_none(Duration::from_millis(100), is_incoming);
}

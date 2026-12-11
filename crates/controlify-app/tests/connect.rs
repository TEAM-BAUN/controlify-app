mod common;

use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use common::{TestPeer, WAIT, confirm, short_timing};
use controlify_app::runtime::{Failure, RuntimeCommand, RuntimeEvent, Target, Timing};
use controlify_app::sanitize::os_name;
use controlify_net::identity::Identity;
use controlify_net::listener::DEFAULT_PORT;
use controlify_net::msg::{Mode, Msg};
use controlify_net::secure::handshake_responder;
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

/// Waits for the next dialog and returns its request id.
fn next_request(peer: &mut TestPeer) -> u64 {
    match peer.wait_for(WAIT, is_incoming) {
        RuntimeEvent::Incoming { request, .. } => request,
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

    // Holding the default port gives B a dynamic one, which no other test's
    // listener takes over after B shuts it down.
    let _hold = TcpListener::bind(("0.0.0.0", DEFAULT_PORT));
    let mut b = TestPeer::start(short_timing());
    b.wait_for(WAIT, |e| {
        matches!(e, RuntimeEvent::Receiving { on: false, .. })
    });
    let addr = b.receive();
    assert_ne!(addr.port(), 0);
    b.send(RuntimeCommand::SetReceiving(false));
    b.wait_for(WAIT, |e| {
        matches!(e, RuntimeEvent::Receiving { on: false, .. })
    });

    let target = addr.to_string();
    a.send(RuntimeCommand::Connect {
        target: Target::Address(target.clone()),
        mode: Mode::FileTransfer,
    });
    assert_eq!(failed(&mut a, WAIT), Failure::Unreachable { addr: target });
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
        ..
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
    let request = next_request(&mut b);
    b.send(RuntimeCommand::Answer {
        request,
        accept: true,
    });
    confirm(&mut a);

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
    const IGNORE: Duration = Duration::from_secs(2);
    let mut a = with_timing(|t| t.answer_timeout = Duration::from_secs(10));
    let mut c = TestPeer::start(short_timing());
    let mut b = with_timing(|t| {
        t.receive_window = Duration::from_secs(30);
        t.decline_ignore = IGNORE;
    });
    let addr = b.receive();

    request(&a, addr);
    let request_id = next_request(&mut b);
    // Before B declines, so the in-window check below errs on the safe side.
    let before_decline = Instant::now();
    b.send(RuntimeCommand::Answer {
        request: request_id,
        accept: false,
    });
    assert_eq!(failed(&mut a, WAIT), Failure::Declined);
    // After B declined, so the expiry wait below errs on the safe side.
    let after_decline = Instant::now();

    // Same device again, and a fresh identity from the same IP: silent Declined.
    request(&a, addr);
    assert_eq!(failed(&mut a, WAIT), Failure::Declined);
    request(&c, addr);
    assert_eq!(failed(&mut c, WAIT), Failure::Declined);
    b.assert_none(Duration::from_millis(100), is_incoming);
    assert!(
        before_decline.elapsed() < IGNORE,
        "test too slow to check the window"
    );

    thread::sleep((IGNORE + Duration::from_millis(200)).saturating_sub(after_decline.elapsed()));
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
    let request = next_request(&mut b);
    b.send(RuntimeCommand::Answer {
        request,
        accept: true,
    });
    confirm(&mut a);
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
fn silent_connection_is_dropped_and_its_ip_ignored() {
    // Decline ignore longer than the receive window would leave.
    let mut b = with_timing(|t| {
        t.receive_window = Duration::from_secs(30);
        t.decline_ignore = Duration::from_secs(2);
    });
    let addr = b.receive();
    let (_session, events) = Session::connect(addr, &Identity::generate()).unwrap();
    assert_eq!(
        events.recv_timeout(Duration::from_secs(3)),
        Ok(SessionEvent::Closed { by_peer: true })
    );
    b.assert_none(Duration::from_millis(100), is_incoming);

    // Its IP (every test peer is 127.0.0.1) is turned away for a while.
    let mut a = TestPeer::start(short_timing());
    request(&a, addr);
    assert_eq!(failed(&mut a, WAIT), Failure::Declined);
    b.assert_none(Duration::from_millis(100), is_incoming);
}

/// A connection that has not sent its `Request` does not make this
/// machine busy: a real request replaces it.
#[test]
fn pending_connection_does_not_make_the_receiver_busy() {
    let mut b = with_timing(|t| {
        t.request_wait = Duration::from_secs(10);
        t.receive_window = Duration::from_secs(30);
    });
    let addr = b.receive();
    let pending = silent_session(addr);

    let a = TestPeer::start(short_timing());
    request(&a, addr);
    b.wait_for(WAIT, is_incoming);
    assert_closed_silently(&pending);
}

#[test]
fn newer_pending_connection_replaces_the_older() {
    let mut b = with_timing(|t| {
        t.request_wait = Duration::from_secs(10);
        t.receive_window = Duration::from_secs(30);
    });
    let addr = b.receive();
    let first = silent_session(addr);
    let (second, second_events) = Session::connect(addr, &Identity::generate()).unwrap();
    assert_closed_silently(&first);
    // The newer one is the pending session: its Request opens the dialog.
    second
        .send(Msg::Request {
            mode: Mode::FileTransfer,
            device_name: "second".into(),
            os: "linux".into(),
        })
        .unwrap();
    let RuntimeEvent::Incoming { from, .. } = b.wait_for(WAIT, is_incoming) else {
        unreachable!()
    };
    assert_eq!(from.name, "second");
    assert!(second_events.try_recv().is_err());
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

/// Raw session from a fresh identity that sends nothing, so B stays in the
/// pending state. Sleeps briefly so B's coordinator has taken it.
fn silent_session(addr: SocketAddr) -> mpsc::Receiver<SessionEvent> {
    // Dropping the handle does not close the session.
    let (_, events) = Session::connect(addr, &Identity::generate()).unwrap();
    thread::sleep(Duration::from_millis(200));
    events
}

fn assert_closed_silently(events: &mpsc::Receiver<SessionEvent>) {
    assert_eq!(
        events.recv_timeout(Duration::from_secs(3)),
        Ok(SessionEvent::Closed { by_peer: true }),
        "closed without an Answer"
    );
}

#[test]
fn stale_answer_is_ignored() {
    let a1 = with_timing(|t| t.answer_timeout = Duration::from_secs(10));
    let mut a2 = with_timing(|t| t.answer_timeout = Duration::from_secs(10));
    let mut b = with_timing(|t| t.receive_window = Duration::from_secs(30));
    let addr = b.receive();

    request(&a1, addr);
    let first = next_request(&mut b);
    a1.send(RuntimeCommand::CancelOutgoing);
    b.wait_for(WAIT, |e| *e == RuntimeEvent::IncomingCancelled);
    request(&a2, addr);
    let second = next_request(&mut b);
    assert_ne!(first, second);

    b.send(RuntimeCommand::Answer {
        request: first,
        accept: true,
    });
    b.assert_none(Duration::from_millis(300), |e| {
        matches!(e, RuntimeEvent::SessionStarted { .. })
    });
    b.send(RuntimeCommand::Answer {
        request: second,
        accept: true,
    });
    confirm(&mut a2);
    a2.wait_for(WAIT, |e| matches!(e, RuntimeEvent::SessionStarted { .. }));
}

#[test]
fn connect_while_dialog_open_is_busy() {
    let a = with_timing(|t| t.answer_timeout = Duration::from_secs(10));
    let mut b = TestPeer::start(short_timing());
    let mut c = TestPeer::start(short_timing());
    let b_addr = b.receive();
    let c_addr = c.receive();
    request(&a, b_addr);
    b.wait_for(WAIT, is_incoming);

    request(&b, c_addr);
    assert_eq!(failed(&mut b, WAIT), Failure::Busy);
    c.assert_none(Duration::from_millis(200), is_incoming);
}

#[test]
fn connect_while_pending_drops_the_pending_session() {
    let mut b = with_timing(|t| t.request_wait = Duration::from_secs(10));
    let mut c = TestPeer::start(short_timing());
    let b_addr = b.receive();
    let c_addr = c.receive();
    let pending = silent_session(b_addr);

    request(&b, c_addr);
    c.wait_for(WAIT, is_incoming);
    assert_closed_silently(&pending);
}

#[test]
fn receiving_off_cancels_pending_and_dialog() {
    let mut b = with_timing(|t| {
        t.request_wait = Duration::from_secs(10);
        t.receive_window = Duration::from_secs(30);
    });
    let addr = b.receive();
    let pending = silent_session(addr);
    b.send(RuntimeCommand::SetReceiving(false));
    assert_closed_silently(&pending);

    let addr = b.receive();
    let mut a = with_timing(|t| t.answer_timeout = Duration::from_secs(10));
    request(&a, addr);
    b.wait_for(WAIT, is_incoming);
    b.send(RuntimeCommand::SetReceiving(false));
    b.wait_for(WAIT, |e| *e == RuntimeEvent::IncomingCancelled);
    assert_eq!(failed(&mut a, WAIT), Failure::Lost);
}

#[test]
fn window_expiry_closes_pending_but_keeps_dialog() {
    let mut b = with_timing(|t| t.request_wait = Duration::from_secs(10));
    let addr = b.receive();
    let pending = silent_session(addr);
    let started = Instant::now();
    assert_closed_silently(&pending);
    assert!(started.elapsed() < Duration::from_secs(3));

    let addr = b.receive();
    let mut a = with_timing(|t| t.answer_timeout = Duration::from_secs(10));
    request(&a, addr);
    let request_id = next_request(&mut b);
    b.wait_for(WAIT, |e| {
        matches!(e, RuntimeEvent::Receiving { on: false, .. })
    });
    b.assert_none(Duration::from_millis(200), |e| {
        *e == RuntimeEvent::IncomingCancelled
    });
    b.send(RuntimeCommand::Answer {
        request: request_id,
        accept: true,
    });
    confirm(&mut a);
    a.wait_for(WAIT, |e| matches!(e, RuntimeEvent::SessionStarted { .. }));
}

#[test]
fn non_answer_message_while_waiting_is_lost() {
    let socket = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = socket.local_addr().unwrap();
    // A fake target that sends a key event instead of an answer.
    thread::spawn(move || {
        let (stream, _) = socket.accept().unwrap();
        let channel = handshake_responder(stream, &Identity::generate()).unwrap();
        let (session, events) = Session::from_channel(channel);
        let _ = events.recv();
        let _ = session.send(Msg::Key {
            hid_usage: 4,
            down: true,
        });
        let _ = events.recv_timeout(Duration::from_secs(5));
    });

    let mut a = with_timing(|t| t.answer_timeout = Duration::from_secs(10));
    request(&a, addr);
    a.wait_for(WAIT, |e| matches!(e, RuntimeEvent::Waiting { .. }));
    assert_eq!(failed(&mut a, WAIT), Failure::Lost);
}

/// A accepted by B: returns A's code-check request id after checking that
/// it shows B's code.
fn accepted(a: &mut TestPeer, b: &mut TestPeer) -> u64 {
    request(a, b.receive());
    let RuntimeEvent::Incoming {
        request,
        sas: b_sas,
        ..
    } = b.wait_for(WAIT, is_incoming)
    else {
        unreachable!()
    };
    b.send(RuntimeCommand::Answer {
        request,
        accept: true,
    });
    let RuntimeEvent::ConfirmCode {
        request, sas, mode, ..
    } = a.wait_for(WAIT, |e| matches!(e, RuntimeEvent::ConfirmCode { .. }))
    else {
        unreachable!()
    };
    assert_eq!(sas, b_sas);
    assert_eq!(mode, Mode::RemoteControl);
    request
}

fn is_started(e: &RuntimeEvent) -> bool {
    matches!(e, RuntimeEvent::SessionStarted { .. })
}

#[test]
fn accepted_answer_waits_for_the_code_check() {
    let mut a = with_timing(|t| t.answer_timeout = Duration::from_secs(10));
    let mut b = with_timing(|t| t.receive_window = Duration::from_secs(30));
    let request = accepted(&mut a, &mut b);
    // The target runs its side; the requester starts nothing yet.
    b.wait_for(WAIT, is_started);
    a.assert_none(Duration::from_millis(300), is_started);

    a.send(RuntimeCommand::ConfirmCode {
        request,
        accept: true,
    });
    a.wait_for(WAIT, is_started);
}

#[test]
fn rejected_code_closes_the_session() {
    let mut a = with_timing(|t| t.answer_timeout = Duration::from_secs(10));
    let mut b = with_timing(|t| t.receive_window = Duration::from_secs(30));
    let request = accepted(&mut a, &mut b);
    b.wait_for(WAIT, is_started);

    a.send(RuntimeCommand::ConfirmCode {
        request,
        accept: false,
    });
    a.wait_for(WAIT, |e| *e == RuntimeEvent::ConfirmCancelled);
    b.wait_for(WAIT, |e| *e == RuntimeEvent::SessionEnded { by_peer: true });
    assert!(!a.log.iter().any(is_started));
}

#[test]
fn stale_confirm_is_ignored() {
    let mut a = with_timing(|t| t.answer_timeout = Duration::from_secs(10));
    let mut b = with_timing(|t| t.receive_window = Duration::from_secs(30));
    let request = accepted(&mut a, &mut b);

    a.send(RuntimeCommand::ConfirmCode {
        request: request + 1,
        accept: true,
    });
    a.send(RuntimeCommand::ConfirmCode {
        request: request - 1,
        accept: false,
    });
    a.assert_none(Duration::from_millis(300), |e| {
        is_started(e) || *e == RuntimeEvent::ConfirmCancelled
    });
    a.send(RuntimeCommand::ConfirmCode {
        request,
        accept: true,
    });
    a.wait_for(WAIT, is_started);
}

#[test]
fn unconfirmed_code_times_out() {
    // Answer timeout 500 ms (short timing) also bounds the code check.
    let mut a = TestPeer::start(short_timing());
    let mut b = with_timing(|t| t.receive_window = Duration::from_secs(30));
    accepted(&mut a, &mut b);
    a.wait_for(WAIT, |e| *e == RuntimeEvent::ConfirmCancelled);
    b.wait_for(WAIT, |e| *e == RuntimeEvent::SessionEnded { by_peer: true });
    assert!(!a.log.iter().any(is_started));
}

#[test]
fn target_ending_during_the_code_check_is_lost() {
    let mut a = with_timing(|t| t.answer_timeout = Duration::from_secs(10));
    let mut b = with_timing(|t| t.receive_window = Duration::from_secs(30));
    accepted(&mut a, &mut b);
    b.wait_for(WAIT, is_started);
    b.send(RuntimeCommand::EndSession);
    assert_eq!(failed(&mut a, WAIT), Failure::Lost);
    assert!(!a.log.iter().any(is_started));
}

/// A raw target that accepts and records what the requester sends.
#[test]
fn requester_sends_nothing_until_confirmed() {
    let socket = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = socket.local_addr().unwrap();
    let (seen_tx, seen) = mpsc::channel();
    thread::spawn(move || {
        let (stream, _) = socket.accept().unwrap();
        let channel = handshake_responder(stream, &Identity::generate()).unwrap();
        let (session, events) = Session::from_channel(channel);
        let _ = events.recv_timeout(Duration::from_secs(5));
        let _ = session.send(Msg::Answer {
            accepted: true,
            reason: None,
            os: "linux".into(),
        });
        for event in events {
            if seen_tx.send(event).is_err() {
                break;
            }
        }
        drop(session);
    });

    let mut a = with_timing(|t| t.answer_timeout = Duration::from_secs(10));
    request(&a, addr);
    let RuntimeEvent::ConfirmCode { request, .. } =
        a.wait_for(WAIT, |e| matches!(e, RuntimeEvent::ConfirmCode { .. }))
    else {
        unreachable!()
    };
    assert_eq!(
        seen.recv_timeout(Duration::from_millis(500)),
        Err(mpsc::RecvTimeoutError::Timeout),
        "the requester sent something before the code check"
    );
    a.send(RuntimeCommand::ConfirmCode {
        request,
        accept: true,
    });
    a.wait_for(WAIT, is_started);
    assert_eq!(
        seen.recv_timeout(WAIT),
        Ok(SessionEvent::Msg(Msg::Quality(
            controlify_net::msg::Quality::Auto
        )))
    );
}

/// Cancel while the TCP connect or handshake is still running (no
/// `Waiting` yet): the attempt is dropped and the next request goes out.
#[test]
fn cancel_before_waiting_drops_the_attempt() {
    // Accepts TCP but never answers the handshake.
    let silent = TcpListener::bind("127.0.0.1:0").unwrap();
    let silent_addr = silent.local_addr().unwrap();
    let mut a = with_timing(|t| t.answer_timeout = Duration::from_secs(10));
    let mut b = TestPeer::start(short_timing());
    let b_addr = b.receive();

    request(&a, silent_addr);
    a.send(RuntimeCommand::CancelOutgoing);
    request(&a, b_addr);
    b.wait_for(WAIT, is_incoming);
    a.wait_for(WAIT, |e| matches!(e, RuntimeEvent::Waiting { .. }));
    assert!(
        !a.log
            .iter()
            .any(|e| matches!(e, RuntimeEvent::RequestFailed { .. })),
        "{:?}",
        a.log
    );
    drop(silent);
}

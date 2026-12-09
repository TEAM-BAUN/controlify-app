use std::net::{TcpListener, TcpStream};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::thread;
use std::time::Duration;

use controlify_net::identity::Identity;
use controlify_net::msg::{Codec, Mode, Msg, RejectReason};
use controlify_net::secure::{SecureChannel, handshake_initiator, handshake_responder};
use controlify_net::session::{SendError, Session, SessionEvent};

const WAIT: Duration = Duration::from_secs(2);

fn channels() -> (SecureChannel, SecureChannel) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let server = thread::spawn(move || {
        let (s, _) = listener.accept().unwrap();
        handshake_responder(s, &Identity::generate()).unwrap()
    });
    let client = handshake_initiator(TcpStream::connect(addr).unwrap(), &Identity::generate());
    (client.unwrap(), server.join().unwrap())
}

type Side = (Session, Receiver<SessionEvent>);

fn sessions() -> (Side, Side) {
    let (a, b) = channels();
    (Session::from_channel(a), Session::from_channel(b))
}

fn next_msg(rx: &Receiver<SessionEvent>) -> Msg {
    match rx.recv_timeout(WAIT).expect("event") {
        SessionEvent::Msg(m) => m,
        other => panic!("expected message, got {other:?}"),
    }
}

#[test]
fn roundtrip_msgs() {
    let ((a, _arx), (_b, brx)) = sessions();
    let sent = vec![
        Msg::Request {
            mode: Mode::FileTransfer,
            device_name: "A".into(),
            os: "linux".into(),
        },
        Msg::Answer {
            accepted: false,
            reason: Some(RejectReason::Declined),
            os: "macos".into(),
        },
        Msg::Key {
            hid_usage: 0x2c,
            down: true,
        },
    ];
    for m in &sent {
        a.send(m.clone()).unwrap();
    }
    for m in sent {
        assert_eq!(next_msg(&brx), m);
    }
}

#[test]
fn control_overtakes_file_backlog() {
    let ((a, _arx), (_b, brx)) = sessions();
    for i in 0..200 {
        a.send(Msg::FileData {
            id: i,
            bytes: vec![0u8; 60 * 1024],
        })
        .unwrap();
    }
    a.send(Msg::Key {
        hid_usage: 0x04,
        down: true,
    })
    .unwrap();

    let mut key_at = None;
    for n in 0..201 {
        match next_msg(&brx) {
            Msg::Key { .. } => key_at = Some(n),
            Msg::FileData { id: 199, .. } => {
                assert!(key_at.is_some(), "last FileData arrived before Key");
            }
            _ => {}
        }
    }
    assert!(key_at.unwrap() < 200);
}

#[test]
fn frame_latest_wins() {
    // Frames flow from the target (responder) to the controller (initiator).
    let ((_a, brx), (a, _arx)) = sessions();
    // The controller drains nothing yet: 64 keys fill its event queue, its reader
    // stops, and the target's writer blocks inside a 4 MB frame once the TCP
    // buffers fill. Frames sent meanwhile must replace the waiting one, whatever
    // the scheduler does.
    let key = Msg::Key {
        hid_usage: 0x04,
        down: true,
    };
    for _ in 0..64 {
        a.send(key.clone()).unwrap();
    }
    for n in 1..=10 {
        a.send(Msg::Frame {
            monitor: n,
            codec: Codec::Jpeg,
            width: 1920,
            height: 1080,
            data: vec![n as u8; 4 * 1024 * 1024],
        })
        .unwrap();
    }

    let mut received = vec![];
    loop {
        // Only a hang guard: a debug build on a busy CPU decodes 4 MB frames slowly.
        match brx.recv_timeout(Duration::from_secs(30)).expect("event") {
            SessionEvent::Msg(Msg::Frame { monitor, .. }) => {
                received.push(monitor);
                if monitor == 10 {
                    break;
                }
            }
            SessionEvent::Msg(Msg::Key { .. }) => {}
            other => panic!("unexpected {other:?}"),
        }
    }
    assert!(received.len() < 10, "received {received:?}");
}

#[test]
fn clipboard_limit() {
    let ((a, _arx), _) = sessions();
    let text = "x".repeat(1024 * 1024 + 1);
    assert_eq!(a.send(Msg::Clipboard { text }), Err(SendError::TooLarge));
    let ok = "x".repeat(1024 * 1024);
    assert_eq!(a.send(Msg::Clipboard { text: ok }), Ok(()));
}

fn expect_closed_once(rx: &Receiver<SessionEvent>, by_peer: bool) {
    loop {
        match rx.recv_timeout(WAIT).expect("Closed event") {
            SessionEvent::Closed { by_peer: got } => {
                assert_eq!(got, by_peer);
                break;
            }
            SessionEvent::Msg(_) => {}
        }
    }
    match rx.recv_timeout(Duration::from_millis(300)) {
        Err(RecvTimeoutError::Disconnected) | Err(RecvTimeoutError::Timeout) => {}
        Ok(e) => panic!("unexpected event after Closed: {e:?}"),
    }
}

#[test]
fn close_semantics() {
    let ((a, arx), (b, brx)) = sessions();
    a.close();
    expect_closed_once(&arx, false);
    expect_closed_once(&brx, true);
    assert_eq!(a.send(Msg::Bye), Err(SendError::Closed));
    assert_eq!(b.send(Msg::Bye), Err(SendError::Closed));
}

#[test]
fn peer_drop_detected() {
    let (a, b) = channels();
    let (_a, arx) = Session::from_channel(a);
    drop(b);
    expect_closed_once(&arx, true);
}

fn raw_vs_session() -> (controlify_net::secure::SecureWriter, Side) {
    let (a, b) = channels();
    let (_reader, writer) = a.into_split();
    // Keep the raw reader alive so the socket stays open.
    std::mem::forget(_reader);
    (writer, Session::from_channel(b))
}

#[test]
fn stream_mismatch_closes_session() {
    use controlify_net::chunk::split;
    use controlify_net::msg::Stream;
    let (mut raw, (_b, brx)) = raw_vs_session();
    let smuggled = Msg::Clipboard {
        text: "x".repeat(2 * 1024 * 1024),
    };
    for chunk in split(Stream::Frame, &smuggled.encode()) {
        raw.send(&chunk).unwrap();
    }
    expect_closed_once(&brx, true);
}

#[test]
fn oversized_clipboard_received_closes() {
    use controlify_net::chunk::split;
    use controlify_net::msg::Stream;
    let (mut raw, (_b, brx)) = raw_vs_session();
    let big = Msg::Clipboard {
        text: "x".repeat(1024 * 1024 + 1),
    };
    for chunk in split(Stream::Clipboard, &big.encode()) {
        raw.send(&chunk).unwrap();
    }
    expect_closed_once(&brx, true);
}

#[test]
fn close_completes_when_peer_stops_reading() {
    use controlify_net::chunk::split;
    use controlify_net::msg::Stream;
    let (a, b) = channels();
    // B never reads: A's writer blocks once the TCP buffers fill.
    let (_b_reader, mut b_writer) = b.into_split();
    // B still pings like a live session; otherwise A's 5 s silent-peer timeout
    // closes the session (by_peer) before close() when the sends below are slow.
    thread::spawn(move || {
        let ping = split(Stream::Control, &Msg::Ping.encode()).remove(0);
        while b_writer.send(&ping).is_ok() {
            thread::sleep(Duration::from_millis(500));
        }
    });
    let (a, arx) = Session::from_channel(a);
    for i in 0..800 {
        a.send(Msg::FileData {
            id: i,
            bytes: vec![0u8; 60 * 1024],
        })
        .unwrap();
    }
    thread::sleep(Duration::from_millis(200));
    a.close();
    expect_closed_once(&arx, false);
}

#[test]
fn wait_queue_below_timeout_reports_backlog() {
    use controlify_net::msg::Stream;
    let ((a, _arx), (_b, _brx)) = sessions();
    assert_eq!(a.wait_queue_below_timeout(Stream::File, 1, WAIT), Ok(true));
    // The peer never drains its events, so TCP backpressure keeps a backlog.
    for i in 0..200 {
        a.send(Msg::FileData {
            id: 1,
            bytes: vec![i as u8; 60 * 1024],
        })
        .unwrap();
    }
    let start = std::time::Instant::now();
    let short = Duration::from_millis(200);
    assert_eq!(
        a.wait_queue_below_timeout(Stream::File, 1, short),
        Ok(false)
    );
    assert!(start.elapsed() >= short);
    // Once the peer's event queue is full its reader stops and the writer
    // blocks mid-chunk, so Bye cannot go out until the CLOSE_GRACE force-close.
    // A 60 KiB chunk takes ~15 ms in debug builds: no change in 300 ms = blocked.
    let mut last = queued(&a);
    loop {
        thread::sleep(Duration::from_millis(300));
        let now = queued(&a);
        if now == last {
            break;
        }
        last = now;
    }
    assert!(
        last > 0,
        "the writer drained the backlog instead of blocking"
    );
    // close() refuses new work at once, though the socket stays open.
    a.close();
    let start = std::time::Instant::now();
    assert_eq!(
        a.wait_queue_below_timeout(Stream::File, 1, short),
        Err(SendError::Closed)
    );
    assert_eq!(a.wait_queue_below(Stream::File, 1), Err(SendError::Closed));
    assert_eq!(a.send(Msg::Ping), Err(SendError::Closed));
    assert!(start.elapsed() < short);
}

/// Messages waiting on the File stream, found without blocking.
fn queued(s: &Session) -> usize {
    use controlify_net::msg::Stream;
    let (mut lo, mut hi) = (0, 1024);
    while lo < hi {
        let mid = (lo + hi) / 2;
        // Ok(true) when fewer than mid + 1 are waiting, i.e. len <= mid.
        if s.wait_queue_below_timeout(Stream::File, mid + 1, Duration::ZERO) == Ok(true) {
            hi = mid;
        } else {
            lo = mid + 1;
        }
    }
    lo
}

fn frame(monitor: u32) -> Msg {
    Msg::Frame {
        monitor,
        codec: Codec::Jpeg,
        width: 1,
        height: 1,
        data: vec![0u8; 16],
    }
}

#[test]
fn responder_rejects_frame() {
    let ((a, _arx), (_b, brx)) = sessions();
    a.send(frame(1)).unwrap();
    match brx.recv_timeout(WAIT).expect("event") {
        SessionEvent::Closed { by_peer } => assert!(by_peer),
        other => panic!("responder got {other:?}"),
    }
}

#[test]
fn initiator_receives_frames() {
    let ((_a, arx), (b, _brx)) = sessions();
    b.send(frame(1)).unwrap();
    assert_eq!(next_msg(&arx), frame(1));
}

#[test]
fn silent_peer_times_out() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let server = thread::spawn(move || {
        let (s, _) = listener.accept().unwrap();
        handshake_responder(s, &Identity::generate()).unwrap()
    });
    let client = handshake_initiator(TcpStream::connect(addr).unwrap(), &Identity::generate());
    // The peer finishes the handshake, then never reads or writes again.
    let _silent: SecureChannel = server.join().unwrap();
    let (_a, arx) = Session::from_channel(client.unwrap());
    match arx.recv_timeout(Duration::from_secs(6)) {
        Ok(SessionEvent::Closed { by_peer }) => assert!(by_peer),
        other => panic!("expected Closed within 6 s, got {other:?}"),
    }
}

#[test]
fn ping_is_not_an_event() {
    let ((a, arx), (b, brx)) = sessions();
    // Longer than the peer timeout: an idle healthy session must stay open.
    let idle = Duration::from_secs(6);
    for rx in [&arx, &brx] {
        if let Ok(e) = rx.recv_timeout(idle / 2) {
            panic!("idle session emitted {e:?}");
        }
    }
    let key = Msg::Key {
        hid_usage: 0x04,
        down: true,
    };
    a.send(key.clone()).unwrap();
    assert_eq!(next_msg(&brx), key);
    b.send(key.clone()).unwrap();
    assert_eq!(next_msg(&arx), key);
}

#[test]
fn reset_before_start_closes_without_panic() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let server = thread::spawn(move || {
        let (s, _) = listener.accept().unwrap();
        let raw = s.try_clone().unwrap();
        let ch = handshake_responder(s, &Identity::generate()).unwrap();
        // Linger 0: closing sends RST instead of FIN.
        socket2::SockRef::from(&raw)
            .set_linger(Some(Duration::ZERO))
            .unwrap();
        drop(ch);
        drop(raw);
    });
    let client = handshake_initiator(TcpStream::connect(addr).unwrap(), &Identity::generate());
    server.join().unwrap();
    thread::sleep(Duration::from_millis(100));
    let (_a, arx) = Session::from_channel(client.unwrap());
    expect_closed_once(&arx, true);
}

#[test]
fn session_peer_addr_is_loopback() {
    let ((a, _arx), (b, _brx)) = sessions();
    for s in [&a, &b] {
        assert!(s.peer_addr().expect("peer addr").ip().is_loopback());
    }
}

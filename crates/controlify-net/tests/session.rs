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
        },
        Msg::Answer {
            accepted: false,
            reason: Some(RejectReason::Declined),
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
    let ((a, _arx), (_b, brx)) = sessions();
    // 4 MB frames keep the writer busy, so frames sent meanwhile replace the
    // waiting one instead of queueing.
    let frames: Vec<Msg> = (1..=10)
        .map(|n| Msg::Frame {
            monitor: n,
            codec: Codec::Jpeg,
            width: 1920,
            height: 1080,
            data: vec![n as u8; 4 * 1024 * 1024],
        })
        .collect();
    for f in frames {
        a.send(f).unwrap();
    }

    let mut received = vec![];
    while let Ok(SessionEvent::Msg(Msg::Frame { monitor, .. })) =
        brx.recv_timeout(Duration::from_millis(1500))
    {
        received.push(monitor);
        if monitor == 10 {
            break;
        }
    }
    assert!(received.len() < 10, "received {received:?}");
    assert_eq!(received.last(), Some(&10));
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

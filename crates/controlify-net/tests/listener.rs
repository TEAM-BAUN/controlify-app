use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::mpsc::Receiver;
use std::thread;
use std::time::Duration;

use controlify_net::identity::Identity;
use controlify_net::listener::{DEFAULT_PORT, Listener};
use controlify_net::msg::{Msg, RejectReason};
use controlify_net::session::{Session, SessionEvent};

const WAIT: Duration = Duration::from_secs(3);

fn addr(l: &Listener) -> SocketAddr {
    SocketAddr::from(([127, 0, 0, 1], l.port()))
}

fn incoming(rx: &Receiver<(Session, Receiver<SessionEvent>)>) -> (Session, Receiver<SessionEvent>) {
    rx.recv_timeout(WAIT).expect("incoming session")
}

#[test]
fn accepts_and_delivers_session() {
    let (l, rx) = Listener::start(Identity::generate()).unwrap();
    let (client, _crx) = Session::connect(addr(&l), &Identity::generate()).unwrap();
    let (server, srx) = incoming(&rx);
    assert_eq!(client.sas(), server.sas());
    client.send(Msg::Bye).ok();
    drop(srx);
}

#[test]
fn busy_reject() {
    let (l, rx) = Listener::start(Identity::generate()).unwrap();
    l.set_busy(true);
    let (_client, crx) = Session::connect(addr(&l), &Identity::generate()).unwrap();
    assert_eq!(
        crx.recv_timeout(WAIT).unwrap(),
        SessionEvent::Msg(Msg::Answer {
            accepted: false,
            reason: Some(RejectReason::Busy),
            os: std::env::consts::OS.into(),
        })
    );
    assert_eq!(
        crx.recv_timeout(WAIT).unwrap(),
        SessionEvent::Closed { by_peer: true }
    );
    assert!(rx.recv_timeout(Duration::from_millis(300)).is_err());
}

#[test]
fn listener_survives_bad_client() {
    let (l, rx) = Listener::start(Identity::generate()).unwrap();
    let mut raw = TcpStream::connect(addr(&l)).unwrap();
    raw.write_all(&[0, 5, 1, 2, 3, 4, 5]).unwrap();
    drop(raw);
    let (client, _crx) = Session::connect(addr(&l), &Identity::generate()).unwrap();
    let (server, _srx) = incoming(&rx);
    assert_eq!(client.sas(), server.sas());
}

#[test]
fn reconnect_after_session() {
    let (l, rx) = Listener::start(Identity::generate()).unwrap();
    for _ in 0..2 {
        let (client, crx) = Session::connect(addr(&l), &Identity::generate()).unwrap();
        let (_server, srx) = incoming(&rx);
        client.close();
        assert_eq!(
            srx.recv_timeout(WAIT).unwrap(),
            SessionEvent::Closed { by_peer: true }
        );
        drop(crx);
    }
}

#[test]
fn falls_back_when_default_port_taken() {
    // Holds 54546 if free; otherwise something else already holds it.
    let _guard = TcpListener::bind(("0.0.0.0", DEFAULT_PORT));
    let (l, _rx) = Listener::start(Identity::generate()).unwrap();
    assert_ne!(l.port(), DEFAULT_PORT);
    assert_ne!(l.port(), 0);
}

#[test]
fn handshake_rate_limited() {
    let (l, _rx) = Listener::start(Identity::generate()).unwrap();
    let mut dropped = 0;
    let conns: Vec<TcpStream> = (0..40)
        .map(|_| TcpStream::connect(addr(&l)).unwrap())
        .collect();
    for mut c in conns {
        c.set_read_timeout(Some(Duration::from_millis(500)))
            .unwrap();
        let mut b = [0u8; 1];
        // A dropped connection reads EOF at once; an accepted one waits for msg 1.
        if matches!(c.read(&mut b), Ok(0)) {
            dropped += 1;
        }
    }
    assert!(
        dropped >= 20,
        "only {dropped} of 40 rapid connections were dropped"
    );
}

#[test]
fn shutdown_stops_accepting() {
    let (l, _rx) = Listener::start(Identity::generate()).unwrap();
    let a = addr(&l);
    l.shutdown();
    thread::sleep(Duration::from_millis(200));
    assert!(Session::connect(a, &Identity::generate()).is_err());
}

#[test]
fn pending_sessions_bounded() {
    use controlify_net::listener::MAX_PENDING;
    // The app never answers: sessions beyond MAX_PENDING are closed at once.
    let (l, _rx) = Listener::start(Identity::generate()).unwrap();
    let clients: Vec<_> = (0..MAX_PENDING + 3)
        .map(|_| Session::connect(addr(&l), &Identity::generate()).unwrap())
        .collect();
    let closed = clients
        .iter()
        .filter(|(_, rx)| {
            matches!(
                rx.recv_timeout(Duration::from_millis(1500)),
                Ok(SessionEvent::Closed { .. })
            )
        })
        .count();
    assert_eq!(closed, 3);
}

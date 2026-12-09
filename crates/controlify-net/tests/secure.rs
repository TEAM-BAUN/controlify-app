use std::io::Write;
use std::net::{TcpListener, TcpStream};
use std::thread;
use std::time::{Duration, Instant};

use controlify_net::identity::{Identity, device_id};
use controlify_net::secure::{SecureChannel, handshake_initiator, handshake_responder};

fn pair() -> (SecureChannel, SecureChannel, Identity, Identity) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let (a, b) = (Identity::generate(), Identity::generate());
    let b2 = Identity::from_private(b.private_bytes());
    let server = thread::spawn(move || {
        let (s, _) = listener.accept().unwrap();
        handshake_responder(s, &b2).unwrap()
    });
    let client = handshake_initiator(TcpStream::connect(addr).unwrap(), &a).unwrap();
    (client, server.join().unwrap(), a, b)
}

#[test]
fn handshake_loopback_sas_matches() {
    let (client, server, a, b) = pair();
    assert_eq!(client.sas(), server.sas());
    assert_eq!(client.sas().len(), 6);
    assert!(client.sas().chars().all(|c| c.is_ascii_digit()));
    assert_eq!(client.remote_public(), b.public());
    assert_eq!(server.remote_public(), a.public());
}

#[test]
fn encrypted_roundtrip() {
    let (client, server, _, _) = pair();
    let (mut cr, mut cw) = client.into_split();
    let (mut sr, mut sw) = server.into_split();
    let msg: Vec<u8> = (0..65_000u32).map(|i| (i % 253) as u8).collect();

    cw.send(&msg).unwrap();
    assert_eq!(sr.recv().unwrap(), msg);
    sw.send(&msg).unwrap();
    assert_eq!(cr.recv().unwrap(), msg);
}

#[test]
fn garbage_handshake_is_rejected() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let mut raw = TcpStream::connect(addr).unwrap();
    let mut garbage = vec![0u8, 50];
    garbage.extend((0..50u8).map(|i| i.wrapping_mul(37)));
    raw.write_all(&garbage).unwrap();

    let (s, _) = listener.accept().unwrap();
    let started = Instant::now();
    assert!(handshake_responder(s, &Identity::generate()).is_err());
    // Noise accepts 50 bytes as message 1 (e + plaintext payload), so the
    // responder then waits for message 3 until the 10 s handshake timeout.
    assert!(started.elapsed() < Duration::from_secs(11));
}

#[test]
fn identity_persists() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("identity.key");
    let first = Identity::load_or_create(&path).unwrap();
    let second = Identity::load_or_create(&path).unwrap();
    assert_eq!(first.public(), second.public());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }
}

#[test]
fn device_id_is_10_hex() {
    let id = device_id(&Identity::generate().public());
    assert_eq!(id.len(), 10);
    assert!(
        id.chars()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
    );
}

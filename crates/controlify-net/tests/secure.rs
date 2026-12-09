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
fn empty_key_file_is_replaced() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("identity.key");
    std::fs::write(&path, b"").unwrap();
    let first = Identity::load_or_create(&path).unwrap();
    assert_eq!(std::fs::read(&path).unwrap().len(), 32);
    let second = Identity::load_or_create(&path).unwrap();
    assert_eq!(first.public(), second.public());
}

#[cfg(unix)]
#[test]
fn key_file_is_0600() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("identity.key");
    // A broken, world-readable key file left behind: the replacement must be private.
    std::fs::write(&path, b"short").unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
    Identity::load_or_create(&path).unwrap();
    let mode = std::fs::metadata(&path).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
}

#[test]
fn device_id_is_8_crockford() {
    let id = device_id(&Identity::generate().public());
    assert_eq!(id.len(), 8);
    assert!(
        id.chars()
            .all(|c| "0123456789ABCDEFGHJKMNPQRSTVWXYZ".contains(c))
    );
    let fixed: [u8; 32] = std::array::from_fn(|i| i as u8);
    assert_eq!(device_id(&fixed), "0P15C1YQ");
}

use blake2::{Blake2s256, Digest};

/// Drives a raw Noise XX initiator so tests can send hostile payloads.
fn raw_initiator(
    addr: std::net::SocketAddr,
    id: &Identity,
    msg1_payload: &[u8],
    msg3_payload: &[u8],
) {
    let mut s = TcpStream::connect(addr).unwrap();
    let key = id.private_bytes();
    let mut hs = snow::Builder::new("Noise_XX_25519_ChaChaPoly_BLAKE2s".parse().unwrap())
        .local_private_key(&key)
        .unwrap()
        .build_initiator()
        .unwrap();
    let mut buf = vec![0u8; 65_535];
    let mut out = vec![0u8; 65_535];
    let send = |s: &mut TcpStream, data: &[u8]| {
        let mut f = (data.len() as u16).to_be_bytes().to_vec();
        f.extend_from_slice(data);
        let _ = s.write_all(&f);
    };
    let n = hs.write_message(msg1_payload, &mut out).unwrap();
    send(&mut s, &out[..n]);
    let mut len = [0u8; 2];
    use std::io::Read;
    if s.read_exact(&mut len).is_err() {
        return;
    }
    let len = u16::from_be_bytes(len) as usize;
    s.read_exact(&mut buf[..len]).unwrap();
    hs.read_message(&buf[..len], &mut out).unwrap();
    let n = hs.write_message(msg3_payload, &mut out).unwrap();
    send(&mut s, &out[..n]);
    thread::sleep(Duration::from_millis(200));
}

fn commitment(nonce: &[u8], static_public: &[u8; 32]) -> Vec<u8> {
    let mut h = Blake2s256::new();
    h.update(nonce);
    h.update(static_public);
    h.finalize().to_vec()
}

fn responder_result(id: Identity, msg1: Vec<u8>, msg3: Vec<u8>) -> std::io::Result<SecureChannel> {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let client = thread::spawn(move || raw_initiator(addr, &id, &msg1, &msg3));
    let (s, _) = listener.accept().unwrap();
    let result = handshake_responder(s, &Identity::generate());
    client.join().unwrap();
    result
}

#[test]
fn tampered_reveal_rejected() {
    let id = Identity::generate();
    let c = commitment(&[1u8; 32], &id.public());
    assert!(responder_result(id, c, vec![2u8; 32]).is_err());
}

#[test]
fn missing_commitment_rejected() {
    assert!(responder_result(Identity::generate(), vec![], vec![]).is_err());
}

#[test]
fn honest_raw_initiator_accepted() {
    let id = Identity::generate();
    let nonce = [9u8; 32];
    let c = commitment(&nonce, &id.public());
    assert!(responder_result(id, c, nonce.to_vec()).is_ok());
}

#[test]
fn initiator_static_must_match_commitment() {
    // The commitment covers the initiator's static key, which is only sent in
    // message 3; otherwise the initiator could grind that key after message 2.
    let nonce = [9u8; 32];
    let c = commitment(&nonce, &Identity::generate().public());
    assert!(responder_result(Identity::generate(), c, nonce.to_vec()).is_err());
}

#[test]
fn slow_trickle_times_out() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    thread::spawn(move || {
        let mut raw = TcpStream::connect(addr).unwrap();
        // Announce a 32-byte message, then dribble one byte per second.
        let _ = raw.write_all(&[0, 32]);
        for _ in 0..30 {
            thread::sleep(Duration::from_secs(1));
            if raw.write_all(&[0]).is_err() {
                break;
            }
        }
    });
    let (s, _) = listener.accept().unwrap();
    let started = Instant::now();
    assert!(handshake_responder(s, &Identity::generate()).is_err());
    assert!(started.elapsed() < Duration::from_millis(10_500));
}

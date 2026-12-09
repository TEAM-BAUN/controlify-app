//! Noise XX handshake over TCP and the resulting encrypted channel.
//!
//! Each Noise message travels with a 2-byte big-endian length prefix.

use std::io::{self, Read, Write};
use std::net::TcpStream;
use std::time::{Duration, Instant};

use blake2::{Blake2s256, Digest};

use snow::{Builder, TransportState};

use crate::identity::Identity;

const NOISE_PARAMS: &str = "Noise_XX_25519_ChaChaPoly_BLAKE2s";
const MAX_NOISE_MSG: usize = 65_535;
const TAG_LEN: usize = 16;
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);
const NONCE_LEN: usize = 32;

pub(crate) fn noise_builder() -> Builder<'static> {
    Builder::new(NOISE_PARAMS.parse().expect("valid Noise pattern"))
}

fn noise_err(e: snow::Error) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, e)
}

fn write_frame(stream: &mut TcpStream, data: &[u8]) -> io::Result<()> {
    let len = u16::try_from(data.len())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "noise message too long"))?;
    let mut buf = Vec::with_capacity(data.len() + 2);
    buf.extend_from_slice(&len.to_be_bytes());
    buf.extend_from_slice(data);
    stream.write_all(&buf)
}

fn read_frame(stream: &mut TcpStream, buf: &mut [u8]) -> io::Result<usize> {
    let mut len = [0u8; 2];
    stream.read_exact(&mut len)?;
    let len = u16::from_be_bytes(len) as usize;
    stream.read_exact(&mut buf[..len])?;
    Ok(len)
}

fn remaining(deadline: Instant) -> io::Result<Duration> {
    let left = deadline.saturating_duration_since(Instant::now());
    if left.is_zero() {
        return Err(io::Error::new(
            io::ErrorKind::TimedOut,
            "handshake timed out",
        ));
    }
    Ok(left)
}

/// `read_exact` bounded by an absolute deadline, so a peer trickling bytes
/// cannot keep the handshake open past `HANDSHAKE_TIMEOUT`.
fn read_exact_until(stream: &mut TcpStream, buf: &mut [u8], deadline: Instant) -> io::Result<()> {
    let mut filled = 0;
    while filled < buf.len() {
        stream.set_read_timeout(Some(remaining(deadline)?))?;
        match stream.read(&mut buf[filled..]) {
            Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
            Ok(n) => filled += n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

fn read_frame_until(
    stream: &mut TcpStream,
    buf: &mut [u8],
    deadline: Instant,
) -> io::Result<usize> {
    let mut len = [0u8; 2];
    read_exact_until(stream, &mut len, deadline)?;
    let len = u16::from_be_bytes(len) as usize;
    read_exact_until(stream, &mut buf[..len], deadline)?;
    Ok(len)
}

pub struct SecureChannel {
    stream: TcpStream,
    transport: TransportState,
    remote_public: [u8; 32],
    sas: String,
    initiator: bool,
}

impl SecureChannel {
    /// True on the side that opened the connection (the controller).
    pub fn is_initiator(&self) -> bool {
        self.initiator
    }

    pub fn remote_public(&self) -> [u8; 32] {
        self.remote_public
    }

    /// 6-digit verification code both sides derive from the handshake hash.
    pub fn sas(&self) -> String {
        self.sas.clone()
    }

    pub fn into_split(self) -> (SecureReader, SecureWriter) {
        // Both halves need the cipher state; TransportState is not splittable,
        // so each half owns a clone of the socket and shares the state.
        let state = std::sync::Arc::new(std::sync::Mutex::new(self.transport));
        let reader = SecureReader {
            stream: self.stream.try_clone().expect("clone TCP stream"),
            state: state.clone(),
            buf: vec![0u8; MAX_NOISE_MSG],
        };
        let writer = SecureWriter {
            stream: self.stream,
            state,
        };
        (reader, writer)
    }
}

type SharedState = std::sync::Arc<std::sync::Mutex<TransportState>>;

pub struct SecureReader {
    stream: TcpStream,
    state: SharedState,
    buf: Vec<u8>,
}

impl SecureReader {
    pub fn recv(&mut self) -> io::Result<Vec<u8>> {
        let len = read_frame(&mut self.stream, &mut self.buf)?;
        let mut out = vec![0u8; len];
        let n = self
            .state
            .lock()
            .expect("transport lock")
            .read_message(&self.buf[..len], &mut out)
            .map_err(noise_err)?;
        out.truncate(n);
        Ok(out)
    }
}

pub struct SecureWriter {
    stream: TcpStream,
    state: SharedState,
}

impl SecureWriter {
    pub fn send(&mut self, plaintext: &[u8]) -> io::Result<()> {
        let mut out = vec![0u8; plaintext.len() + TAG_LEN];
        let n = self
            .state
            .lock()
            .expect("transport lock")
            .write_message(plaintext, &mut out)
            .map_err(noise_err)?;
        write_frame(&mut self.stream, &out[..n])
    }

    pub fn shutdown(&self) {
        let _ = self.stream.shutdown(std::net::Shutdown::Both);
    }
}

pub fn handshake_initiator(stream: TcpStream, id: &Identity) -> io::Result<SecureChannel> {
    handshake(stream, id, true)
}

pub fn handshake_responder(stream: TcpStream, id: &Identity) -> io::Result<SecureChannel> {
    handshake(stream, id, false)
}

fn invalid(msg: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, msg)
}

/// Noise XX plus a commit-reveal by the initiator:
/// msg1 carries BLAKE2s(nonce || initiator static key), msg3 (encrypted)
/// carries the nonce, and the SAS is derived from the handshake hash and the
/// nonce. Each side's contribution is fixed before it sees what it would need
/// to grind against, so neither can search for keys that make the 6-digit code
/// match another session's code.
fn commit(nonce: &[u8], initiator_static: &[u8; 32]) -> Vec<u8> {
    let mut h = Blake2s256::new();
    h.update(nonce);
    h.update(initiator_static);
    h.finalize().to_vec()
}

fn handshake(mut stream: TcpStream, id: &Identity, initiator: bool) -> io::Result<SecureChannel> {
    let deadline = Instant::now() + HANDSHAKE_TIMEOUT;
    stream.set_nodelay(true)?;
    let private = id.private_bytes();
    let builder = noise_builder()
        .local_private_key(&private)
        .map_err(noise_err)?;
    let mut hs = if initiator {
        builder.build_initiator()
    } else {
        builder.build_responder()
    }
    .map_err(noise_err)?;

    let mut buf = vec![0u8; MAX_NOISE_MSG];
    let mut msg = vec![0u8; MAX_NOISE_MSG];
    let mut send = |hs: &mut snow::HandshakeState, payload: &[u8], stream: &mut TcpStream| {
        let n = hs.write_message(payload, &mut msg).map_err(noise_err)?;
        stream.set_write_timeout(Some(remaining(deadline)?))?;
        write_frame(stream, &msg[..n])
    };
    let mut recv = |hs: &mut snow::HandshakeState, stream: &mut TcpStream| -> io::Result<Vec<u8>> {
        let len = read_frame_until(stream, &mut buf, deadline)?;
        let mut payload = vec![0u8; MAX_NOISE_MSG];
        let n = hs
            .read_message(&buf[..len], &mut payload)
            .map_err(noise_err)?;
        payload.truncate(n);
        Ok(payload)
    };

    // XX: -> e ; <- e, ee, s, es ; -> s, se
    let nonce: Vec<u8> = if initiator {
        let nonce = noise_builder()
            .generate_keypair()
            .map_err(noise_err)?
            .private;
        send(&mut hs, &commit(&nonce, &id.public()), &mut stream)?;
        if !recv(&mut hs, &mut stream)?.is_empty() {
            return Err(invalid("unexpected payload in handshake message 2"));
        }
        send(&mut hs, &nonce, &mut stream)?;
        nonce
    } else {
        let commitment = recv(&mut hs, &mut stream)?;
        if commitment.len() != 32 {
            return Err(invalid("missing nonce commitment"));
        }
        send(&mut hs, &[], &mut stream)?;
        let nonce = recv(&mut hs, &mut stream)?;
        let initiator_static: [u8; 32] = hs
            .get_remote_static()
            .and_then(|k| k.try_into().ok())
            .ok_or_else(|| invalid("missing remote static key"))?;
        if nonce.len() != NONCE_LEN || commit(&nonce, &initiator_static) != commitment {
            return Err(invalid("nonce does not match commitment"));
        }
        nonce
    };
    if !hs.is_handshake_finished() {
        return Err(invalid("handshake incomplete"));
    }

    let remote_public: [u8; 32] = hs
        .get_remote_static()
        .and_then(|k| k.try_into().ok())
        .ok_or_else(|| invalid("missing remote static key"))?;
    let mut sas_input = Blake2s256::new();
    sas_input.update(hs.get_handshake_hash());
    sas_input.update(&nonce);
    let digest = sas_input.finalize();
    let code = u32::from_be_bytes([digest[0], digest[1], digest[2], digest[3]]) % 1_000_000;
    let sas = format!("{code:06}");
    let transport = hs.into_transport_mode().map_err(noise_err)?;

    stream.set_read_timeout(None)?;
    stream.set_write_timeout(None)?;
    Ok(SecureChannel {
        stream,
        transport,
        remote_public,
        sas,
        initiator,
    })
}

impl SecureChannel {
    /// Extra handle to the socket, used to shut it down from another thread.
    pub(crate) fn try_clone_stream(&self) -> io::Result<TcpStream> {
        self.stream.try_clone()
    }
}

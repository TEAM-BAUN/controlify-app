//! Noise XX handshake over TCP and the resulting encrypted channel.
//!
//! Each Noise message travels with a 2-byte big-endian length prefix.

use std::io::{self, Read, Write};
use std::net::TcpStream;
use std::time::Duration;

use snow::{Builder, TransportState};

use crate::identity::Identity;

const NOISE_PARAMS: &str = "Noise_XX_25519_ChaChaPoly_BLAKE2s";
const MAX_NOISE_MSG: usize = 65_535;
const TAG_LEN: usize = 16;
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);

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

pub struct SecureChannel {
    stream: TcpStream,
    transport: TransportState,
    remote_public: [u8; 32],
    sas: String,
}

impl SecureChannel {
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

fn handshake(mut stream: TcpStream, id: &Identity, initiator: bool) -> io::Result<SecureChannel> {
    stream.set_read_timeout(Some(HANDSHAKE_TIMEOUT))?;
    stream.set_write_timeout(Some(HANDSHAKE_TIMEOUT))?;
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
    // XX: -> e ; <- e, ee, s, es ; -> s, se
    let mut my_turn = initiator;
    while !hs.is_handshake_finished() {
        if my_turn {
            let n = hs.write_message(&[], &mut msg).map_err(noise_err)?;
            write_frame(&mut stream, &msg[..n])?;
        } else {
            let len = read_frame(&mut stream, &mut buf)?;
            hs.read_message(&buf[..len], &mut msg).map_err(noise_err)?;
        }
        my_turn = !my_turn;
    }

    let remote_public: [u8; 32] = hs
        .get_remote_static()
        .and_then(|k| k.try_into().ok())
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "missing remote static key"))?;
    let hash = hs.get_handshake_hash();
    let code = u32::from_be_bytes([hash[0], hash[1], hash[2], hash[3]]) % 1_000_000;
    let sas = format!("{code:06}");
    let transport = hs.into_transport_mode().map_err(noise_err)?;

    stream.set_read_timeout(None)?;
    stream.set_write_timeout(None)?;
    Ok(SecureChannel {
        stream,
        transport,
        remote_public,
        sas,
    })
}

impl SecureChannel {
    /// Extra handle to the socket, used to shut it down from another thread.
    pub(crate) fn try_clone_stream(&self) -> io::Result<TcpStream> {
        self.stream.try_clone()
    }
}

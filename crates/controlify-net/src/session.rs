//! One encrypted peer session: a prioritized writer thread and a reader thread.
//!
//! Outgoing messages are split into chunks per [`Stream`]. After every chunk
//! the writer returns to the highest-priority stream with data, so input is
//! never stuck behind a large frame or file. The frame stream keeps at most
//! one waiting frame: a newer frame replaces it ("latest frame wins").

use std::collections::VecDeque;
use std::io;
use std::net::{Shutdown, SocketAddr, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use crate::chunk::{Reassembler, split, stream_limit};
use crate::identity::Identity;
use crate::msg::{Msg, Stream};
use crate::secure::{SecureChannel, SecureReader, SecureWriter, handshake_initiator};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(3);
const MAX_CLIPBOARD: usize = 1024 * 1024;
/// Events buffered for the app; a full queue stops the reader, so TCP backpressure
/// reaches the peer instead of memory growing without bound.
const EVENT_QUEUE: usize = 64;
/// How long `close()` waits for `Bye` to go out before closing the socket anyway.
const CLOSE_GRACE: Duration = Duration::from_millis(500);
/// The writer sends `Ping` after this long without sending anything.
const HEARTBEAT: Duration = Duration::from_secs(1);
/// A peer silent for this long (no data, no `Ping`) is treated as gone.
const PEER_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, PartialEq)]
pub enum SessionEvent {
    Msg(Msg),
    Closed { by_peer: bool },
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SendError {
    #[error("session is closed")]
    Closed,
    #[error("message exceeds its size limit")]
    TooLarge,
}

/// A queued message, already split into chunks; `started` once its first chunk is sent.
struct Pending {
    chunks: VecDeque<Vec<u8>>,
    started: bool,
    /// The writer closes the socket right after the last chunk of `Bye`.
    bye: bool,
}

#[derive(Default)]
struct Queues {
    streams: [VecDeque<Pending>; 4],
    /// The socket is shut; the writer stops.
    closed: bool,
    /// `close()` queued `Bye`: anything queued later would never be sent.
    closing: bool,
}

impl Queues {
    fn refuses(&self) -> bool {
        self.closed || self.closing
    }
}

struct Inner {
    queues: Mutex<Queues>,
    wake: Condvar,
    closing_locally: AtomicBool,
    socket: TcpStream,
    sas: String,
    remote_public: [u8; 32],
}

impl Inner {
    fn shut(&self) {
        self.queues.lock().expect("queues lock").closed = true;
        self.wake.notify_all();
        let _ = self.socket.shutdown(Shutdown::Both);
    }
}

#[derive(Clone)]
pub struct Session {
    inner: Arc<Inner>,
}

impl Session {
    pub fn connect(
        addr: SocketAddr,
        id: &Identity,
    ) -> io::Result<(Session, Receiver<SessionEvent>)> {
        let stream = TcpStream::connect_timeout(&addr, CONNECT_TIMEOUT)?;
        Ok(Session::from_channel(handshake_initiator(stream, id)?))
    }

    pub fn from_channel(ch: SecureChannel) -> (Session, Receiver<SessionEvent>) {
        let socket = ch.try_clone_stream().expect("clone TCP stream");
        // Shared by every handle of the socket, so the reader's `recv` fails after a silent peer.
        // macOS rejects it once the peer has reset; the session then just closes.
        if socket.set_read_timeout(Some(PEER_TIMEOUT)).is_err() {
            let _ = socket.shutdown(Shutdown::Both);
        }
        let inner = Arc::new(Inner {
            queues: Mutex::default(),
            wake: Condvar::new(),
            closing_locally: AtomicBool::new(false),
            socket,
            sas: ch.sas(),
            remote_public: ch.remote_public(),
        });
        let initiator = ch.is_initiator();
        let (reader, writer) = ch.into_split();
        let (events, rx) = mpsc::sync_channel(EVENT_QUEUE);
        let w = inner.clone();
        thread::spawn(move || write_loop(&w, writer));
        let r = inner.clone();
        thread::spawn(move || read_loop(&r, reader, events, initiator));
        (Session { inner }, rx)
    }

    pub fn send(&self, msg: Msg) -> Result<(), SendError> {
        if let Msg::Clipboard { text } = &msg
            && text.len() > MAX_CLIPBOARD
        {
            return Err(SendError::TooLarge);
        }
        let stream = msg.stream();
        let encoded = msg.encode();
        if encoded.len() > stream_limit(stream) {
            return Err(SendError::TooLarge);
        }
        let pending = Pending {
            chunks: split(stream, &encoded).into(),
            started: false,
            bye: msg == Msg::Bye,
        };

        let mut q = self.inner.queues.lock().expect("queues lock");
        if q.refuses() {
            return Err(SendError::Closed);
        }
        q.closing = pending.bye;
        let queue = &mut q.streams[stream as usize];
        if stream == Stream::Frame {
            // Keep a frame already on the wire; drop any frame still waiting.
            queue.retain(|p| p.started);
        }
        queue.push_back(pending);
        drop(q);
        self.inner.wake.notify_all();
        Ok(())
    }

    /// Blocks until fewer than `n` messages wait on `stream`, so a sender of
    /// a large file does not buffer the whole file in memory.
    pub fn wait_queue_below(&self, stream: Stream, n: usize) -> Result<(), SendError> {
        let mut q = self.inner.queues.lock().expect("queues lock");
        loop {
            if q.refuses() {
                return Err(SendError::Closed);
            }
            if q.streams[stream as usize].len() < n {
                return Ok(());
            }
            q = self.inner.wake.wait(q).expect("queues lock");
        }
    }

    /// Like [`Session::wait_queue_below`], but gives up after `timeout`.
    /// Returns `Ok(false)` on timeout, so a caller can check for its own stop
    /// request while the peer is slow.
    pub fn wait_queue_below_timeout(
        &self,
        stream: Stream,
        n: usize,
        timeout: Duration,
    ) -> Result<bool, SendError> {
        let deadline = Instant::now() + timeout;
        let mut q = self.inner.queues.lock().expect("queues lock");
        loop {
            if q.refuses() {
                return Err(SendError::Closed);
            }
            if q.streams[stream as usize].len() < n {
                return Ok(true);
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Ok(false);
            }
            q = self
                .inner
                .wake
                .wait_timeout(q, left)
                .expect("queues lock")
                .0;
        }
    }

    pub fn sas(&self) -> String {
        self.inner.sas.clone()
    }

    pub fn remote_public(&self) -> [u8; 32] {
        self.inner.remote_public
    }

    pub fn peer_addr(&self) -> Option<SocketAddr> {
        self.inner.socket.peer_addr().ok()
    }

    /// Sends `Bye`, then closes the socket. Emits `Closed { by_peer: false }` locally.
    /// From this call on, `send` and the queue waits return `Err(Closed)` at once.
    pub fn close(&self) {
        // Set before queueing Bye: the reader may see the socket close as soon as Bye is out.
        self.inner.closing_locally.store(true, Ordering::SeqCst);
        let _ = self.send(Msg::Bye);
        // A peer that stopped reading blocks the writer; close regardless.
        let inner = self.inner.clone();
        thread::spawn(move || {
            thread::sleep(CLOSE_GRACE);
            inner.shut();
        });
    }
}

fn write_loop(inner: &Inner, mut writer: SecureWriter) {
    let ping = split(Stream::Control, &Msg::Ping.encode()).remove(0);
    loop {
        let (chunk, bye_sent) = {
            let mut q = inner.queues.lock().expect("queues lock");
            let idle_since = Instant::now();
            loop {
                if q.closed {
                    return;
                }
                let left = HEARTBEAT.saturating_sub(idle_since.elapsed());
                if left.is_zero() || q.streams.iter().any(|s| !s.is_empty()) {
                    break;
                }
                q = inner.wake.wait_timeout(q, left).expect("queues lock").0;
            }
            // All queues empty, so no message is half sent and a Ping chunk cannot interleave.
            let Some(queue) = q.streams.iter_mut().find(|s| !s.is_empty()) else {
                drop(q);
                if writer.send(&ping).is_err() {
                    inner.shut();
                    return;
                }
                continue;
            };
            let front = queue.front_mut().expect("non-empty queue");
            front.started = true;
            let chunk = front
                .chunks
                .pop_front()
                .expect("pending message has chunks");
            let bye_sent = front.chunks.is_empty() && front.bye;
            if front.chunks.is_empty() {
                queue.pop_front();
                // Wakes senders waiting in `wait_queue_below`.
                inner.wake.notify_all();
            }
            (chunk, bye_sent)
        };
        if writer.send(&chunk).is_err() {
            inner.shut();
            return;
        }
        if bye_sent {
            inner.shut();
            return;
        }
    }
}

fn read_loop(
    inner: &Inner,
    mut reader: SecureReader,
    events: SyncSender<SessionEvent>,
    initiator: bool,
) {
    let mut reassembler = Reassembler::new();
    while let Ok(chunk) = reader.recv() {
        let msg = match reassembler.push(&chunk) {
            Ok(Some((stream, bytes))) => match Msg::decode(&bytes) {
                // A message on a foreign stream would bypass that stream's size limit.
                Ok(msg) if msg.stream() == stream && within_limits(&msg, initiator) => msg,
                _ => break,
            },
            Ok(None) => continue,
            Err(_) => break,
        };
        if msg == Msg::Bye {
            break;
        }
        if msg == Msg::Ping || inner.closing_locally.load(Ordering::SeqCst) {
            continue;
        }
        if events.send(SessionEvent::Msg(msg)).is_err() {
            // Nobody listens any more; keep draining until the socket closes.
            continue;
        }
    }
    inner.shut();
    let by_peer = !inner.closing_locally.load(Ordering::SeqCst);
    let _ = events.send(SessionEvent::Closed { by_peer });
}

fn within_limits(msg: &Msg, initiator: bool) -> bool {
    match msg {
        Msg::Clipboard { text } => text.len() <= MAX_CLIPBOARD,
        // Only the target streams its screen; a frame sent to the target is hostile.
        Msg::Frame { .. } => initiator,
        _ => true,
    }
}

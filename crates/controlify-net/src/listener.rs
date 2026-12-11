//! Accepts incoming sessions on the default port (or a dynamic one).
//!
//! Each handshake runs on its own thread. Handshakes are rate limited so a
//! peer cannot retry handshakes at speed to search for a verification code
//! that matches another session's code.

use std::io;
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use crate::identity::Identity;
use crate::msg::{Msg, RejectReason};
use crate::secure::handshake_responder;
use crate::session::{Session, SessionEvent};

pub const DEFAULT_PORT: u16 = 54546;
/// Handshakes started per one-second window; further connections are dropped.
const HANDSHAKES_PER_SECOND: usize = 10;
/// Handshakes in flight at once (each is bounded by the 10 s handshake deadline).
const MAX_IN_FLIGHT: usize = 16;
/// Sessions handed to the app but not yet taken; extra sessions are closed.
pub const MAX_PENDING: usize = 4;

pub type Incoming = (Session, Receiver<SessionEvent>);

struct Shared {
    id: Identity,
    busy: AtomicBool,
    running: AtomicBool,
    in_flight: AtomicUsize,
    window: Mutex<(Instant, usize)>,
}

impl Shared {
    fn admit(&self) -> bool {
        if self.in_flight.load(Ordering::SeqCst) >= MAX_IN_FLIGHT {
            return false;
        }
        let mut window = self.window.lock().expect("rate window lock");
        if window.0.elapsed() >= Duration::from_secs(1) {
            *window = (Instant::now(), 0);
        }
        if window.1 >= HANDSHAKES_PER_SECOND {
            return false;
        }
        window.1 += 1;
        true
    }
}

pub struct Listener {
    shared: Arc<Shared>,
    port: u16,
}

impl Listener {
    pub fn start(id: Identity) -> io::Result<(Listener, Receiver<Incoming>)> {
        // Any error, not only AddrInUse: Windows reports reserved port ranges as access denied.
        let socket = TcpListener::bind(("0.0.0.0", DEFAULT_PORT))
            .or_else(|_| TcpListener::bind(("0.0.0.0", 0)))?;
        let port = socket.local_addr()?.port();
        let shared = Arc::new(Shared {
            id,
            busy: AtomicBool::new(false),
            running: AtomicBool::new(true),
            in_flight: AtomicUsize::new(0),
            window: Mutex::new((Instant::now(), 0)),
        });
        let (tx, rx) = mpsc::sync_channel(MAX_PENDING);
        let s = shared.clone();
        thread::spawn(move || accept_loop(&s, &socket, &tx));
        Ok((Listener { shared, port }, rx))
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    pub fn set_busy(&self, busy: bool) {
        self.shared.busy.store(busy, Ordering::SeqCst);
    }

    pub fn shutdown(&self) {
        self.shared.running.store(false, Ordering::SeqCst);
        // Wake the blocking accept so the loop sees the flag and drops the socket.
        let _ = TcpStream::connect(SocketAddr::from(([127, 0, 0, 1], self.port)));
    }
}

fn accept_loop(shared: &Arc<Shared>, socket: &TcpListener, tx: &SyncSender<Incoming>) {
    for stream in socket.incoming() {
        if !shared.running.load(Ordering::SeqCst) {
            return;
        }
        let Ok(stream) = stream else { continue };
        if !shared.admit() {
            let _ = stream.shutdown(Shutdown::Both);
            continue;
        }
        shared.in_flight.fetch_add(1, Ordering::SeqCst);
        let (s, tx) = (shared.clone(), tx.clone());
        thread::spawn(move || {
            let result = handshake_responder(stream, &s.id);
            s.in_flight.fetch_sub(1, Ordering::SeqCst);
            let Ok(channel) = result else { return };
            let (session, events) = Session::from_channel(channel);
            if s.busy.load(Ordering::SeqCst) {
                let _ = session.send(Msg::Answer {
                    accepted: false,
                    reason: Some(RejectReason::Busy),
                    os: std::env::consts::OS.into(),
                });
                session.close();
                return;
            }
            if let Err(mpsc::TrySendError::Full((session, _))) = tx.try_send((session, events)) {
                session.close();
            }
        });
    }
}

//! LAN discovery over UDP broadcast.
//!
//! Every instance announces `{proto, id, name, os, port, status}` once a second
//! and lists the instances it hears. The sender's IP comes from the packet's
//! source address. A peer is dropped after 3 s without an announcement.
//! A hidden instance (not announcing) sends nothing but still listens.
//! Announcements are unauthenticated hints; identity is verified in the handshake.

use std::collections::BTreeMap;
use std::io;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender, TrySendError};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use socket2::{Domain, Protocol, Socket, Type};

use crate::msg::PROTO_VERSION;

pub const DISCOVERY_PORT: u16 = 54545;
const ANNOUNCE_INTERVAL: Duration = Duration::from_secs(1);
const PEER_TIMEOUT: Duration = Duration::from_secs(3);
const READ_TICK: Duration = Duration::from_millis(250);
const MAX_PACKET: usize = 4096;
/// Peers tracked at once; announcements from new ids beyond this are ignored.
pub const MAX_PEERS: usize = 64;
/// Ids accepted from one source IP, so one host cannot fill the table.
pub const MAX_PEERS_PER_IP: usize = 4;
/// Longest accepted `id`, `name` or `os`, in bytes.
const MAX_FIELD: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PeerStatus {
    Available,
    Busy,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Announce {
    pub proto: u16,
    pub id: String,
    pub name: String,
    pub os: String,
    pub port: u16,
    pub status: PeerStatus,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PeerInfo {
    pub ip: IpAddr,
    pub port: u16,
    pub name: String,
    pub os: String,
    pub status: PeerStatus,
    pub compatible: bool,
}

struct Shared {
    socket: UdpSocket,
    target: SocketAddr,
    me: Mutex<Announce>,
    running: AtomicBool,
    announcing: AtomicBool,
}

impl Shared {
    /// Sends one announcement, unless stopped or hidden.
    fn announce(&self) {
        if !self.running.load(Ordering::SeqCst) || !self.announcing.load(Ordering::SeqCst) {
            return;
        }
        let payload = serde_json::to_vec(&*self.me.lock().expect("announce lock"))
            .expect("Announce serializes");
        let _ = self.socket.send_to(&payload, self.target);
    }
}

pub struct Discovery {
    shared: Arc<Shared>,
}

impl Discovery {
    /// Broadcasts on the LAN from the standard discovery port.
    /// While `announcing` is false the instance only listens.
    pub fn start(
        me: Announce,
        announcing: bool,
    ) -> io::Result<(Discovery, Receiver<BTreeMap<String, PeerInfo>>)> {
        let target = SocketAddr::from((Ipv4Addr::BROADCAST, DISCOVERY_PORT));
        Discovery::start_on(DISCOVERY_PORT, target, me, announcing)
    }

    /// Listens on `port` and announces to `target`; tests use loopback targets.
    pub fn start_on(
        port: u16,
        target: SocketAddr,
        me: Announce,
        announcing: bool,
    ) -> io::Result<(Discovery, Receiver<BTreeMap<String, PeerInfo>>)> {
        let socket = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
        socket.set_reuse_address(true)?;
        // Lets several instances run on one machine (tests, demos).
        #[cfg(unix)]
        socket.set_reuse_port(true)?;
        socket.set_broadcast(true)?;
        socket.bind(&SocketAddr::from((Ipv4Addr::UNSPECIFIED, port)).into())?;
        let socket: UdpSocket = socket.into();
        socket.set_read_timeout(Some(READ_TICK))?;

        let shared = Arc::new(Shared {
            socket,
            target,
            me: Mutex::new(me),
            running: AtomicBool::new(true),
            announcing: AtomicBool::new(announcing),
        });
        // One slot: a slow app sees the latest list, never a growing backlog.
        let (tx, rx) = mpsc::sync_channel(1);
        let s = shared.clone();
        thread::spawn(move || {
            while s.running.load(Ordering::SeqCst) {
                s.announce();
                thread::sleep(ANNOUNCE_INTERVAL);
            }
        });
        let s = shared.clone();
        thread::spawn(move || listen_loop(&s, &tx));
        Ok((Discovery { shared }, rx))
    }

    pub fn set_status(&self, status: PeerStatus) {
        self.shared.me.lock().expect("announce lock").status = status;
        self.shared.announce();
    }

    /// Shows or hides this device; a hidden device still lists the others.
    pub fn set_announcing(&self, on: bool) {
        self.shared.announcing.store(on, Ordering::SeqCst);
        self.shared.announce();
    }

    pub fn stop(&self) {
        self.shared.running.store(false, Ordering::SeqCst);
    }
}

fn listen_loop(shared: &Shared, tx: &SyncSender<BTreeMap<String, PeerInfo>>) {
    let my_id = shared.me.lock().expect("announce lock").id.clone();
    let mut seen: BTreeMap<String, (PeerInfo, Instant)> = BTreeMap::new();
    let mut last_emitted = BTreeMap::new();
    let mut last_emit = Instant::now() - READ_TICK;
    // One byte more than the limit, so oversized packets are detectable.
    let mut buf = vec![0u8; MAX_PACKET + 1];
    while shared.running.load(Ordering::SeqCst) {
        if let Ok((n, from)) = shared.socket.recv_from(&mut buf)
            && n <= MAX_PACKET
            && let Ok(a) = serde_json::from_slice::<Announce>(&buf[..n])
            && a.id != my_id
            && [&a.id, &a.name, &a.os].iter().all(|f| f.len() <= MAX_FIELD)
            && (seen.contains_key(&a.id)
                || (seen.len() < MAX_PEERS
                    && seen.values().filter(|(p, _)| p.ip == from.ip()).count() < MAX_PEERS_PER_IP))
        {
            let info = PeerInfo {
                ip: from.ip(),
                port: a.port,
                name: a.name,
                os: a.os,
                status: a.status,
                compatible: a.proto == PROTO_VERSION,
            };
            seen.insert(a.id, (info, Instant::now()));
        }
        seen.retain(|_, (_, at)| at.elapsed() < PEER_TIMEOUT);
        // At most one list per tick, however many packets arrive.
        if last_emit.elapsed() < READ_TICK {
            continue;
        }
        let snapshot: BTreeMap<String, PeerInfo> = seen
            .iter()
            .map(|(id, (info, _))| (id.clone(), info.clone()))
            .collect();
        if snapshot != last_emitted {
            match tx.try_send(snapshot.clone()) {
                Ok(()) => {
                    last_emitted = snapshot;
                    last_emit = Instant::now();
                }
                Err(TrySendError::Full(_)) => {} // retried next tick
                Err(TrySendError::Disconnected(_)) => return,
            }
        }
    }
}

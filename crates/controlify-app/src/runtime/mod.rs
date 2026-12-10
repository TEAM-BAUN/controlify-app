//! UI-free runtime: one coordinator thread owns all networking state.
//!
//! The UI sends [`RuntimeCommand`]s and receives [`RuntimeEvent`]s. Forwarder
//! threads feed the coordinator's single input channel from discovery, the
//! listener, connect attempts and each session; session events carry a
//! generation number so events of an ended session are dropped. Deadlines
//! (answer timeout, request wait, receive window) wake the loop through
//! `recv_timeout`.

mod connect;
mod files;
mod remote;

use std::collections::BTreeMap;
use std::io;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use controlify_net::discovery::{Announce, Discovery, PeerInfo, PeerStatus};
use controlify_net::identity::{Identity, device_id};
use controlify_net::listener::{DEFAULT_PORT, Incoming, Listener};
use controlify_net::msg::{Mode, MonitorInfo, Msg, PROTO_VERSION, Quality, Stream, ViewOnlyReason};
use controlify_net::session::{Session, SessionEvent};
use controlify_platform::PlatformError;
use controlify_platform::input::{EnigoBackend, InputBackend};
use controlify_platform::jpeg::Bgra;
use controlify_platform::monitor::{Capture, XcapCapture};
use controlify_platform::permissions::capabilities;
use controlify_platform::streamer::StreamerEvent;

use crate::sanitize::{display_name, os_name};
use crate::visibility::{DECLINE_IGNORE, DeclineList, RECEIVE_WINDOW, Visibility};
use connect::State;
pub use files::FileUpdate;
use files::{FileBacklog, Files};
use remote::{FrameMailbox, FrameSlot, Remote};

/// Every duration the runtime waits for; tests shorten them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Timing {
    /// Requester: how long to wait for the target's answer.
    pub answer_timeout: Duration,
    /// Target: how long a new session may take to send its `Request`.
    pub request_wait: Duration,
    /// How long "Receive requests" stays on.
    pub receive_window: Duration,
    /// How long a declined device id or IP is ignored.
    pub decline_ignore: Duration,
}

impl Default for Timing {
    fn default() -> Self {
        Timing {
            answer_timeout: Duration::from_secs(60),
            request_wait: Duration::from_secs(10),
            receive_window: RECEIVE_WINDOW,
            decline_ignore: DECLINE_IGNORE,
        }
    }
}

/// Factories for the OS handles a remote-control session needs. They run on
/// the thread that uses the handle, because the handles are not `Send`.
#[derive(Clone)]
pub struct PlatformHooks {
    pub capture: Arc<dyn Fn() -> Result<Box<dyn Capture>, PlatformError> + Send + Sync>,
    pub input: Arc<dyn Fn() -> Result<Box<dyn InputBackend>, PlatformError> + Send + Sync>,
    /// `capabilities().input` in production.
    pub can_inject: bool,
    /// Sync the clipboard during remote control; false in tests.
    pub clipboard: bool,
}

impl PlatformHooks {
    /// No capture, no input, no clipboard.
    pub fn disabled() -> PlatformHooks {
        PlatformHooks {
            capture: Arc::new(|| Err(PlatformError::Capture("disabled".into()))),
            input: Arc::new(|| Err(PlatformError::Input("disabled".into()))),
            can_inject: false,
            clipboard: false,
        }
    }

    /// The real screen, input and clipboard of this machine.
    pub fn real() -> PlatformHooks {
        PlatformHooks {
            capture: Arc::new(|| Ok(Box::new(XcapCapture::new()?) as Box<dyn Capture>)),
            input: Arc::new(|| Ok(Box::new(EnigoBackend::new()?) as Box<dyn InputBackend>)),
            can_inject: capabilities().input,
            clipboard: true,
        }
    }
}

pub struct RuntimeOptions {
    pub identity: Identity,
    pub device_name: String,
    pub downloads: PathBuf,
    /// UDP discovery; false in tests.
    pub discovery: bool,
    pub platform: PlatformHooks,
    pub timing: Timing,
    /// Image quality the viewer asks for; `Config::quality` in production.
    pub quality: Quality,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Target {
    /// A device id from the last `Peers` list.
    Peer(String),
    /// User input: `host`, `host:port`, `[v6]:port`.
    Address(String),
}

#[derive(Debug, Clone, PartialEq)]
pub enum RuntimeCommand {
    SetReceiving(bool),
    SetDeviceName(String),
    Connect {
        target: Target,
        mode: Mode,
    },
    CancelOutgoing,
    /// `request` is the id from `RuntimeEvent::Incoming`; a stale one is ignored.
    Answer {
        request: u64,
        accept: bool,
    },
    /// Requester: whether the code the target shows matches. `request` is
    /// the id from `RuntimeEvent::ConfirmCode`; a stale one is ignored.
    ConfirmCode {
        request: u64,
        accept: bool,
    },
    EndSession,
    Input(Msg),
    SetViewOnly(bool),
    /// The running viewer session's quality only (the viewer's own pick).
    SetQuality(Quality),
    /// The start quality of every later viewer session (Settings); also
    /// applies to a running one.
    SetDefaultQuality(Quality),
    SendFiles(Vec<PathBuf>),
    CancelFile(u32),
    Shutdown,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PeerView {
    pub id: String,
    pub name: String,
    pub os: String,
    pub addr: SocketAddr,
    pub busy: bool,
    pub compatible: bool,
}

/// The other side of a request or session. `name` and `os` are sanitized;
/// `id` and `ip` come from the session itself.
#[derive(Debug, Clone, PartialEq)]
pub struct Requester {
    pub id: String,
    pub name: String,
    pub os: String,
    pub ip: Option<IpAddr>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Failure {
    Declined,
    Busy,
    Unreachable { addr: String },
    Incompatible,
    NoAnswer,
    Lost,
}

#[derive(Debug, Clone, PartialEq)]
pub enum RuntimeEvent {
    /// `addr` is this machine's LAN IP and the listener port.
    Receiving {
        on: bool,
        addr: Option<SocketAddr>,
    },
    /// Sorted by name; never contains this device.
    Peers(Vec<PeerView>),
    /// `request` identifies this dialog in `RuntimeCommand::Answer`.
    Incoming {
        request: u64,
        from: Requester,
        mode: Mode,
        sas: String,
    },
    IncomingCancelled,
    Waiting {
        name: String,
        mode: Mode,
        sas: String,
    },
    RequestFailed {
        name: String,
        failure: Failure,
    },
    /// Requester: the target accepted. Nothing starts until the user
    /// confirms the code with `RuntimeCommand::ConfirmCode { request, .. }`.
    ConfirmCode {
        request: u64,
        name: String,
        mode: Mode,
        sas: String,
    },
    /// Requester: the code check ended without a session (rejected or timed
    /// out); the session is closed.
    ConfirmCancelled,
    SessionStarted {
        mode: Mode,
        initiator: bool,
        peer: Requester,
    },
    SessionEnded {
        by_peer: bool,
    },
    /// Viewer: a decoded frame waits in `Runtime::take_frame`. Sent only when
    /// the slot was empty, so frames never pile up as events.
    FrameReady,
    /// Viewer: the target's monitors.
    Monitors(Vec<MonitorInfo>),
    /// Viewer: why the target accepts no input (`None` = it does again).
    ViewOnly(Option<ViewOnlyReason>),
    /// Clipboard sync runs for this session.
    ClipboardActive(bool),
    /// Target: the screen cannot be captured.
    StreamFailed(String),
    /// File transfer: a file was queued, progressed or ended.
    File(FileUpdate),
}

/// Handle to the coordinator thread. Send `Shutdown` to stop it; dropping
/// every handle does not.
#[derive(Clone)]
pub struct Runtime {
    tx: Sender<Input>,
    frame: FrameSlot,
    /// Disconnects when the coordinator thread ends.
    stopped: Arc<Mutex<Receiver<()>>>,
}

impl Runtime {
    pub fn start(
        opts: RuntimeOptions,
        on_event: impl FnMut(RuntimeEvent) + Send + 'static,
    ) -> io::Result<Runtime> {
        let (tx, rx) = mpsc::channel();
        let coordinator = Coordinator::new(opts, Box::new(on_event), tx.clone())?;
        let frame = coordinator.frame_slot.clone();
        let (running, stopped) = mpsc::channel::<()>();
        thread::Builder::new()
            .name("controlify-runtime".into())
            .spawn(move || {
                let _running = running;
                coordinator.run(&rx)
            })?;
        Ok(Runtime {
            tx,
            frame,
            stopped: Arc::new(Mutex::new(stopped)),
        })
    }

    pub fn send(&self, cmd: RuntimeCommand) {
        let _ = self.tx.send(Input::Command(cmd));
    }

    /// Sends `Shutdown` and waits up to `timeout` for the coordinator to
    /// finish (held keys released, `.part` files deleted). True if it did.
    pub fn shutdown(&self, timeout: Duration) -> bool {
        self.send(RuntimeCommand::Shutdown);
        // The coordinator thread holds the sender and drops it on exit.
        matches!(
            self.stopped.lock().unwrap().recv_timeout(timeout),
            Err(RecvTimeoutError::Disconnected)
        )
    }

    /// The newest decoded frame, emptying the slot (the next frame then
    /// gives a new `FrameReady`).
    pub fn take_frame(&self) -> Option<Bgra> {
        self.frame.lock().unwrap().take()
    }
}

/// Everything the coordinator reacts to.
enum Input {
    Command(RuntimeCommand),
    Peers(BTreeMap<String, PeerInfo>),
    Incoming(Incoming),
    Connected {
        generation: u64,
        session: Session,
    },
    ConnectFailed {
        generation: u64,
    },
    Session {
        generation: u64,
        event: SessionEvent,
    },
    Streamer {
        generation: u64,
        event: StreamerEvent,
    },
    FrameReady {
        generation: u64,
    },
    /// From the file sender thread.
    File {
        generation: u64,
        update: FileUpdate,
    },
}

struct Coordinator {
    opts: RuntimeOptions,
    on_event: Box<dyn FnMut(RuntimeEvent) + Send>,
    tx: Sender<Input>,
    my_id: String,
    state: State,
    /// Mirrors "neither idle nor only pending" into the listener and discovery.
    busy: bool,
    /// Generation of the newest session; events of older ones are dropped.
    generation: u64,
    visibility: Visibility,
    declined: DeclineList,
    /// Exists exactly while receiving is on.
    listener: Option<Listener>,
    discovery: Option<Discovery>,
    announced_port: u16,
    peers: BTreeMap<String, PeerInfo>,
    /// Exists while a remote-control session is active.
    remote: Option<Remote>,
    /// Exists while a file-transfer session is active.
    files: Option<Files>,
    file_backlog: Arc<FileBacklog>,
    frames: Arc<FrameMailbox>,
    frame_slot: FrameSlot,
}

impl Coordinator {
    fn new(
        opts: RuntimeOptions,
        on_event: Box<dyn FnMut(RuntimeEvent) + Send>,
        tx: Sender<Input>,
    ) -> io::Result<Coordinator> {
        let mut c = Coordinator {
            my_id: device_id(&opts.identity.public()),
            visibility: Visibility::new(opts.timing.receive_window),
            declined: DeclineList::new(opts.timing.decline_ignore),
            opts,
            on_event,
            tx,
            state: State::Idle,
            busy: false,
            generation: 0,
            listener: None,
            discovery: None,
            announced_port: DEFAULT_PORT,
            peers: BTreeMap::new(),
            remote: None,
            files: None,
            file_backlog: Arc::default(),
            frames: Arc::default(),
            frame_slot: Arc::default(),
        };
        if c.opts.discovery {
            c.discovery = Some(c.start_discovery()?);
        }
        Ok(c)
    }

    fn run(mut self, rx: &Receiver<Input>) {
        self.emit(RuntimeEvent::Receiving {
            on: false,
            addr: None,
        });
        loop {
            let input = match self.next_deadline() {
                Some(at) => match rx.recv_timeout(at.saturating_duration_since(Instant::now())) {
                    Ok(input) => Some(input),
                    Err(RecvTimeoutError::Timeout) => None,
                    Err(RecvTimeoutError::Disconnected) => return,
                },
                None => match rx.recv() {
                    Ok(input) => Some(input),
                    Err(_) => return,
                },
            };
            match input {
                Some(Input::Command(RuntimeCommand::Shutdown)) => return self.shutdown(),
                Some(input) => self.handle(input),
                None => {}
            }
            let now = Instant::now();
            if self.visibility.tick(now) {
                self.stop_receiving(false);
            }
            self.check_state_deadline(now);
        }
    }

    fn next_deadline(&self) -> Option<Instant> {
        match (self.visibility.deadline(), self.state.deadline()) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }
    }

    fn handle(&mut self, input: Input) {
        match input {
            Input::Command(cmd) => self.command(cmd),
            Input::Peers(peers) => {
                self.peers = peers;
                let views = self.peer_views();
                self.emit(RuntimeEvent::Peers(views));
            }
            Input::Incoming(incoming) => self.on_incoming(incoming),
            Input::Connected {
                generation,
                session,
            } => self.on_connected(generation, session),
            Input::ConnectFailed { generation } => self.on_connect_failed(generation),
            Input::Session { generation, event } => {
                let file = matches!(&event, SessionEvent::Msg(m) if m.stream() == Stream::File);
                if self.state.generation() == Some(generation) {
                    self.on_session_event(event);
                }
                if file {
                    self.file_backlog.release(generation);
                }
            }
            Input::Streamer { generation, event } => {
                if self.state.generation() == Some(generation) {
                    self.on_streamer(event);
                }
            }
            Input::FrameReady { generation } => {
                if self.state.generation() == Some(generation) {
                    self.emit(RuntimeEvent::FrameReady);
                }
            }
            Input::File { generation, update } => {
                if self.state.generation() == Some(generation) {
                    self.on_sender_update(update);
                }
            }
        }
    }

    fn command(&mut self, cmd: RuntimeCommand) {
        match cmd {
            RuntimeCommand::SetReceiving(true) => self.start_receiving(),
            RuntimeCommand::SetReceiving(false) => {
                self.visibility.turn_off();
                self.stop_receiving(true);
            }
            RuntimeCommand::SetDeviceName(name) => {
                self.opts.device_name = name;
                self.restart_discovery();
            }
            RuntimeCommand::Connect { target, mode } => self.connect(target, mode),
            RuntimeCommand::CancelOutgoing => self.cancel_outgoing(),
            RuntimeCommand::Answer { request, accept } => self.answer(request, accept),
            RuntimeCommand::ConfirmCode { request, accept } => self.confirm(request, accept),
            RuntimeCommand::EndSession => self.end_session_locally(),
            cmd @ (RuntimeCommand::Input(_)
            | RuntimeCommand::SetViewOnly(_)
            | RuntimeCommand::SetQuality(_)
            | RuntimeCommand::SetDefaultQuality(_)) => self.remote_command(cmd),
            RuntimeCommand::SendFiles(paths) => self.send_files(paths),
            RuntimeCommand::CancelFile(id) => self.cancel_file(id),
            RuntimeCommand::Shutdown => unreachable!("handled by run"),
        }
    }

    fn emit(&mut self, event: RuntimeEvent) {
        (self.on_event)(event);
    }

    /// Starts the listener if needed and (re)starts the receive window.
    fn start_receiving(&mut self) {
        if self.listener.is_none() {
            match Listener::start(self.opts.identity.clone()) {
                Ok((listener, incoming)) => {
                    listener.set_busy(self.busy);
                    forward(&self.tx, incoming, Input::Incoming);
                    let port = listener.port();
                    self.listener = Some(listener);
                    if port != self.announced_port {
                        self.announced_port = port;
                        self.restart_discovery();
                    }
                }
                Err(e) => {
                    log::warn!("listener failed to start: {e}");
                    self.emit(RuntimeEvent::Receiving {
                        on: false,
                        addr: None,
                    });
                    return;
                }
            }
        }
        self.visibility.turn_on(Instant::now());
        if let Some(d) = &self.discovery {
            d.set_announcing(true);
        }
        let addr = SocketAddr::new(lan_ip(), self.announced_port);
        self.emit(RuntimeEvent::Receiving {
            on: true,
            addr: Some(addr),
        });
    }

    /// Stops the listener and announcing; emits only if receiving was on.
    /// A connection still owing its `Request` is dropped. An open dialog is
    /// cancelled only on an explicit turn-off (`cancel_dialog`): when the
    /// window expires the user is still deciding.
    fn stop_receiving(&mut self, cancel_dialog: bool) {
        self.drop_unapproved(cancel_dialog);
        let Some(listener) = self.listener.take() else {
            return;
        };
        listener.shutdown();
        if let Some(d) = &self.discovery {
            d.set_announcing(false);
        }
        self.emit(RuntimeEvent::Receiving {
            on: false,
            addr: None,
        });
    }

    /// A connection that has not sent its `Request` yet does not count as
    /// busy: a newer one replaces it, so a silent connection cannot block
    /// real requests.
    fn set_state(&mut self, state: State) {
        let busy = !matches!(state, State::Idle | State::IncomingPending { .. });
        self.state = state;
        if busy == self.busy {
            return;
        }
        self.busy = busy;
        if let Some(l) = &self.listener {
            l.set_busy(busy);
        }
        if let Some(d) = &self.discovery {
            d.set_status(if busy {
                PeerStatus::Busy
            } else {
                PeerStatus::Available
            });
        }
    }

    fn start_discovery(&self) -> io::Result<Discovery> {
        let me = Announce {
            proto: PROTO_VERSION,
            id: self.my_id.clone(),
            name: self.opts.device_name.clone(),
            os: std::env::consts::OS.into(),
            port: self.announced_port,
            status: if self.busy {
                PeerStatus::Busy
            } else {
                PeerStatus::Available
            },
        };
        let (discovery, lists) = Discovery::start(me, self.listener.is_some())?;
        forward(&self.tx, lists, Input::Peers);
        Ok(discovery)
    }

    /// `Discovery` cannot change its name or port in place, so a new one replaces it.
    fn restart_discovery(&mut self) {
        let Some(old) = self.discovery.take() else {
            return;
        };
        old.stop();
        match self.start_discovery() {
            Ok(d) => self.discovery = Some(d),
            Err(e) => log::warn!("discovery failed to restart: {e}"),
        }
    }

    fn peer_views(&self) -> Vec<PeerView> {
        let mut views: Vec<PeerView> = self
            .peers
            .iter()
            // Ids are unauthenticated hints; keep only well-formed ones.
            .filter(|(id, _)| {
                **id != self.my_id && id.len() == 8 && id.bytes().all(|b| b.is_ascii_alphanumeric())
            })
            .map(|(id, p)| PeerView {
                id: id.clone(),
                name: display_name(&p.name),
                os: os_name(&p.os).into(),
                addr: SocketAddr::new(p.ip, p.port),
                busy: p.status == PeerStatus::Busy,
                compatible: p.compatible,
            })
            .collect();
        // Stable: equal names keep id order.
        views.sort_by(|a, b| a.name.cmp(&b.name));
        views
    }

    fn shutdown(mut self) {
        // Releases keys held by the peer before the app quits.
        self.stop_remote();
        // Deletes `.part` files before the app quits.
        self.stop_files();
        if let Some(session) = self.state.session() {
            session.close();
        }
        self.set_state(State::Idle);
        if let Some(l) = self.listener.take() {
            l.shutdown();
        }
        if let Some(d) = self.discovery.take() {
            d.stop();
        }
    }
}

/// Feeds every item of `rx` into the coordinator until either side is gone.
fn forward<T: Send + 'static>(
    tx: &Sender<Input>,
    rx: Receiver<T>,
    wrap: impl Fn(T) -> Input + Send + 'static,
) {
    let tx = tx.clone();
    thread::spawn(move || {
        for item in rx {
            if tx.send(wrap(item)).is_err() {
                return;
            }
        }
    });
}

/// The IP other devices on the LAN reach this machine at. Connecting a UDP
/// socket only picks a route; no packet is sent.
fn lan_ip() -> IpAddr {
    UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))
        .and_then(|s| {
            s.connect(("192.0.2.1", 9))?;
            s.local_addr()
        })
        .map(|a| a.ip())
        // No route: only loopback can reach this machine.
        .unwrap_or(IpAddr::V4(Ipv4Addr::LOCALHOST))
}

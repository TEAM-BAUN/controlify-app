//! UI state shared by every window. Runtime events come in through
//! [`AppModel::apply`]; user intents go out as `RuntimeCommand`s through a
//! [`RuntimePort`]. Window changes are returned as [`WindowIntent`]s for the
//! `WindowManager`.

use std::collections::VecDeque;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use controlify_net::msg::{Mode, MonitorInfo, Quality, ViewOnlyReason};
use controlify_platform::jpeg::Bgra;
use controlify_platform::permissions::{Capabilities, Pane, capabilities, granted};
use gpui_kit::{App, AppContext as _, Context, Entity, RenderImage};

use crate::address::parse_address;
use crate::config::{Config, clean_device_name, downloads_dir};
use crate::runtime::{
    Failure, FileUpdate, PeerView, Requester, RuntimeCommand, RuntimeEvent, Target,
};
use crate::text::{I18n, Lang};
use crate::update::{self, REPO, due, fetch_latest, newer_than, now_unix};
use crate::visibility::RECEIVE_WINDOW;

/// The runtime as the UI sees it; tests substitute a fake.
pub trait RuntimePort {
    fn send(&self, cmd: RuntimeCommand);
    fn take_frame(&self) -> Option<Bgra>;

    /// True when the runtime did not start and every command is dropped.
    fn is_offline(&self) -> bool {
        false
    }
}

/// The main window's modal state.
#[derive(Debug, Clone, PartialEq)]
pub enum Overlay {
    None,
    /// `request` goes back in `RuntimeCommand::Answer`.
    Incoming {
        request: u64,
        from: Requester,
        mode: Mode,
        sas: String,
    },
    /// Set by `connect` until the runtime reports `Waiting` or a failure
    /// (TCP connect and handshake can take seconds).
    Connecting {
        name: String,
    },
    Waiting {
        name: String,
        mode: Mode,
        sas: String,
    },
    /// The target accepted; the user checks that it shows the same code.
    /// `request` goes back in `RuntimeCommand::ConfirmCode`.
    Confirming {
        request: u64,
        name: String,
        mode: Mode,
        sas: String,
    },
    Result {
        name: String,
        failure: Failure,
    },
}

/// Which session window this side shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionView {
    /// Remote control, the controlling side.
    Viewer,
    /// File transfer, both sides.
    Files,
    /// Remote control, the controlled side (notifier only).
    Controlled,
}

#[derive(Debug, Clone, PartialEq)]
pub enum WindowIntent {
    OpenViewer,
    OpenFiles,
    OpenNotifier(Mode),
    CloseSessionWindows,
    OpenPermissions,
    OpenSettings,
    /// Asks the OS to draw attention to the main window (dock bounce,
    /// taskbar flash, X11 urgency); never takes focus.
    RequestAttention,
}

#[derive(Debug, Clone)]
pub struct ActiveSession {
    mode: Mode,
    initiator: bool,
    peer: Requester,
    view: SessionView,
    started: Instant,
}

impl ActiveSession {
    pub fn mode(&self) -> &Mode {
        &self.mode
    }

    pub fn initiator(&self) -> bool {
        self.initiator
    }

    /// For a typed address, `name` is the address as typed.
    pub fn peer(&self) -> &Requester {
        &self.peer
    }

    pub fn view(&self) -> SessionView {
        self.view
    }

    /// On the executor's clock (`BackgroundExecutor::now`), so tests can
    /// advance it.
    pub fn started(&self) -> Instant {
        self.started
    }
}

/// Shown in the main window after the other side (or the network) ended a
/// session; a session ended here leaves none.
#[derive(Debug, Clone, PartialEq)]
pub struct EndNotice {
    name: String,
    saved: usize,
}

impl EndNotice {
    /// The other side's name.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Files received and saved in that session.
    pub fn saved(&self) -> usize {
        self.saved
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum FileState {
    Active,
    Saved(PathBuf),
    Sent,
    Cancelled,
    Failed(String),
}

/// One file of the current session, in queue order.
#[derive(Debug, Clone)]
pub struct FileRow {
    id: u32,
    name: String,
    size: u64,
    outgoing: bool,
    done: u64,
    state: FileState,
    /// `(when, done)` of the progress updates in the last second, oldest
    /// first, on the executor's clock.
    samples: VecDeque<(Instant, u64)>,
}

impl FileRow {
    pub fn id(&self) -> u32 {
        self.id
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn size(&self) -> u64 {
        self.size
    }

    pub fn outgoing(&self) -> bool {
        self.outgoing
    }

    /// Bytes transferred so far.
    pub fn done(&self) -> u64 {
        self.done
    }

    pub fn state(&self) -> &FileState {
        &self.state
    }

    /// Bytes per second over the progress updates of the second before
    /// `now`; `None` without two of them (a stalled transfer has no rate).
    pub fn rate(&self, now: Instant) -> Option<u64> {
        let mut recent = self
            .samples
            .iter()
            .filter(|(at, _)| now.saturating_duration_since(*at) <= RATE_WINDOW);
        let (first_at, first) = recent.next()?;
        let (last_at, last) = recent.next_back()?;
        let secs = last_at.saturating_duration_since(*first_at).as_secs_f64();
        (secs > 0.).then(|| (last.saturating_sub(*first) as f64 / secs) as u64)
    }
}

/// The window [`FileRow::rate`] averages over.
const RATE_WINDOW: Duration = Duration::from_secs(1);

/// Shows a path in the system file manager.
type RevealPath = Box<dyn Fn(&Path, &mut App)>;

/// Asks for the latest release tag (blocking; runs on the background executor).
type FetchLatest = Arc<dyn Fn() -> Result<String, String> + Send + Sync>;

/// Frees a frame from the sprite atlas.
pub type ImageDrop = Box<dyn Fn(Arc<RenderImage>, &mut App)>;

/// The newest remote frame, in its own entity so a frame (up to 30 a second)
/// redraws only the views that observe this slot, not every model observer.
pub struct FrameSlot {
    frame: Option<Arc<RenderImage>>,
    /// Frees a frame from every window's sprite atlas; tests count calls.
    drop_image: ImageDrop,
}

impl FrameSlot {
    /// The newest frame. The slot frees the one it replaces (and the last
    /// one at session end) from the sprite atlas; views only display it.
    pub fn frame(&self) -> Option<&Arc<RenderImage>> {
        self.frame.as_ref()
    }

    /// Replaces how replaced frames are freed (tests).
    pub fn set_image_drop(&mut self, drop_image: ImageDrop) {
        self.drop_image = drop_image;
    }

    fn set(&mut self, frame: Option<Arc<RenderImage>>, cx: &mut Context<Self>) {
        if let Some(old) = std::mem::replace(&mut self.frame, frame) {
            (self.drop_image)(old, cx);
        }
        cx.notify();
    }
}

pub struct AppModel {
    port: Rc<dyn RuntimePort>,
    config: Config,
    /// Where `config` is saved; `None` (the default, so tests never touch
    /// the real file) keeps changes in memory.
    config_path: Option<PathBuf>,
    /// True when this machine has both permissions remote control needs.
    permissions_granted: fn() -> bool,
    /// One macOS permission; the permissions window polls it.
    pane_granted: fn(Pane) -> bool,
    fetch_latest: FetchLatest,
    update_checking: bool,
    /// The last check failed; cleared by the next one that succeeds.
    update_failed: bool,
    /// What this machine can do as the controlled side.
    capabilities: Capabilities,
    /// 8 Crockford characters (shown as `XXXX-XXXX`); `None` when the
    /// identity could not be loaded.
    device_id: Option<String>,
    receiving: bool,
    /// When receiving last turned on.
    receiving_since: Option<Instant>,
    addr: Option<SocketAddr>,
    peers: Vec<PeerView>,
    selected: Option<String>,
    address_input: String,
    mode: Mode,
    overlay: Overlay,
    session: Option<ActiveSession>,
    monitors: Vec<MonitorInfo>,
    view_only: Option<ViewOnlyReason>,
    clipboard_active: bool,
    stream_failed: Option<String>,
    frame_slot: Entity<FrameSlot>,
    files: Vec<FileRow>,
    /// Waiting for the main window to show it.
    end_notice: Option<EndNotice>,
    /// Where received files are saved (`RuntimeOptions::downloads`).
    downloads: PathBuf,
    /// Closing the main window calls this; tests observe it.
    quit: Box<dyn Fn(&mut App)>,
    /// "Show in folder" calls this; tests observe it.
    reveal: RevealPath,
    /// How long receiving stays on by itself (the countdown's start).
    receive_window: Duration,
}

impl AppModel {
    pub fn new(port: Rc<dyn RuntimePort>, config: Config, cx: &mut App) -> Self {
        AppModel {
            port,
            config,
            config_path: None,
            permissions_granted: remote_permissions_granted,
            pane_granted: granted,
            fetch_latest: Arc::new(|| fetch_latest(REPO)),
            update_checking: false,
            update_failed: false,
            capabilities: capabilities(),
            device_id: None,
            receiving: false,
            receiving_since: None,
            addr: None,
            peers: Vec::new(),
            selected: None,
            address_input: String::new(),
            mode: Mode::RemoteControl,
            overlay: Overlay::None,
            session: None,
            monitors: Vec::new(),
            view_only: None,
            clipboard_active: false,
            stream_failed: None,
            frame_slot: cx.new(|_| FrameSlot {
                frame: None,
                drop_image: Box::new(|image, cx| cx.drop_image(image, None)),
            }),
            files: Vec::new(),
            end_notice: None,
            downloads: downloads_dir(),
            quit: Box::new(|cx| cx.quit()),
            reveal: Box::new(|path, cx| cx.reveal_path(path)),
            receive_window: RECEIVE_WINDOW,
        }
    }

    /// Replaces the macOS permission check (tests).
    pub fn with_permission_check(mut self, granted: fn() -> bool) -> Self {
        self.permissions_granted = granted;
        self
    }

    /// Replaces the per-pane check the permissions window polls (tests,
    /// screenshot states).
    pub fn with_pane_check(mut self, granted: fn(Pane) -> bool) -> Self {
        self.pane_granted = granted;
        self
    }

    /// Saves every config change to `path`.
    pub fn with_config_path(mut self, path: PathBuf) -> Self {
        self.config_path = Some(path);
        self
    }

    /// Replaces the GitHub request (tests: no network).
    pub fn with_update_fetch(
        mut self,
        fetch: impl Fn() -> Result<String, String> + Send + Sync + 'static,
    ) -> Self {
        self.fetch_latest = Arc::new(fetch);
        self
    }

    /// Replaces `permissions::capabilities()` (tests).
    pub fn with_capabilities(mut self, capabilities: Capabilities) -> Self {
        self.capabilities = capabilities;
        self
    }

    /// This machine's device ID, as `controlify_net::identity::device_id` gives it.
    pub fn with_device_id(mut self, id: String) -> Self {
        self.device_id = Some(id);
        self
    }

    /// Replaces `cx.quit()` (tests).
    pub fn with_quit(mut self, quit: impl Fn(&mut App) + 'static) -> Self {
        self.quit = Box::new(quit);
        self
    }

    /// Replaces `cx.reveal_path` (tests).
    pub fn with_reveal(mut self, reveal: impl Fn(&Path, &mut App) + 'static) -> Self {
        self.reveal = Box::new(reveal);
        self
    }

    /// Replaces `RECEIVE_WINDOW` for the countdown (tests).
    pub fn with_receive_window(mut self, window: Duration) -> Self {
        self.receive_window = window;
        self
    }

    pub fn apply(
        &mut self,
        ev: RuntimeEvent,
        window_intents: &mut Vec<WindowIntent>,
        cx: &mut Context<Self>,
    ) {
        if let RuntimeEvent::FrameReady = ev {
            // Only the slot's observers redraw for a frame.
            if let Some(frame) = self.port.take_frame() {
                match render_image(frame) {
                    Some(image) => self
                        .frame_slot
                        .update(cx, |slot, cx| slot.set(Some(Arc::new(image)), cx)),
                    None => log::warn!("frame buffer does not match its size, dropped"),
                }
            }
            return;
        }
        match ev {
            RuntimeEvent::Receiving { on, addr } => {
                if !on {
                    self.receiving_since = None;
                } else if !self.receiving {
                    self.receiving_since = Some(Instant::now());
                }
                self.receiving = on;
                self.addr = addr;
            }
            RuntimeEvent::Peers(peers) => self.peers = peers,
            RuntimeEvent::Incoming {
                request,
                from,
                mode,
                sas,
            } => {
                if cfg!(target_os = "macos")
                    && mode == Mode::RemoteControl
                    && !(self.permissions_granted)()
                {
                    window_intents.push(WindowIntent::OpenPermissions);
                }
                window_intents.push(WindowIntent::RequestAttention);
                self.overlay = Overlay::Incoming {
                    request,
                    from,
                    mode,
                    sas,
                };
            }
            RuntimeEvent::IncomingCancelled => {
                if matches!(self.overlay, Overlay::Incoming { .. }) {
                    self.overlay = Overlay::None;
                }
            }
            RuntimeEvent::Waiting { name, mode, sas } => {
                self.overlay = Overlay::Waiting { name, mode, sas };
            }
            RuntimeEvent::RequestFailed { name, failure } => {
                self.overlay = Overlay::Result { name, failure };
            }
            RuntimeEvent::ConfirmCode {
                request,
                name,
                mode,
                sas,
            } => {
                self.overlay = Overlay::Confirming {
                    request,
                    name,
                    mode,
                    sas,
                };
            }
            RuntimeEvent::ConfirmCancelled => {
                if matches!(self.overlay, Overlay::Confirming { .. }) {
                    self.overlay = Overlay::None;
                }
            }
            RuntimeEvent::SessionStarted {
                mode,
                initiator,
                peer,
            } => {
                let view = match (&mode, initiator) {
                    (Mode::RemoteControl, true) => SessionView::Viewer,
                    (Mode::RemoteControl, false) => SessionView::Controlled,
                    (Mode::FileTransfer, _) => SessionView::Files,
                };
                window_intents.push(match view {
                    SessionView::Viewer => WindowIntent::OpenViewer,
                    SessionView::Controlled => WindowIntent::OpenNotifier(Mode::RemoteControl),
                    SessionView::Files => WindowIntent::OpenFiles,
                });
                if view == SessionView::Files && !initiator {
                    window_intents.push(WindowIntent::OpenNotifier(Mode::FileTransfer));
                }
                self.overlay = Overlay::None;
                self.session = Some(ActiveSession {
                    mode,
                    initiator,
                    peer,
                    view,
                    started: cx.background_executor().now(),
                });
            }
            RuntimeEvent::SessionEnded { by_peer } => {
                window_intents.push(WindowIntent::CloseSessionWindows);
                // The runtime cannot tell a peer's Bye from a lost
                // connection: both are `by_peer`.
                self.end_notice = self
                    .session
                    .as_ref()
                    .filter(|_| by_peer)
                    .map(|s| EndNotice {
                        name: s.peer.name.clone(),
                        saved: self
                            .files
                            .iter()
                            .filter(|f| matches!(f.state, FileState::Saved(_)))
                            .count(),
                    });
                self.session = None;
                self.monitors.clear();
                self.view_only = None;
                // The runtime never sends `ClipboardActive(false)`.
                self.clipboard_active = false;
                self.stream_failed = None;
                self.frame_slot.update(cx, |slot, cx| slot.set(None, cx));
                self.files.clear();
            }
            // Handled above, without notifying model observers.
            RuntimeEvent::FrameReady => {}
            RuntimeEvent::Monitors(monitors) => self.monitors = monitors,
            RuntimeEvent::ViewOnly(reason) => self.view_only = reason,
            RuntimeEvent::ClipboardActive(on) => self.clipboard_active = on,
            RuntimeEvent::StreamFailed(error) => self.stream_failed = Some(error),
            RuntimeEvent::File(update) => {
                let now = cx.background_executor().now();
                self.apply_file(update, now)
            }
        }
        cx.notify();
    }

    fn apply_file(&mut self, update: FileUpdate, now: Instant) {
        if let FileUpdate::Queued {
            id,
            name,
            size,
            outgoing,
        } = update
        {
            self.files.push(FileRow {
                id,
                name,
                size,
                outgoing,
                done: 0,
                state: FileState::Active,
                samples: VecDeque::new(),
            });
            return;
        }
        // A refused offer is `Cancelled` without `Queued`.
        let Some(row) = self.files.iter_mut().find(|f| f.id == update.id()) else {
            return;
        };
        match update {
            FileUpdate::Queued { .. } => {}
            FileUpdate::Progress { done, .. } => {
                row.done = done;
                row.samples
                    .retain(|(at, _)| now.saturating_duration_since(*at) <= RATE_WINDOW);
                row.samples.push_back((now, done));
            }
            FileUpdate::Saved { path, .. } => {
                row.done = row.size;
                row.state = FileState::Saved(path);
            }
            FileUpdate::Sent { .. } => {
                row.done = row.size;
                row.state = FileState::Sent;
            }
            FileUpdate::Cancelled { .. } => row.state = FileState::Cancelled,
            FileUpdate::Failed { error, .. } => row.state = FileState::Failed(error),
        }
        if row.state != FileState::Active {
            row.samples.clear();
        }
    }

    /// Sends the regular files among `paths` (dropped or chosen) and returns
    /// how many were skipped (folders, missing paths).
    pub fn send_paths(&self, paths: &[PathBuf]) -> usize {
        let files: Vec<PathBuf> = paths.iter().filter(|p| p.is_file()).cloned().collect();
        let skipped = paths.len() - files.len();
        if !files.is_empty() {
            self.port.send(RuntimeCommand::SendFiles(files));
        }
        skipped
    }

    /// Shows a received file in the system file manager.
    pub fn reveal(&self, path: &Path, cx: &mut App) {
        (self.reveal)(path, cx);
    }

    /// Where received files are saved.
    pub fn downloads(&self) -> &Path {
        &self.downloads
    }

    pub fn set_receiving(&mut self, on: bool, _cx: &mut Context<Self>) {
        self.port.send(RuntimeCommand::SetReceiving(on));
    }

    /// Clears the typed address.
    pub fn select_peer(&mut self, id: String, cx: &mut Context<Self>) {
        self.selected = Some(id);
        self.address_input.clear();
        cx.notify();
    }

    /// Typing clears the list selection; an emptied input keeps it.
    pub fn set_address(&mut self, text: String, cx: &mut Context<Self>) {
        if !text.is_empty() {
            self.selected = None;
        }
        self.address_input = text;
        cx.notify();
    }

    pub fn set_mode(&mut self, mode: Mode, cx: &mut Context<Self>) {
        self.mode = mode;
        cx.notify();
    }

    /// A selected compatible, non-busy peer or a valid address, with no
    /// request or session in progress.
    pub fn can_connect(&self) -> bool {
        !self.is_offline()
            && self.target().is_some()
            && self.overlay == Overlay::None
            && self.session.is_none()
    }

    fn target(&self) -> Option<Target> {
        match &self.selected {
            Some(id) => self
                .peers
                .iter()
                .any(|p| &p.id == id && p.compatible && !p.busy)
                .then(|| Target::Peer(id.clone())),
            None => parse_address(&self.address_input)
                .is_ok()
                .then(|| Target::Address(self.address_input.clone())),
        }
    }

    /// Sends the request and shows "Connecting" until the runtime answers.
    pub fn connect(&mut self, cx: &mut Context<Self>) {
        if !self.can_connect() {
            return;
        }
        let Some(target) = self.target() else {
            return;
        };
        let name = match &target {
            Target::Peer(id) => self
                .peers
                .iter()
                .find(|p| &p.id == id)
                .map(|p| p.name.clone())
                .unwrap_or_else(|| id.clone()),
            Target::Address(addr) => addr.trim().to_owned(),
        };
        self.port.send(RuntimeCommand::Connect {
            target,
            mode: self.mode.clone(),
        });
        self.overlay = Overlay::Connecting { name };
        cx.notify();
    }

    /// Cancels a request that is connecting or waiting for its answer.
    pub fn cancel_outgoing(&mut self, cx: &mut Context<Self>) {
        if matches!(
            self.overlay,
            Overlay::Connecting { .. } | Overlay::Waiting { .. }
        ) {
            self.port.send(RuntimeCommand::CancelOutgoing);
            self.overlay = Overlay::None;
            cx.notify();
        }
    }

    /// Answers the request on screen; does nothing without one.
    pub fn answer(&mut self, accept: bool, cx: &mut Context<Self>) {
        if let Overlay::Incoming { request, .. } = self.overlay {
            self.port.send(RuntimeCommand::Answer { request, accept });
            self.overlay = Overlay::None;
            cx.notify();
        }
    }

    /// Answers the code check on screen; does nothing without one. The
    /// runtime sends no event for it, so the dialog closes here.
    pub fn confirm_code(&mut self, accept: bool, cx: &mut Context<Self>) {
        if let Overlay::Confirming { request, .. } = self.overlay {
            self.port
                .send(RuntimeCommand::ConfirmCode { request, accept });
            self.overlay = Overlay::None;
            cx.notify();
        }
    }

    pub fn dismiss_result(&mut self, cx: &mut Context<Self>) {
        if matches!(self.overlay, Overlay::Result { .. }) {
            self.overlay = Overlay::None;
            cx.notify();
        }
    }

    /// The windows close when the runtime reports `SessionEnded`.
    pub fn end_session(&mut self, _cx: &mut Context<Self>) {
        if self.session.is_some() {
            self.port.send(RuntimeCommand::EndSession);
        }
    }

    /// Session commands without their own intent (input, view-only,
    /// quality, files).
    pub fn send(&self, cmd: RuntimeCommand) {
        self.port.send(cmd);
    }

    /// What this machine can do as the controlled side.
    pub fn capabilities(&self) -> Capabilities {
        self.capabilities
    }

    /// The running session's length as `HH:MM:SS`.
    pub fn session_clock(&self, cx: &App) -> Option<String> {
        let started = self.session.as_ref()?.started;
        let s = cx
            .background_executor()
            .now()
            .saturating_duration_since(started)
            .as_secs();
        Some(format!("{:02}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60))
    }

    pub fn config(&self) -> &Config {
        &self.config
    }

    fn save_config(&self) {
        if let Some(path) = &self.config_path
            && let Err(err) = self.config.save(path)
        {
            log::warn!("config {} not saved: {err}", path.display());
        }
    }

    /// Cleans, saves and announces a new device name. Returns false for a
    /// name that cleans to nothing; the old name stays.
    pub fn set_device_name(&mut self, text: &str, cx: &mut Context<Self>) -> bool {
        let Some(name) = clean_device_name(text) else {
            return false;
        };
        if name != self.config.device_name {
            self.config.device_name = name.clone();
            self.save_config();
            // The runtime restarts Discovery with the new name.
            self.port.send(RuntimeCommand::SetDeviceName(name));
            cx.notify();
        }
        true
    }

    /// Switches the UI language and redraws every window.
    pub fn set_lang(&mut self, lang: Lang, cx: &mut Context<Self>) {
        if self.config.lang == lang {
            return;
        }
        self.config.lang = lang;
        self.save_config();
        cx.set_global(I18n(lang));
        cx.refresh_windows();
        // Views rebuild strings they keep in state (placeholders, select
        // items) from their model observers.
        cx.notify();
    }

    pub fn set_check_updates(&mut self, on: bool, cx: &mut Context<Self>) {
        self.config.check_updates = on;
        self.save_config();
        cx.notify();
    }

    /// The start quality of new viewer sessions. `SetDefaultQuality` also
    /// changes a running viewer session's stream; a pick in the viewer
    /// (`SetQuality`) changes only its own session.
    pub fn set_default_quality(&mut self, quality: Quality, cx: &mut Context<Self>) {
        if self.config.quality == quality {
            return;
        }
        self.config.quality = quality.clone();
        self.save_config();
        self.port.send(RuntimeCommand::SetDefaultQuality(quality));
        cx.notify();
    }

    /// True if this macOS permission is granted (always true elsewhere).
    pub fn permission_granted(&self, pane: Pane) -> bool {
        (self.pane_granted)(pane)
    }

    /// At startup: the permissions guide, once, on a Mac that misses a
    /// permission. Showing it marks it seen.
    pub fn first_run_intents(&mut self) -> Vec<WindowIntent> {
        if !cfg!(target_os = "macos")
            || self.config.permissions_guide_seen
            || (self.permissions_granted)()
        {
            return Vec::new();
        }
        self.config.permissions_guide_seen = true;
        self.save_config();
        vec![WindowIntent::OpenPermissions]
    }

    /// At startup: checks for an update if enabled and 24 h have passed.
    pub fn startup_update_check(&mut self, cx: &mut Context<Self>) {
        if update::self_updates()
            && self.config.check_updates
            && due(self.config.last_update_check, now_unix())
        {
            self.check_for_updates(cx);
        }
    }

    /// Asks GitHub for the latest release on the background executor. A
    /// failure is logged and shown only in Settings. Does nothing where the
    /// Store updates the app.
    pub fn check_for_updates(&mut self, cx: &mut Context<Self>) {
        if self.update_checking || !update::self_updates() {
            return;
        }
        self.update_checking = true;
        cx.notify();
        let fetch = self.fetch_latest.clone();
        let task = cx.background_spawn(async move { fetch() });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |m, cx| m.finish_update_check(result, cx));
        })
        .detach();
    }

    fn finish_update_check(&mut self, result: Result<String, String>, cx: &mut Context<Self>) {
        self.update_checking = false;
        match result {
            Ok(tag) => {
                self.update_failed = false;
                self.config.latest_version =
                    newer_than(update::CURRENT, &tag).map(|v| v.to_string());
                self.config.last_update_check = Some(now_unix());
                self.save_config();
            }
            Err(err) => {
                log::warn!("update check failed: {err}");
                self.update_failed = true;
            }
        }
        cx.notify();
    }

    pub fn update_checking(&self) -> bool {
        self.update_checking
    }

    pub fn update_failed(&self) -> bool {
        self.update_failed
    }

    /// A newer release's version (`2.1.0`) from the last successful check,
    /// also one saved by an earlier run. A saved version this build is not
    /// older than (the app was updated since) is ignored. Always `None` where
    /// the Store updates the app, so no notice is shown.
    pub fn update_available(&self) -> Option<&str> {
        if !update::self_updates() {
            return None;
        }
        self.config
            .latest_version
            .as_deref()
            .filter(|v| newer_than(update::CURRENT, v).is_some())
    }

    /// The notice for a session the other side ended, once. Does not notify.
    pub fn take_end_notice(&mut self) -> Option<EndNotice> {
        self.end_notice.take()
    }

    /// The available version if its notice was never shown; marks it shown
    /// (saved, so the next launch does not repeat it). Does not notify.
    pub fn take_update_notice(&mut self) -> Option<String> {
        let version = self.update_available()?.to_owned();
        if self.config.notified_version.as_deref() == Some(version.as_str()) {
            return None;
        }
        self.config.notified_version = Some(version.clone());
        self.save_config();
        Some(version)
    }

    pub fn receiving(&self) -> bool {
        self.receiving
    }

    /// Time until receiving turns itself off; `None` while not receiving.
    /// Zero once the window has passed (a session keeps receiving on).
    pub fn receiving_left(&self) -> Option<Duration> {
        self.receiving_since
            .map(|since| self.receive_window.saturating_sub(since.elapsed()))
    }

    /// Quits the app (`cx.quit()` unless replaced by `with_quit`).
    pub fn quit(&mut self, cx: &mut Context<Self>) {
        (self.quit)(cx);
    }

    /// The runtime did not start: nothing can be received or sent.
    pub fn is_offline(&self) -> bool {
        self.port.is_offline()
    }

    pub fn device_id(&self) -> Option<&str> {
        self.device_id.as_deref()
    }

    /// This machine's LAN address while receiving.
    pub fn addr(&self) -> Option<SocketAddr> {
        self.addr
    }

    pub fn peers(&self) -> &[PeerView] {
        &self.peers
    }

    pub fn selected(&self) -> Option<&str> {
        self.selected.as_deref()
    }

    pub fn address_input(&self) -> &str {
        &self.address_input
    }

    pub fn mode(&self) -> &Mode {
        &self.mode
    }

    pub fn overlay(&self) -> &Overlay {
        &self.overlay
    }

    pub fn session(&self) -> Option<&ActiveSession> {
        self.session.as_ref()
    }

    pub fn monitors(&self) -> &[MonitorInfo] {
        &self.monitors
    }

    pub fn view_only(&self) -> Option<&ViewOnlyReason> {
        self.view_only.as_ref()
    }

    pub fn clipboard_active(&self) -> bool {
        self.clipboard_active
    }

    pub fn stream_failed(&self) -> Option<&str> {
        self.stream_failed.as_deref()
    }

    /// Controlled side: this screen cannot be streamed, because capture
    /// failed or (macOS) Screen Recording is not granted.
    pub fn screen_not_shared(&self) -> bool {
        self.stream_failed.is_some()
            || (cfg!(target_os = "macos") && !self.permission_granted(Pane::ScreenRecording))
    }

    /// Observe this, not the model, to redraw on new frames.
    pub fn frame_slot(&self) -> Entity<FrameSlot> {
        self.frame_slot.clone()
    }

    pub fn files(&self) -> &[FileRow] {
        &self.files
    }
}

/// GPUI's image buffer takes BGRA bytes as they are.
fn render_image(frame: Bgra) -> Option<RenderImage> {
    let buffer = image::RgbaImage::from_raw(frame.width, frame.height, frame.pixels)?;
    Some(RenderImage::new([image::Frame::new(buffer)]))
}

fn remote_permissions_granted() -> bool {
    granted(Pane::ScreenRecording) && granted(Pane::Accessibility)
}

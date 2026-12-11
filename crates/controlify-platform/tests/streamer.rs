use std::collections::HashSet;
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use controlify_net::identity::Identity;
use controlify_net::msg::Msg;
use controlify_net::secure::{SecureChannel, handshake_initiator, handshake_responder};
use controlify_net::session::{Session, SessionEvent};
use controlify_platform::PlatformError;
use controlify_platform::frame::Frame;
use controlify_platform::geometry::Rect;
use controlify_platform::jpeg::decode;
use controlify_platform::monitor::{Capture, Monitor};
use controlify_platform::quality::QualitySetting;
use controlify_platform::streamer::{FrameStreamer, RESTART_AFTER, StreamerEvent};

const WAIT: Duration = Duration::from_secs(3);

fn channels() -> (SecureChannel, SecureChannel) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let server = thread::spawn(move || {
        let (s, _) = listener.accept().unwrap();
        handshake_responder(s, &Identity::generate()).unwrap()
    });
    let client = handshake_initiator(TcpStream::connect(addr).unwrap(), &Identity::generate());
    (client.unwrap(), server.join().unwrap())
}

fn monitor(id: u32, primary: bool) -> Monitor {
    Monitor {
        id,
        name: format!("M{id}"),
        input_rect: Rect {
            x: 0,
            y: 0,
            width: 64,
            height: 32,
        },
        pixel_size: (64, 32),
        primary,
    }
}

fn frame_for(id: u32) -> Frame {
    Frame {
        width: 64,
        height: 32,
        rgba: [id as u8 * 40, 0, 0, 255].repeat(64 * 32),
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    /// Frames for every listed monitor.
    Normal,
    /// Never a frame, like an idle or dead recorder.
    Silent,
    /// Every grab fails.
    Failing,
}

/// Monitors 1 (primary) and 2; ids in `gone` are unplugged. Unplugged ids
/// answer `NoMonitor` in Normal mode and nothing in Silent mode (real xcap).
#[derive(Clone)]
struct FakeCapture {
    gone: Arc<Mutex<HashSet<u32>>>,
    mode: Arc<Mutex<Mode>>,
    grabs: Arc<AtomicUsize>,
    resets: Arc<AtomicUsize>,
}

impl FakeCapture {
    fn new() -> Self {
        FakeCapture {
            gone: Arc::default(),
            mode: Arc::new(Mutex::new(Mode::Normal)),
            grabs: Arc::default(),
            resets: Arc::default(),
        }
    }
}

impl Capture for FakeCapture {
    fn monitors(&mut self) -> Result<Vec<Monitor>, PlatformError> {
        let gone = self.gone.lock().unwrap();
        Ok([monitor(1, true), monitor(2, false)]
            .into_iter()
            .filter(|m| !gone.contains(&m.id))
            .collect())
    }

    fn grab(&mut self, id: u32) -> Result<Option<Frame>, PlatformError> {
        self.grabs.fetch_add(1, Ordering::SeqCst);
        let mode = *self.mode.lock().unwrap();
        match mode {
            Mode::Failing => return Err(PlatformError::Capture("broken".into())),
            Mode::Silent => {
                thread::sleep(Duration::from_millis(33));
                return Ok(None);
            }
            Mode::Normal => {}
        }
        if id > 2 || self.gone.lock().unwrap().contains(&id) {
            return Err(PlatformError::NoMonitor(id));
        }
        Ok(Some(frame_for(id)))
    }

    fn reset(&mut self) {
        self.resets.fetch_add(1, Ordering::SeqCst);
    }
}

struct Rig {
    streamer: FrameStreamer,
    peer: Session,
    events: Receiver<SessionEvent>,
    fake: FakeCapture,
    app: Receiver<StreamerEvent>,
}

fn rig_with(fake: FakeCapture) -> Rig {
    let (a, b) = channels();
    // The target (responder) streams frames to the controller (initiator).
    let (local, _local_events) = Session::from_channel(b);
    let (peer, events) = Session::from_channel(a);
    let f = fake.clone();
    let (app_tx, app) = mpsc::channel();
    let streamer = FrameStreamer::start(
        local,
        move || Ok(f),
        None,
        QualitySetting::Auto,
        move |e| {
            let _ = app_tx.send(e);
        },
    );
    Rig {
        streamer,
        peer,
        events,
        fake,
        app,
    }
}

fn rig() -> Rig {
    rig_with(FakeCapture::new())
}

fn next(rx: &Receiver<SessionEvent>) -> Msg {
    match rx.recv_timeout(WAIT).expect("message") {
        SessionEvent::Msg(m) => m,
        other => panic!("unexpected {other:?}"),
    }
}

/// Skips messages until one matches.
fn until(rx: &Receiver<SessionEvent>, want: impl Fn(&Msg) -> bool) -> Msg {
    let deadline = Instant::now() + WAIT;
    while Instant::now() < deadline {
        let m = next(rx);
        if want(&m) {
            return m;
        }
    }
    panic!("no matching message");
}

#[test]
fn sends_monitors_then_frames() {
    let r = rig();
    match next(&r.events) {
        Msg::Monitors(list) => {
            assert_eq!(
                list,
                vec![monitor(1, true).info(), monitor(2, false).info()]
            )
        }
        other => panic!("expected Monitors, got {other:?}"),
    }
    match next(&r.events) {
        Msg::Frame {
            monitor,
            width,
            height,
            data,
            ..
        } => {
            assert_eq!((monitor, width, height), (1, 64, 32));
            let img = decode(&data).unwrap();
            assert_eq!((img.width, img.height), (64, 32));
        }
        other => panic!("expected Frame, got {other:?}"),
    }
    r.streamer.stop();
}

#[test]
fn unchanged_frame_not_resent() {
    let r = rig();
    until(&r.events, |m| matches!(m, Msg::Frame { .. }));
    thread::sleep(Duration::from_millis(500));
    let extra = r
        .events
        .try_iter()
        .filter(|e| matches!(e, SessionEvent::Msg(Msg::Frame { .. })))
        .count();
    assert_eq!(extra, 0);
    r.streamer.stop();
}

/// A viewer that confirms late sends `Quality` first; the frames it dropped
/// before are sent again even if the screen has not changed.
#[test]
fn quality_change_resends_an_unchanged_frame() {
    let r = rig();
    until(&r.events, |m| matches!(m, Msg::Frame { .. }));
    r.streamer.set_quality(QualitySetting::High);
    until(&r.events, |m| matches!(m, Msg::Frame { .. }));
    r.streamer.stop();
}

#[test]
fn select_monitor_switches() {
    let r = rig();
    until(&r.events, |m| matches!(m, Msg::Frame { monitor: 1, .. }));
    r.streamer.select_monitor(2);
    until(&r.events, |m| matches!(m, Msg::Frame { monitor: 2, .. }));
    r.streamer.stop();
}

#[test]
fn unplugged_monitor_falls_back() {
    let r = rig();
    r.streamer.select_monitor(2);
    until(&r.events, |m| matches!(m, Msg::Frame { monitor: 2, .. }));
    r.fake.gone.lock().unwrap().insert(2);
    match until(&r.events, |m| matches!(m, Msg::Monitors(_))) {
        Msg::Monitors(list) => assert_eq!(list, vec![monitor(1, true).info()]),
        _ => unreachable!(),
    }
    until(&r.events, |m| matches!(m, Msg::Frame { monitor: 1, .. }));
    r.streamer.stop();
}

#[test]
fn stops_on_session_close() {
    let r = rig();
    until(&r.events, |m| matches!(m, Msg::Frame { .. }));
    r.peer.close();
    let start = Instant::now();
    r.streamer.stop();
    assert!(start.elapsed() < Duration::from_secs(1));
}

#[test]
fn silent_unplug_falls_back() {
    let r = rig();
    r.streamer.select_monitor(2);
    until(&r.events, |m| matches!(m, Msg::Frame { monitor: 2, .. }));
    *r.fake.mode.lock().unwrap() = Mode::Silent;
    r.fake.gone.lock().unwrap().insert(2);
    match until(&r.events, |m| matches!(m, Msg::Monitors(_))) {
        Msg::Monitors(list) => assert_eq!(list, vec![monitor(1, true).info()]),
        _ => unreachable!(),
    }
    *r.fake.mode.lock().unwrap() = Mode::Normal;
    until(&r.events, |m| matches!(m, Msg::Frame { monitor: 1, .. }));
    r.streamer.stop();
}

#[test]
fn stalled_capture_is_reset() {
    let fake = FakeCapture::new();
    *fake.mode.lock().unwrap() = Mode::Silent;
    let r = rig_with(fake);
    thread::sleep(RESTART_AFTER + Duration::from_millis(700));
    assert!(r.fake.resets.load(Ordering::SeqCst) >= 1);
    r.streamer.stop();
}

#[test]
fn errors_back_off() {
    let fake = FakeCapture::new();
    *fake.mode.lock().unwrap() = Mode::Failing;
    let r = rig_with(fake);
    thread::sleep(Duration::from_millis(1500));
    let grabs = r.fake.grabs.load(Ordering::SeqCst);
    assert!(grabs <= 6, "{grabs} grabs in 1.5 s");
    let start = Instant::now();
    r.streamer.stop();
    assert!(start.elapsed() < Duration::from_millis(500));
}

#[test]
fn app_learns_monitors() {
    let r = rig();
    match r.app.recv_timeout(WAIT).unwrap() {
        StreamerEvent::Monitors(list) => {
            assert_eq!(list, vec![monitor(1, true), monitor(2, false)])
        }
        other => panic!("unexpected {other:?}"),
    }
    r.streamer.select_monitor(2);
    until(&r.events, |m| matches!(m, Msg::Frame { monitor: 2, .. }));
    r.fake.gone.lock().unwrap().insert(2);
    let deadline = Instant::now() + WAIT;
    loop {
        if let StreamerEvent::Monitors(list) = r.app.recv_timeout(WAIT).unwrap()
            && list == vec![monitor(1, true)]
        {
            break;
        }
        assert!(Instant::now() < deadline);
    }
    r.streamer.stop();
}

#[test]
fn capture_failure_reported() {
    let (a, _b) = channels();
    let (local, _events) = Session::from_channel(a);
    let (app_tx, app) = mpsc::channel();
    let streamer = FrameStreamer::start(
        local,
        || Err::<FakeCapture, _>(PlatformError::Capture("denied".into())),
        None,
        QualitySetting::Auto,
        move |e| {
            let _ = app_tx.send(e);
        },
    );
    match app.recv_timeout(WAIT).unwrap() {
        StreamerEvent::Failed(e) => assert_eq!(e, PlatformError::Capture("denied".into())),
        other => panic!("unexpected {other:?}"),
    }
    streamer.stop();
}

/// A capture that keeps failing (macOS without Screen Recording) is
/// reported once; the loop keeps retrying.
#[test]
fn repeated_grab_errors_reported_once() {
    let fake = FakeCapture::new();
    *fake.mode.lock().unwrap() = Mode::Failing;
    let r = rig_with(fake);
    let failed = |e: &StreamerEvent| matches!(e, StreamerEvent::Failed(_));
    let deadline = Instant::now() + WAIT;
    loop {
        let e = r.app.recv_timeout(WAIT).expect("Failed");
        if failed(&e) {
            break;
        }
        assert!(Instant::now() < deadline);
    }
    let grabs = r.fake.grabs.load(Ordering::SeqCst);
    thread::sleep(Duration::from_millis(2500));
    let later: Vec<_> = r.app.try_iter().collect();
    assert!(!later.iter().any(failed), "reported twice");
    assert!(
        r.fake.grabs.load(Ordering::SeqCst) > grabs,
        "stopped retrying"
    );
    r.streamer.stop();
}

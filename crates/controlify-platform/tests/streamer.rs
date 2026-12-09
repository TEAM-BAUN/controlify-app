use std::collections::HashSet;
use std::net::{TcpListener, TcpStream};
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
use controlify_platform::streamer::FrameStreamer;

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

/// Monitors 1 (primary) and 2; ids in `gone` behave as unplugged.
struct FakeCapture {
    gone: Arc<Mutex<HashSet<u32>>>,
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
        if id > 2 || self.gone.lock().unwrap().contains(&id) {
            return Err(PlatformError::NoMonitor(id));
        }
        Ok(Some(frame_for(id)))
    }
}

struct Rig {
    streamer: FrameStreamer,
    peer: Session,
    events: Receiver<SessionEvent>,
    gone: Arc<Mutex<HashSet<u32>>>,
}

fn rig() -> Rig {
    let (a, b) = channels();
    let (local, _local_events) = Session::from_channel(a);
    let (peer, events) = Session::from_channel(b);
    let gone = Arc::new(Mutex::new(HashSet::new()));
    let g = gone.clone();
    let streamer = FrameStreamer::start(
        local,
        move || Ok(FakeCapture { gone: g }),
        None,
        QualitySetting::Auto,
    );
    Rig {
        streamer,
        peer,
        events,
        gone,
    }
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
    r.gone.lock().unwrap().insert(2);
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

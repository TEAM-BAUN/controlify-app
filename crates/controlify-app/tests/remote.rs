mod common;

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use common::{TestPeer, WAIT, start_session};
use controlify_app::runtime::{PlatformHooks, RuntimeCommand, RuntimeEvent};
use controlify_net::msg::{Mode, Msg, Quality, ViewOnlyReason};
use controlify_platform::PlatformError;
use controlify_platform::frame::Frame;
use controlify_platform::geometry::{Rect, denormalize};
use controlify_platform::input::{Button, InputBackend};
use controlify_platform::keymap::os_key;
use controlify_platform::monitor::{Capture, Monitor};

const FRAME_SIZE: (u32, u32) = (64, 48);
const HALF_SIZE: (u32, u32) = (32, 24);
const KEY_A: u16 = 0x04;
const KEY_B: u16 = 0x05;

fn monitors() -> Vec<Monitor> {
    let monitor = |id, x, primary| Monitor {
        id,
        name: format!("M{id}"),
        input_rect: Rect {
            x,
            y: 200,
            width: 801,
            height: 601,
        },
        pixel_size: FRAME_SIZE,
        primary,
    };
    vec![monitor(0, 0, true), monitor(1, 1000, false)]
}

/// Two monitors; every grab changes one pixel so no frame is skipped,
/// unless `still` (a screen that does not change).
struct FakeCapture {
    grabs: Arc<AtomicU32>,
    still: bool,
}

impl Capture for FakeCapture {
    fn monitors(&mut self) -> Result<Vec<Monitor>, PlatformError> {
        Ok(monitors())
    }

    fn grab(&mut self, monitor: u32) -> Result<Option<Frame>, PlatformError> {
        if monitor > 1 {
            return Err(PlatformError::NoMonitor(monitor));
        }
        let n = self.grabs.fetch_add(1, Ordering::SeqCst) * u32::from(!self.still);
        let mut rgba = vec![0u8; (FRAME_SIZE.0 * FRAME_SIZE.1 * 4) as usize];
        rgba[0] = n as u8;
        rgba[1] = (n >> 8) as u8;
        Ok(Some(Frame {
            width: FRAME_SIZE.0,
            height: FRAME_SIZE.1,
            rgba,
        }))
    }
}

#[derive(Debug, Clone, PartialEq)]
enum Call {
    Move(i32, i32),
    Button(Button, bool),
    Scroll(i32, i32),
    Key(u16, bool),
}

#[derive(Clone, Default)]
struct Recorder(Arc<Mutex<Vec<Call>>>);

impl Recorder {
    fn calls(&self) -> Vec<Call> {
        self.0.lock().unwrap().clone()
    }

    /// Waits until `call` was recorded.
    fn wait_for(&self, call: &Call) {
        let deadline = Instant::now() + WAIT;
        while !self.calls().contains(call) {
            assert!(
                Instant::now() < deadline,
                "{call:?} never recorded; seen {:?}",
                self.calls()
            );
            thread::sleep(Duration::from_millis(10));
        }
    }
}

impl InputBackend for Recorder {
    fn move_to(&mut self, x: i32, y: i32) -> Result<(), PlatformError> {
        self.0.lock().unwrap().push(Call::Move(x, y));
        Ok(())
    }
    fn button(&mut self, b: Button, down: bool) -> Result<(), PlatformError> {
        self.0.lock().unwrap().push(Call::Button(b, down));
        Ok(())
    }
    fn scroll(&mut self, dx: i32, dy: i32) -> Result<(), PlatformError> {
        self.0.lock().unwrap().push(Call::Scroll(dx, dy));
        Ok(())
    }
    fn key(&mut self, code: u16, down: bool) -> Result<(), PlatformError> {
        self.0.lock().unwrap().push(Call::Key(code, down));
        Ok(())
    }
}

struct Fakes {
    grabs: Arc<AtomicU32>,
    input: Recorder,
}

fn fake_hooks(can_inject: bool) -> (PlatformHooks, Fakes) {
    fake_hooks_with(can_inject, false)
}

fn fake_hooks_with(can_inject: bool, still: bool) -> (PlatformHooks, Fakes) {
    let fakes = Fakes {
        grabs: Arc::default(),
        input: Recorder::default(),
    };
    let (grabs, input) = (fakes.grabs.clone(), fakes.input.clone());
    let hooks = PlatformHooks {
        capture: Arc::new(move || {
            Ok(Box::new(FakeCapture {
                grabs: grabs.clone(),
                still,
            }) as Box<dyn Capture>)
        }),
        input: Arc::new(move || Ok(Box::new(input.clone()) as Box<dyn InputBackend>)),
        can_inject,
        clipboard: false,
    };
    (hooks, fakes)
}

/// A remote-control session between a viewer and a target with fake hooks.
struct Pair {
    viewer: TestPeer,
    target: TestPeer,
    fakes: Fakes,
}

fn session(can_inject: bool) -> Pair {
    let (hooks, fakes) = fake_hooks(can_inject);
    let mut viewer = TestPeer::start_with(|_| {});
    let mut target = TestPeer::start_with(|o| o.platform = hooks);
    start_session(&mut viewer, &mut target, Mode::RemoteControl);
    Pair {
        viewer,
        target,
        fakes,
    }
}

fn frame_ready(e: &RuntimeEvent) -> bool {
    matches!(e, RuntimeEvent::FrameReady)
}

/// Takes frames until one has `size`; panics after `WAIT`.
fn wait_for_frame_size(viewer: &mut TestPeer, size: (u32, u32)) {
    let deadline = Instant::now() + WAIT;
    loop {
        viewer.wait_for(
            deadline.saturating_duration_since(Instant::now()),
            frame_ready,
        );
        let frame = viewer
            .runtime
            .take_frame()
            .expect("FrameReady without a frame");
        if (frame.width, frame.height) == size {
            return;
        }
    }
}

#[test]
fn viewer_receives_frames_and_monitors() {
    let mut p = session(true);
    let RuntimeEvent::Monitors(list) = p
        .viewer
        .wait_for(WAIT, |e| matches!(e, RuntimeEvent::Monitors(_)))
    else {
        unreachable!()
    };
    assert_eq!(list.len(), 2);
    assert!(list[0].primary);
    p.viewer.wait_for(WAIT, frame_ready);
    let frame = p.viewer.runtime.take_frame().expect("a decoded frame");
    assert_eq!((frame.width, frame.height), FRAME_SIZE);
    assert_eq!(
        frame.pixels.len(),
        (FRAME_SIZE.0 * FRAME_SIZE.1 * 4) as usize
    );
}

#[test]
fn frame_slot_coalesces() {
    let mut p = session(true);
    p.viewer.wait_for(WAIT, frame_ready);
    let start = p.fakes.grabs.load(Ordering::SeqCst);
    let deadline = Instant::now() + WAIT;
    while p.fakes.grabs.load(Ordering::SeqCst) < start + 20 {
        assert!(Instant::now() < deadline, "the fake capture stalled");
        thread::sleep(Duration::from_millis(20));
    }
    // Let the last frames reach the viewer, then count.
    p.viewer.assert_none(Duration::from_millis(300), |_| false);
    let ready = p.viewer.log.iter().filter(|e| frame_ready(e)).count();
    assert!(ready <= 2, "{ready} FrameReady events without take_frame");
    assert!(p.viewer.runtime.take_frame().is_some());
}

#[test]
fn input_reaches_backend_in_monitor_space() {
    let mut p = session(true);
    p.viewer
        .wait_for(WAIT, |e| matches!(e, RuntimeEvent::Monitors(_)));
    p.viewer.send(RuntimeCommand::Input(Msg::MouseMove {
        monitor: 1,
        x: 0.5,
        y: 0.5,
    }));
    let (x, y) = denormalize(&monitors()[1].input_rect, 0.5, 0.5).unwrap();
    assert_eq!((x, y), (1400, 500));
    p.fakes.input.wait_for(&Call::Move(x, y));
}

#[test]
fn view_only_blocks_input_and_notifies_viewer() {
    let mut p = session(true);
    let (a, b) = (os_key(KEY_A).unwrap(), os_key(KEY_B).unwrap());
    p.viewer.send(RuntimeCommand::Input(Msg::Key {
        hid_usage: KEY_A,
        down: true,
    }));
    p.fakes.input.wait_for(&Call::Key(a, true));

    p.target.send(RuntimeCommand::SetViewOnly(true));
    p.viewer.wait_for(WAIT, |e| {
        *e == RuntimeEvent::ViewOnly(Some(ViewOnlyReason::User))
    });
    // Keys held when view-only starts are released.
    p.fakes.input.wait_for(&Call::Key(a, false));

    p.viewer.send(RuntimeCommand::Input(Msg::Key {
        hid_usage: KEY_B,
        down: true,
    }));
    thread::sleep(Duration::from_millis(300));
    assert!(
        !p.fakes.input.calls().contains(&Call::Key(b, true)),
        "input reached the backend while view-only: {:?}",
        p.fakes.input.calls()
    );
}

#[test]
fn unsupported_platform_is_view_only() {
    let mut p = session(false);
    p.viewer.wait_for(WAIT, |e| {
        *e == RuntimeEvent::ViewOnly(Some(ViewOnlyReason::Unsupported))
    });
}

#[test]
fn held_key_released_when_session_ends() {
    let mut p = session(true);
    let a = os_key(KEY_A).unwrap();
    p.viewer.send(RuntimeCommand::Input(Msg::Key {
        hid_usage: KEY_A,
        down: true,
    }));
    p.fakes.input.wait_for(&Call::Key(a, true));
    p.viewer.send(RuntimeCommand::EndSession);
    p.target
        .wait_for(WAIT, |e| matches!(e, RuntimeEvent::SessionEnded { .. }));
    p.fakes.input.wait_for(&Call::Key(a, false));
}

#[test]
fn quality_message_reaches_streamer() {
    let mut p = session(true);
    wait_for_frame_size(&mut p.viewer, FRAME_SIZE);
    p.viewer.send(RuntimeCommand::SetQuality(Quality::Low));
    wait_for_frame_size(&mut p.viewer, (FRAME_SIZE.0 / 2, FRAME_SIZE.1 / 2));
}

/// The target streams from the moment it accepts. What the viewer drops
/// during the code check comes back after it: the monitor list and the
/// view-only reason (sent once) and a frame of a screen that never changes.
#[test]
fn late_confirm_still_gets_monitors_view_only_and_a_frame() {
    let (hooks, fakes) = fake_hooks_with(false, true);
    let mut viewer = TestPeer::start_with(|o| o.timing.answer_timeout = Duration::from_secs(10));
    let mut target = TestPeer::start_with(|o| o.platform = hooks);
    let addr = target.receive();
    viewer.send(RuntimeCommand::Connect {
        target: controlify_app::runtime::Target::Address(addr.to_string()),
        mode: Mode::RemoteControl,
    });
    let RuntimeEvent::Incoming { request, .. } =
        target.wait_for(WAIT, |e| matches!(e, RuntimeEvent::Incoming { .. }))
    else {
        unreachable!()
    };
    target.send(RuntimeCommand::Answer {
        request,
        accept: true,
    });
    let RuntimeEvent::ConfirmCode { request, .. } =
        viewer.wait_for(WAIT, |e| matches!(e, RuntimeEvent::ConfirmCode { .. }))
    else {
        unreachable!()
    };
    // The target has captured (and sent) its still screen by now.
    let deadline = Instant::now() + WAIT;
    while fakes.grabs.load(Ordering::SeqCst) < 3 {
        assert!(Instant::now() < deadline, "the target never captured");
        thread::sleep(Duration::from_millis(20));
    }
    viewer.assert_none(Duration::from_millis(200), |e| {
        frame_ready(e) || matches!(e, RuntimeEvent::Monitors(_) | RuntimeEvent::ViewOnly(_))
    });

    viewer.send(RuntimeCommand::ConfirmCode {
        request,
        accept: true,
    });
    viewer.wait_for(WAIT, |e| matches!(e, RuntimeEvent::SessionStarted { .. }));
    viewer.wait_for(WAIT, frame_ready);
    let log = &viewer.log;
    assert!(
        log.iter()
            .any(|e| matches!(e, RuntimeEvent::Monitors(l) if l.len() == 2))
    );
    assert!(log.contains(&RuntimeEvent::ViewOnly(Some(ViewOnlyReason::Unsupported))));
}

/// Waits for frames to settle and returns the newest frame's size.
fn settled_frame_size(viewer: &mut TestPeer) -> (u32, u32) {
    viewer.wait_for(WAIT, frame_ready);
    // Frames keep coming (every grab differs); let a quality change land.
    thread::sleep(Duration::from_millis(400));
    let _ = viewer.runtime.take_frame();
    viewer.wait_for(WAIT, frame_ready);
    let frame = viewer.runtime.take_frame().expect("a frame");
    (frame.width, frame.height)
}

fn end_and_restart(p: &mut Pair) {
    p.viewer.send(RuntimeCommand::EndSession);
    for peer in [&mut p.viewer, &mut p.target] {
        peer.wait_for(WAIT, |e| matches!(e, RuntimeEvent::SessionEnded { .. }));
    }
    start_session(&mut p.viewer, &mut p.target, Mode::RemoteControl);
}

#[test]
fn viewer_quality_pick_does_not_carry_to_the_next_session() {
    let mut p = session(true);
    p.viewer.send(RuntimeCommand::SetQuality(Quality::Low));
    assert_eq!(settled_frame_size(&mut p.viewer), HALF_SIZE);
    end_and_restart(&mut p);
    assert_eq!(settled_frame_size(&mut p.viewer), FRAME_SIZE);
}

#[test]
fn default_quality_applies_now_and_to_the_next_session() {
    let mut p = session(true);
    p.viewer
        .send(RuntimeCommand::SetDefaultQuality(Quality::Low));
    assert_eq!(settled_frame_size(&mut p.viewer), HALF_SIZE);
    end_and_restart(&mut p);
    assert_eq!(settled_frame_size(&mut p.viewer), HALF_SIZE);
}

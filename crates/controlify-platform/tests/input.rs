use std::sync::{Arc, Mutex};

use controlify_net::msg::{MouseButton, Msg};
use controlify_platform::PlatformError;
use controlify_platform::geometry::Rect;
use controlify_platform::input::{Button, Injector, InputBackend};
use controlify_platform::keymap::os_key;
use controlify_platform::monitor::Monitor;

#[derive(Debug, Clone, PartialEq)]
enum Call {
    Move(i32, i32),
    Button(Button, bool),
    Scroll(i32, i32),
    Key(u16, bool),
}

#[derive(Clone, Default)]
struct Recording(Arc<Mutex<Vec<Call>>>);

impl Recording {
    fn take(&self) -> Vec<Call> {
        std::mem::take(&mut self.0.lock().unwrap())
    }
}

impl InputBackend for Recording {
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
    fn key(&mut self, os_key: u16, down: bool) -> Result<(), PlatformError> {
        self.0.lock().unwrap().push(Call::Key(os_key, down));
        Ok(())
    }
}

fn monitor7() -> Monitor {
    Monitor {
        id: 7,
        name: "M".into(),
        input_rect: Rect {
            x: 100,
            y: 50,
            width: 1001,
            height: 501,
        },
        pixel_size: (1001, 501),
        primary: true,
    }
}

fn injector() -> (Injector<Recording>, Recording) {
    let rec = Recording::default();
    (Injector::new(rec.clone(), vec![monitor7()]), rec)
}

const SHIFT: u16 = 0xE1;
const KEY_A: u16 = 0x04;

#[test]
fn move_maps_into_monitor() {
    let (mut inj, rec) = injector();
    inj.apply(&Msg::MouseMove {
        monitor: 7,
        x: 0.5,
        y: 0.5,
    })
    .unwrap();
    assert_eq!(rec.take(), vec![Call::Move(600, 300)]);
}

#[test]
fn move_ignores_unknown_monitor_and_nan() {
    let (mut inj, rec) = injector();
    inj.apply(&Msg::MouseMove {
        monitor: 9,
        x: 0.5,
        y: 0.5,
    })
    .unwrap();
    inj.apply(&Msg::MouseMove {
        monitor: 7,
        x: f32::NAN,
        y: 0.5,
    })
    .unwrap();
    assert_eq!(rec.take(), vec![]);
}

#[test]
fn scroll_accumulates_fractions() {
    let (mut inj, rec) = injector();
    for _ in 0..3 {
        inj.apply(&Msg::Scroll { dx: 0.0, dy: 0.3 }).unwrap();
    }
    assert_eq!(rec.take(), vec![]);
    inj.apply(&Msg::Scroll { dx: 0.0, dy: 0.3 }).unwrap();
    assert_eq!(rec.take(), vec![Call::Scroll(0, 1)]);
    inj.apply(&Msg::Scroll {
        dx: f32::NAN,
        dy: 0.0,
    })
    .unwrap();
    assert_eq!(rec.take(), vec![]);
}

#[test]
fn huge_scroll_is_clamped() {
    use controlify_platform::input::MAX_SCROLL_LINES;
    let (mut inj, rec) = injector();
    inj.apply(&Msg::Scroll { dx: -1e9, dy: 1e9 }).unwrap();
    assert_eq!(
        rec.take(),
        vec![Call::Scroll(-MAX_SCROLL_LINES, MAX_SCROLL_LINES)]
    );
    // The excess is dropped, not carried into later messages.
    inj.apply(&Msg::Scroll { dx: 0.0, dy: 0.5 }).unwrap();
    assert_eq!(rec.take(), vec![]);
}

#[test]
fn release_all_frees_held_input() {
    let (mut inj, rec) = injector();
    inj.apply(&Msg::Key {
        hid_usage: SHIFT,
        down: true,
    })
    .unwrap();
    inj.apply(&Msg::MouseButton {
        button: MouseButton::Left,
        down: true,
    })
    .unwrap();
    rec.take();
    inj.release_all();
    let shift = os_key(SHIFT).unwrap();
    assert_eq!(
        rec.take(),
        vec![Call::Key(shift, false), Call::Button(Button::Left, false)]
    );
    inj.release_all();
    assert_eq!(rec.take(), vec![]);
}

#[test]
fn up_without_down_is_dropped_and_repeat_passes() {
    let (mut inj, rec) = injector();
    let a = os_key(KEY_A).unwrap();
    inj.apply(&Msg::Key {
        hid_usage: KEY_A,
        down: false,
    })
    .unwrap();
    inj.apply(&Msg::Key {
        hid_usage: KEY_A,
        down: true,
    })
    .unwrap();
    inj.apply(&Msg::Key {
        hid_usage: KEY_A,
        down: true,
    })
    .unwrap();
    inj.apply(&Msg::Key {
        hid_usage: KEY_A,
        down: false,
    })
    .unwrap();
    // macOS and Windows do not auto-repeat injected keys, so the viewer's
    // repeats go through; the X server repeats them itself.
    let expected = if cfg!(target_os = "linux") {
        vec![Call::Key(a, true), Call::Key(a, false)]
    } else {
        vec![Call::Key(a, true), Call::Key(a, true), Call::Key(a, false)]
    };
    assert_eq!(rec.take(), expected);
}

#[test]
fn drop_releases() {
    let (mut inj, rec) = injector();
    inj.apply(&Msg::Key {
        hid_usage: KEY_A,
        down: true,
    })
    .unwrap();
    rec.take();
    drop(inj);
    assert_eq!(rec.take(), vec![Call::Key(os_key(KEY_A).unwrap(), false)]);
}

#[test]
fn unknown_key_ignored() {
    let (mut inj, rec) = injector();
    assert_eq!(
        inj.apply(&Msg::Key {
            hid_usage: 0xFFFF,
            down: true
        }),
        Ok(())
    );
    assert_eq!(rec.take(), vec![]);
}

#[test]
#[ignore = "moves the real cursor; needs Accessibility"]
fn moves_cursor_to_monitor_center() {
    use controlify_platform::input::InputThread;
    use controlify_platform::monitor::list;
    use enigo::Mouse;
    let monitors = list().unwrap();
    let primary = monitors.iter().find(|m| m.primary).unwrap().clone();
    let input = InputThread::start(monitors).unwrap();
    input.send(Msg::MouseMove {
        monitor: primary.id,
        x: 0.5,
        y: 0.5,
    });
    input.stop();
    let (x, y) = enigo::Enigo::new(&enigo::Settings::default())
        .unwrap()
        .location()
        .unwrap();
    let r = primary.input_rect;
    let (cx, cy) = (r.x + r.width as i32 / 2, r.y + r.height as i32 / 2);
    assert!(
        (x - cx).abs() <= 2 && (y - cy).abs() <= 2,
        "({x},{y}) vs ({cx},{cy})"
    );
}

#[test]
#[ignore = "presses Shift on the real keyboard; needs Accessibility"]
fn stop_releases_shift() {
    use controlify_platform::input::InputThread;
    let input = InputThread::start(vec![monitor7()]).unwrap();
    input.send(Msg::Key {
        hid_usage: SHIFT,
        down: true,
    });
    input.stop();
}

#[test]
fn stop_skips_queued_input() {
    use controlify_platform::input::InputThread;
    use std::time::{Duration, Instant};

    #[derive(Clone, Default)]
    struct Slow(Recording);
    impl InputBackend for Slow {
        fn move_to(&mut self, x: i32, y: i32) -> Result<(), PlatformError> {
            self.0.move_to(x, y)
        }
        fn button(&mut self, b: Button, down: bool) -> Result<(), PlatformError> {
            self.0.button(b, down)
        }
        fn scroll(&mut self, dx: i32, dy: i32) -> Result<(), PlatformError> {
            self.0.scroll(dx, dy)
        }
        fn key(&mut self, code: u16, down: bool) -> Result<(), PlatformError> {
            std::thread::sleep(Duration::from_millis(50));
            self.0.key(code, down)
        }
    }

    let slow = Slow::default();
    let rec = slow.0.clone();
    let input = InputThread::start_with(move || Ok(slow), vec![monitor7()]).unwrap();
    for _ in 0..50 {
        input.send(Msg::Key {
            hid_usage: KEY_A,
            down: true,
        });
    }
    std::thread::sleep(Duration::from_millis(20));
    let start = Instant::now();
    input.stop();
    assert!(
        start.elapsed() < Duration::from_millis(300),
        "{:?}",
        start.elapsed()
    );
    let calls = rec.take();
    let a = os_key(KEY_A).unwrap();
    assert!(calls.len() <= 4, "{} calls after stop", calls.len());
    assert_eq!(calls.last(), Some(&Call::Key(a, false)));
}

#[test]
fn release_frees_held_input_and_keeps_running() {
    use controlify_platform::input::InputThread;
    use std::time::{Duration, Instant};

    let rec = Recording::default();
    let backend = rec.clone();
    let input = InputThread::start_with(move || Ok(backend), vec![monitor7()]).unwrap();
    let a_down = Msg::Key {
        hid_usage: KEY_A,
        down: true,
    };
    input.send(a_down.clone());
    input.release();
    input.send(a_down);
    let a = os_key(KEY_A).unwrap();
    let expected = vec![Call::Key(a, true), Call::Key(a, false), Call::Key(a, true)];
    // `stop` drops queued input, so wait until the thread applied it.
    let deadline = Instant::now() + Duration::from_secs(5);
    while rec.0.lock().unwrap().len() < expected.len() {
        assert!(Instant::now() < deadline, "{:?}", rec.0.lock().unwrap());
        std::thread::sleep(Duration::from_millis(5));
    }
    input.stop();
    let mut all = expected;
    all.push(Call::Key(a, false));
    assert_eq!(rec.take(), all);
}

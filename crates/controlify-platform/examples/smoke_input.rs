//! Manual input check on a real machine (plan Task 11).
//!
//! Focus a text editor with a few words in it, then run:
//! `cargo run -p controlify-platform --example smoke_input`
//! Within 3 s, switch back to the editor. Then check:
//! the cursor visits each monitor's corners and center, a double click
//! selects a word, a drag selects text, the view scrolls down and right,
//! "hi" is typed, and Shift is not stuck afterwards.

use std::thread::sleep;
use std::time::Duration;

use controlify_net::msg::{MouseButton, Msg};
use controlify_platform::input::InputThread;
use controlify_platform::monitor::list;
use controlify_platform::permissions::{Pane, capabilities, granted};

const STEP: Duration = Duration::from_millis(300);

fn main() {
    println!("capabilities: {:?}", capabilities());
    println!("screen recording: {}", granted(Pane::ScreenRecording));
    println!("accessibility: {}", granted(Pane::Accessibility));

    let monitors = list().expect("list monitors");
    let input = InputThread::start(monitors.clone()).expect("input (Accessibility granted?)");
    for s in (1..=3).rev() {
        println!("starting in {s}...");
        sleep(Duration::from_secs(1));
    }

    let mv = |monitor: u32, x: f32, y: f32| {
        input.send(Msg::MouseMove { monitor, x, y });
        sleep(STEP);
    };
    let click = |down: bool| {
        input.send(Msg::MouseButton {
            button: MouseButton::Left,
            down,
        })
    };

    for m in &monitors {
        println!("monitor {} {:?}", m.id, m.input_rect);
        for (x, y) in [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0), (0.5, 0.5)] {
            mv(m.id, x, y);
        }
    }

    let primary = monitors.iter().find(|m| m.primary).expect("primary");
    let (id, dx) = (primary.id, 100.0 / primary.input_rect.width as f32);
    println!("double click at center");
    mv(id, 0.5, 0.5);
    for _ in 0..2 {
        click(true);
        click(false);
    }
    sleep(STEP);

    println!("drag 100 px");
    click(true);
    mv(id, 0.5 + dx / 2.0, 0.5);
    mv(id, 0.5 + dx, 0.5);
    click(false);
    sleep(STEP);

    println!("scroll 3 lines down, then right");
    input.send(Msg::Scroll { dx: 0.0, dy: 3.0 });
    sleep(STEP);
    input.send(Msg::Scroll { dx: 3.0, dy: 0.0 });
    sleep(STEP);

    println!("type \"hi\"");
    for hid in [0x0B, 0x0C] {
        input.send(Msg::Key {
            hid_usage: hid,
            down: true,
        });
        input.send(Msg::Key {
            hid_usage: hid,
            down: false,
        });
    }

    println!("hold Shift, then stop (Shift must be released)");
    input.send(Msg::Key {
        hid_usage: 0xE1,
        down: true,
    });
    sleep(STEP);
    input.stop();
    println!("done");
}

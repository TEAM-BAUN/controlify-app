//! Opens the main window with sample data in one of its Figma states, for
//! screenshot QA. No network: commands are logged and dropped.
//!
//! `cargo run -p controlify-app --example main_window_states -- <state>`
//! where `<state>` is `19:653` (not receiving, default), `7:2` (receiving)
//! or `7:163` (receiving, no devices). Add `offline` for the offline alert.
//!
//! Request dialogs over the receiving window: `8:292` (incoming), `12:295`
//! (waiting), `12:317` (declined), `12:333` (busy), `12:352` (unreachable),
//! and the declined layout's other results `no-answer`, `lost`,
//! `incompatible`; `connecting` (before the answer) and `confirm` (the code
//! check after an accept). Add `files` for the file-transfer wording.
//!
//! The viewer over a synthetic 2560×1600 frame: `13:364` (two monitors,
//! clipboard synced), `13:420` (view only, the target cannot inject, a Linux
//! peer) and `19:877` (view only, stopped by the other side); `no-frame`:
//! the viewer before its first frame (the notice follows after 5 s). Add
//! `narrow` to resize the viewer to its 640 px minimum width once it is open.
//!
//! The session notifier on the controlled side: `13:469` (remote control
//! with the Windows note, forced on every OS), `19:876` (remote control with
//! this machine's own capabilities), `13:498` (file transfer) and
//! `screen-failed` (remote control, capture failed).
//!
//! The file transfer window `14:441` with synthetic rows: sending (live
//! progress and rate), queued, sent, cancelled; receiving (live), received
//! twice (Show in folder), failed.
//!
//! `14:621`: the permissions guide (macOS only), Screen Recording granted
//! and Accessibility missing. `14:693`: the settings window, last checked
//! today. `update`: the main window with the update notice for 99.0.0.
//! Add `tr` to any state for Turkish.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use controlify_app::config::Config;
use controlify_app::runtime::{
    Failure, FileUpdate, PeerView, Requester, RuntimeCommand, RuntimeEvent,
};
use controlify_app::text::{I18n, Lang};
use controlify_app::ui::WindowManager;
use controlify_app::ui::assets::{AppAssets, load_fonts};
use controlify_app::ui::bridge::Offline;
use controlify_app::ui::main_window::MainWindow;
use controlify_app::ui::model::{AppModel, RuntimePort, WindowIntent};
use controlify_app::ui::theme;
use controlify_net::msg::{Mode, MonitorInfo, ViewOnlyReason};
use controlify_platform::jpeg::Bgra;
use controlify_platform::permissions::{Capabilities, Limitation, Pane};
use gpui_kit::component::TitleBar;
use gpui_kit::prelude::*;
use gpui_kit::{App, Bounds, WindowBounds, WindowOptions, px, size};

/// Logs commands; hands out one synthetic frame for the viewer states.
struct Demo(RefCell<Option<Bgra>>);

impl RuntimePort for Demo {
    fn send(&self, cmd: RuntimeCommand) {
        println!("command: {cmd:?}");
    }

    fn take_frame(&self) -> Option<Bgra> {
        self.0.borrow_mut().take()
    }
}

/// A dark diagonal gradient, so the letterbox edges are visible.
fn synthetic_frame(width: u32, height: u32) -> Bgra {
    let mut pixels = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height {
        for x in 0..width {
            let v = (40 + (x + y) * 60 / (width + height)) as u8;
            pixels.extend_from_slice(&[v + 10, v, v, 255]);
        }
    }
    Bgra {
        width,
        height,
        pixels,
    }
}

fn monitor(id: u32, width: u32, height: u32, primary: bool) -> MonitorInfo {
    MonitorInfo {
        id,
        name: format!("Display {id}"),
        width,
        height,
        primary,
    }
}

/// Opens the viewer through the real `WindowManager` path.
fn open_viewer(model: &gpui_kit::Entity<AppModel>, state: &str, narrow: bool, cx: &mut App) {
    let linux = state == "13:420";
    let mut intents = Vec::new();
    model.update(cx, |m, cx| {
        m.apply(
            RuntimeEvent::SessionStarted {
                mode: Mode::RemoteControl,
                initiator: true,
                peer: Requester {
                    id: "K7F29QX4".into(),
                    name: "Mac Studio".into(),
                    os: if linux { "linux" } else { "macos" }.into(),
                    ip: "192.168.1.30".parse().ok(),
                },
            },
            &mut intents,
            cx,
        );
        let monitors = if state == "13:364" {
            vec![monitor(1, 2560, 1600, true), monitor(2, 1920, 1080, false)]
        } else {
            vec![monitor(1, 2560, 1600, true)]
        };
        m.apply(RuntimeEvent::Monitors(monitors), &mut intents, cx);
        m.apply(RuntimeEvent::ClipboardActive(true), &mut intents, cx);
        let reason = match state {
            "13:420" => Some(ViewOnlyReason::Unsupported),
            "19:877" => Some(ViewOnlyReason::User),
            _ => None,
        };
        m.apply(RuntimeEvent::ViewOnly(reason), &mut intents, cx);
        if state != "no-frame" {
            m.apply(RuntimeEvent::FrameReady, &mut intents, cx);
        }
    });
    WindowManager::execute(intents, model, cx);
    if narrow {
        // Windows open asynchronously; resize once the viewer exists.
        cx.spawn(async move |cx| {
            cx.background_executor()
                .timer(Duration::from_millis(500))
                .await;
            cx.update(|cx| {
                for handle in cx.windows() {
                    let _ = handle.update(cx, |_, window, _| {
                        window.resize(size(px(640.), px(800.)));
                    });
                }
            });
        })
        .detach();
    }
}

/// Opens only the notifier for a session where this side is the target.
fn open_notifier(model: &gpui_kit::Entity<AppModel>, state: &str, cx: &mut App) {
    let mut intents = Vec::new();
    model.update(cx, |m, cx| {
        m.apply(
            RuntimeEvent::SessionStarted {
                mode: if state == "13:498" {
                    Mode::FileTransfer
                } else {
                    Mode::RemoteControl
                },
                initiator: false,
                peer: Requester {
                    id: "R3MZ8KPT".into(),
                    name: "Ahmet's MacBook Air".into(),
                    os: "macos".into(),
                    ip: "192.168.1.14".parse().ok(),
                },
            },
            &mut intents,
            cx,
        );
        if state == "screen-failed" {
            m.apply(
                RuntimeEvent::StreamFailed("no permission".into()),
                &mut intents,
                cx,
            );
        }
    });
    intents.retain(|i| matches!(i, WindowIntent::OpenNotifier(_)));
    WindowManager::execute(intents, model, cx);
}

/// Opens the file window for a session this side started, with sample rows;
/// the two active rows advance every 100 ms so their rates show.
fn open_files(model: &gpui_kit::Entity<AppModel>, cx: &mut App) {
    let mut intents = Vec::new();
    model.update(cx, |m, cx| {
        m.apply(
            RuntimeEvent::SessionStarted {
                mode: Mode::FileTransfer,
                initiator: true,
                peer: Requester {
                    id: "K7F29QX4".into(),
                    name: "Mac Studio".into(),
                    os: "macos".into(),
                    ip: "192.168.1.30".parse().ok(),
                },
            },
            &mut intents,
            cx,
        );
        let rows: [(u32, &str, u64, bool); 8] = [
            (1, "Project-backup.zip", 3_400_000_000, true),
            (3, "photos-2026.tar", 820_000_000, true),
            (5, "design-system.fig", 96_000_000, true),
            (7, "screen-recording.mov", 410_000_000, true),
            (2, "Lecture-07.mp4", 1_800_000_000, false),
            (4, "Invoice-0412.pdf", 214_000, false),
            (6, "screenshots.zip", 38_000_000, false),
            (8, "notes.txt", 2_000, false),
        ];
        for (id, name, size, outgoing) in rows {
            let update = FileUpdate::Queued {
                id,
                name: name.into(),
                size,
                outgoing,
            };
            m.apply(RuntimeEvent::File(update), &mut intents, cx);
        }
        let downloads = m.downloads().to_path_buf();
        let updates = [
            FileUpdate::Progress {
                id: 1,
                done: 1_200_000_000,
            },
            FileUpdate::Progress {
                id: 2,
                done: 640_000_000,
            },
            FileUpdate::Sent { id: 5 },
            FileUpdate::Cancelled { id: 7 },
            FileUpdate::Saved {
                id: 4,
                path: downloads.join("Invoice-0412.pdf"),
            },
            FileUpdate::Saved {
                id: 6,
                path: downloads.join("screenshots.zip"),
            },
            FileUpdate::Failed {
                id: 8,
                error: "disk full".into(),
            },
        ];
        for update in updates {
            m.apply(RuntimeEvent::File(update), &mut intents, cx);
        }
    });
    WindowManager::execute(intents, model, cx);
    let model = model.clone();
    cx.spawn(async move |cx| {
        let (mut sent, mut received) = (1_200_000_000u64, 640_000_000u64);
        loop {
            cx.background_executor()
                .timer(Duration::from_millis(100))
                .await;
            // 48 MB/s out, 52 MB/s in.
            sent = (sent + 4_800_000) % 3_400_000_000;
            received = (received + 5_200_000) % 1_800_000_000;
            model.update(cx, |m, cx| {
                for (id, done) in [(1, sent), (2, received)] {
                    let update = FileUpdate::Progress { id, done };
                    m.apply(RuntimeEvent::File(update), &mut Vec::new(), cx);
                }
            });
        }
    })
    .detach();
}

fn peer(id: &str, name: &str, os: &str, busy: bool, compatible: bool) -> PeerView {
    PeerView {
        id: id.into(),
        name: name.into(),
        os: os.into(),
        addr: "192.168.1.30:54546".parse().expect("valid address"),
        busy,
        compatible,
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let state = args.first().cloned().unwrap_or_else(|| "19:653".into());
    let offline = args.iter().any(|a| a == "offline");
    let lang = if args.iter().any(|a| a == "tr") {
        Lang::Tr
    } else {
        Lang::En
    };
    let narrow = args.iter().any(|a| a == "narrow");
    let mode = if args.iter().any(|a| a == "files") {
        Mode::FileTransfer
    } else {
        Mode::RemoteControl
    };
    gpui_kit::application()
        .with_assets(AppAssets)
        .run(move |cx: &mut App| {
            gpui_kit::init(cx);
            if let Err(err) = load_fonts(cx) {
                eprintln!("bundled fonts not loaded: {err:#}");
            }
            theme::apply(cx);
            cx.set_global(I18n(lang));
            let config = Config {
                device_name: "Ahmet's MacBook Air".into(),
                lang,
                last_update_check: Some(controlify_app::update::now_unix()),
                ..Config::defaults()
            };
            let viewer = ["13:364", "13:420", "19:877", "no-frame"].contains(&state.as_str());
            let port: Rc<dyn RuntimePort> = if offline {
                Rc::new(Offline)
            } else {
                let frame = viewer.then(|| synthetic_frame(2560, 1600));
                Rc::new(Demo(RefCell::new(frame)))
            };
            let notifier =
                ["13:469", "19:876", "13:498", "screen-failed"].contains(&state.as_str());
            let windows_note = state == "13:469";
            let model = cx.new(|cx| {
                let model = AppModel::new(port, config, cx)
                    .with_device_id("R3MZ8KPT".into())
                    .with_pane_check(|pane| pane == Pane::ScreenRecording)
                    .with_update_fetch(|| Ok("v99.0.0".into()));
                if windows_note {
                    model.with_capabilities(Capabilities {
                        capture: true,
                        input: true,
                        note: Some(Limitation::WindowsElevatedWindows),
                    })
                } else {
                    model
                }
            });
            let receiving = state != "19:653";
            let peers = if state == "7:163" {
                Vec::new()
            } else {
                vec![
                    peer("K7F29QX4", "Mac Studio", "macos", false, true),
                    peer("2HXNT6VA", "DESKTOP-4F2KQ", "windows", false, true),
                    peer("M9QE4RLC", "ayse-thinkpad", "linux", true, true),
                    peer("WD3P7JYB", "Office iMac", "macos", false, false),
                ]
            };
            model.update(cx, |m, cx| {
                let mut intents = Vec::new();
                if receiving {
                    let addr = "192.168.1.14:54546".parse().ok();
                    m.apply(RuntimeEvent::Receiving { on: true, addr }, &mut intents, cx);
                }
                let has_peers = !peers.is_empty();
                m.apply(RuntimeEvent::Peers(peers), &mut intents, cx);
                if has_peers {
                    m.select_peer("K7F29QX4".into(), cx);
                }
                if let Some(ev) = dialog_event(&state, mode) {
                    m.apply(ev, &mut intents, cx);
                }
                if state == "connecting" {
                    m.connect(cx);
                }
            });
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                    None,
                    size(px(760.), px(720.)),
                    cx,
                ))),
                ..TitleBar::window_options()
            };
            if viewer {
                open_viewer(&model, &state, narrow, cx);
                return;
            }
            if notifier {
                open_notifier(&model, &state, cx);
                return;
            }
            if state == "14:441" {
                open_files(&model, cx);
                return;
            }
            let window = match state.as_str() {
                "14:621" => Some(WindowIntent::OpenPermissions),
                "14:693" => Some(WindowIntent::OpenSettings),
                _ => None,
            };
            if let Some(window) = window {
                WindowManager::execute(vec![window], &model, cx);
                return;
            }
            if state == "update" {
                model.update(cx, |m, cx| m.check_for_updates(cx));
            }
            gpui_kit::open_window(options, cx, move |window, cx| {
                cx.new(|cx| MainWindow::new(model, window, cx))
            })
            .detach_and_log_err(cx);
        });
}

/// The event that puts the main window in the dialog state `state`.
fn dialog_event(state: &str, mode: Mode) -> Option<RuntimeEvent> {
    let failed = |name: &str, failure| RuntimeEvent::RequestFailed {
        name: name.into(),
        failure,
    };
    Some(match state {
        "8:292" => RuntimeEvent::Incoming {
            request: 1,
            from: Requester {
                id: "R3MZ8KPT".into(),
                name: "Ahmet's MacBook Air".into(),
                os: "macos".into(),
                ip: "192.168.1.14".parse().ok(),
            },
            mode,
            sas: "482913".into(),
        },
        "12:295" => RuntimeEvent::Waiting {
            name: "Mac Studio".into(),
            mode,
            sas: "482913".into(),
        },
        "12:317" => failed("Mac Studio", Failure::Declined),
        "12:333" => failed("Mac Studio", Failure::Busy),
        "12:352" => failed(
            "10.8.0.12:54546",
            Failure::Unreachable {
                addr: "10.8.0.12:54546".into(),
            },
        ),
        "no-answer" => failed("Mac Studio", Failure::NoAnswer),
        "lost" => failed("Mac Studio", Failure::Lost),
        "incompatible" => failed("Office iMac", Failure::Incompatible),
        "confirm" => RuntimeEvent::ConfirmCode {
            request: 1,
            name: "Mac Studio".into(),
            mode,
            sas: "482913".into(),
        },
        _ => return None,
    })
}

//! Opens the main window with sample data in one of its Figma states, for
//! screenshot QA. No network: commands are logged and dropped.
//!
//! `cargo run -p controlify-app --example main_window_states -- <state>`
//! where `<state>` is `19:653` (not receiving, default), `7:2` (receiving)
//! or `7:163` (receiving, no devices). Add `offline` for the offline alert.

use std::rc::Rc;

use controlify_app::config::Config;
use controlify_app::runtime::{PeerView, RuntimeCommand, RuntimeEvent};
use controlify_app::text::{I18n, Lang};
use controlify_app::ui::assets::{AppAssets, load_fonts};
use controlify_app::ui::bridge::Offline;
use controlify_app::ui::main_window::MainWindow;
use controlify_app::ui::model::{AppModel, RuntimePort};
use controlify_app::ui::theme;
use controlify_platform::jpeg::Bgra;
use gpui_kit::component::TitleBar;
use gpui_kit::prelude::*;
use gpui_kit::{App, Bounds, WindowBounds, WindowOptions, px, size};

struct Demo;

impl RuntimePort for Demo {
    fn send(&self, cmd: RuntimeCommand) {
        println!("command: {cmd:?}");
    }

    fn take_frame(&self) -> Option<Bgra> {
        None
    }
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
    gpui_kit::application()
        .with_assets(AppAssets)
        .run(move |cx: &mut App| {
            gpui_kit::init(cx);
            if let Err(err) = load_fonts(cx) {
                eprintln!("bundled fonts not loaded: {err:#}");
            }
            theme::apply(cx);
            cx.set_global(I18n(Lang::En));
            let config = Config {
                device_name: "Ahmet's MacBook Air".into(),
                ..Config::defaults()
            };
            let port: Rc<dyn RuntimePort> = if offline {
                Rc::new(Offline)
            } else {
                Rc::new(Demo)
            };
            let model =
                cx.new(|cx| AppModel::new(port, config, cx).with_device_id("R3MZ8KPT".into()));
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
            });
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                    None,
                    size(px(760.), px(720.)),
                    cx,
                ))),
                ..TitleBar::window_options()
            };
            gpui_kit::open_window(options, cx, move |window, cx| {
                cx.new(|cx| MainWindow::new(model, window, cx))
            })
            .detach_and_log_err(cx);
        });
}

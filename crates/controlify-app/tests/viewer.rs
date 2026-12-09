//! Viewer window flows in a headless Root window. Test windows have no raw
//! window handle, so the keyboard takes the GPUI fallback path.

#[path = "support/fake_port.rs"]
mod fake_port;

use std::cell::Cell;
use std::rc::Rc;

use controlify_app::config::Config;
use controlify_app::runtime::{Requester, RuntimeCommand, RuntimeEvent};
use controlify_app::text::{I18n, Lang};
use controlify_app::ui::model::AppModel;
use controlify_app::ui::theme;
use controlify_app::ui::viewer::ViewerWindow;
use controlify_net::msg::{Mode, MonitorInfo, MouseButton, Msg, ViewOnlyReason};
use controlify_platform::jpeg::Bgra;
use fake_port::FakePort;
use gpui_kit::base::Root;
use gpui_kit::test::{TestEventExt, TestWindowExt};
use gpui_kit::{
    AppContext, Context, Entity, TestAppContext, VisualTestContext, Window, WindowHandle, point,
    px, size,
};

/// The test window's width; `open` makes the surface below the header square.
const WIDTH: f32 = 800.;

struct Opened {
    port: FakePort,
    model: Entity<AppModel>,
    window: WindowHandle<Root>,
}

fn monitor(id: u32, primary: bool) -> MonitorInfo {
    MonitorInfo {
        id,
        name: format!("Display {id}"),
        width: 1920,
        height: 1080,
        primary,
    }
}

fn apply(model: &Entity<AppModel>, ev: RuntimeEvent, cx: &mut TestAppContext) {
    model.update(cx, |m, cx| m.apply(ev, &mut Vec::new(), cx));
    cx.run_until_parked();
}

fn frame(width: u32, height: u32) -> Bgra {
    Bgra {
        width,
        height,
        pixels: vec![0; (width * height * 4) as usize],
    }
}

/// A viewer for an active remote-control session with one monitor and a
/// 1920×1080 frame. The window is sized so the surface is 800×800.
fn open(cx: &mut TestAppContext) -> Opened {
    cx.update(gpui_kit::init);
    cx.update(theme::apply);
    cx.update(|cx| cx.set_global(I18n(Lang::En)));
    let port = FakePort::default();
    let model = cx.new(|cx| AppModel::new(Rc::new(port.clone()), Config::defaults(), cx));
    apply(
        &model,
        RuntimeEvent::SessionStarted {
            mode: Mode::RemoteControl,
            initiator: true,
            peer: Requester {
                id: "K7F29QX4".into(),
                name: "Mac Studio".into(),
                os: "macos".into(),
                ip: None,
            },
        },
        cx,
    );
    apply(&model, RuntimeEvent::Monitors(vec![monitor(7, true)]), cx);
    port.frames.borrow_mut().push_back(frame(1920, 1080));
    apply(&model, RuntimeEvent::FrameReady, cx);

    let view_model = model.clone();
    let window = cx.open_window(
        size(px(WIDTH), px(1000.)),
        |window: &mut Window, cx: &mut Context<Root>| {
            let view = cx.new(|cx| ViewerWindow::new(view_model, window, cx));
            Root::new(view, window, cx)
        },
    );
    // Test windows start inactive; focus events need an active window.
    cx.update_window(window.into(), |_, window, _| window.activate_window())
        .unwrap();
    cx.run_until_parked();
    // Make the surface exactly 800×800 below the header.
    let header = cx
        .update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            window.find("remote-surface").bounds().origin.y
        })
        .unwrap();
    VisualTestContext::from_window(window.into(), cx)
        .simulate_resize(size(px(WIDTH), header + px(WIDTH)));
    cx.update_window(window.into(), |_, window, cx| window.render_frame(cx))
        .unwrap();
    port.commands.borrow_mut().clear();
    Opened {
        port,
        model,
        window,
    }
}

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-3
}

/// Moves to the centre of monitor 7, a move directly before the down, then
/// the up.
fn assert_centre_click(sent: &[RuntimeCommand]) {
    let down = RuntimeCommand::Input(Msg::MouseButton {
        button: MouseButton::Left,
        down: true,
    });
    let up = RuntimeCommand::Input(Msg::MouseButton {
        button: MouseButton::Left,
        down: false,
    });
    let at = sent.iter().position(|c| *c == down).expect("a button-down");
    assert!(at > 0, "{sent:?}");
    assert_eq!(sent[at + 1..], [up], "{sent:?}");
    for cmd in &sent[..at] {
        match cmd {
            RuntimeCommand::Input(Msg::MouseMove { monitor, x, y }) => {
                assert_eq!(*monitor, 7);
                assert!(close(*x, 0.5) && close(*y, 0.5), "{x} {y}");
            }
            other => panic!("expected a move, got {other:?}"),
        }
    }
}

#[gpui_kit::test]
fn click_in_letterbox_sends_normalized_move_and_button(cx: &mut TestAppContext) {
    let o = open(cx);
    cx.update_window(o.window.into(), |_, window, cx| {
        let surface = window.find("remote-surface").bounds();
        assert_eq!(surface.size, size(px(WIDTH), px(WIDTH)));
        // 1920×1080 in 800×800: the image is 800×450 with 175 px bars.
        window.click_at("remote-surface", point(px(400.), px(400.)), cx);
    })
    .unwrap();
    assert_centre_click(&o.port.sent());

    // The top bar is outside the image: nothing is sent.
    o.port.commands.borrow_mut().clear();
    cx.update_window(o.window.into(), |_, window, cx| {
        window.click_at("remote-surface", point(px(400.), px(80.)), cx);
    })
    .unwrap();
    assert_eq!(o.port.sent(), vec![]);
}

#[gpui_kit::test]
fn typing_sends_hid_keys(cx: &mut TestAppContext) {
    let o = open(cx);
    cx.update_window(o.window.into(), |_, window, cx| {
        // The surface has focus from the start.
        assert_eq!(window.find("remote-surface").focused(), Some(true));
        // `simulate_keystrokes` sends only key-downs; `press` sends both.
        window.press("a", cx);
    })
    .unwrap();
    assert_eq!(
        o.port.sent(),
        vec![
            RuntimeCommand::Input(Msg::Key {
                hid_usage: 0x04,
                down: true
            }),
            RuntimeCommand::Input(Msg::Key {
                hid_usage: 0x04,
                down: false
            }),
        ]
    );
}

#[gpui_kit::test]
fn blur_releases_held_keys(cx: &mut TestAppContext) {
    let o = open(cx);
    cx.update_window(o.window.into(), |_, window, cx| {
        window.click_at("remote-surface", point(px(400.), px(80.)), cx);
        window.key_down("a", false, cx);
    })
    .unwrap();
    assert_eq!(
        o.port.sent(),
        vec![RuntimeCommand::Input(Msg::Key {
            hid_usage: 0x04,
            down: true
        })]
    );
    cx.update_window(o.window.into(), |_, window, cx| {
        window.within("quality").click("input", cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert_eq!(
        o.port.sent().last(),
        Some(&RuntimeCommand::Input(Msg::Key {
            hid_usage: 0x04,
            down: false
        }))
    );
}

#[gpui_kit::test]
fn deactivation_releases_held_keys(cx: &mut TestAppContext) {
    let o = open(cx);
    cx.update_window(o.window.into(), |_, window, cx| {
        window.click_at("remote-surface", point(px(400.), px(80.)), cx);
        window.key_down("b", false, cx);
    })
    .unwrap();
    o.port.commands.borrow_mut().clear();
    VisualTestContext::from_window(o.window.into(), cx).deactivate_window();
    assert_eq!(
        o.port.sent(),
        vec![RuntimeCommand::Input(Msg::Key {
            hid_usage: 0x05,
            down: false
        })]
    );
}

#[gpui_kit::test]
fn view_only_hides_swap_and_shows_tag(cx: &mut TestAppContext) {
    let o = open(cx);
    cx.update_window(o.window.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find("swap").visible());
        assert!(window.try_find("view-only").is_none());
    })
    .unwrap();

    // Stopped by the other side, which may resume: tag, no alert; the swap
    // switch stays.
    apply(
        &o.model,
        RuntimeEvent::ViewOnly(Some(ViewOnlyReason::User)),
        cx,
    );
    cx.update_window(o.window.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find("view-only").visible());
        assert!(window.find("swap").visible());
        assert!(window.try_find("view-only-unsupported").is_none());
    })
    .unwrap();

    // The target cannot inject: tag, alert, no swap switch.
    apply(
        &o.model,
        RuntimeEvent::ViewOnly(Some(ViewOnlyReason::Unsupported)),
        cx,
    );
    cx.update_window(o.window.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find("view-only").visible());
        assert!(window.find("view-only-unsupported").visible());
        assert!(window.try_find("swap").is_none());
    })
    .unwrap();

    // A view-only session sends no input.
    o.port.commands.borrow_mut().clear();
    cx.update_window(o.window.into(), |_, window, cx| {
        window.click_at("remote-surface", point(px(400.), px(400.)), cx);
        window.press("a", cx);
    })
    .unwrap();
    assert_eq!(o.port.sent(), vec![]);
}

#[gpui_kit::test]
fn click_after_view_only_ends_moves_first(cx: &mut TestAppContext) {
    let o = open(cx);
    let click = |cx: &mut TestAppContext| {
        cx.update_window(o.window.into(), |_, window, cx| {
            window.click_at("remote-surface", point(px(400.), px(400.)), cx);
        })
        .unwrap();
    };
    apply(
        &o.model,
        RuntimeEvent::ViewOnly(Some(ViewOnlyReason::User)),
        cx,
    );
    click(cx);
    apply(&o.model, RuntimeEvent::ViewOnly(None), cx);
    o.port.commands.borrow_mut().clear();
    click(cx);
    assert_centre_click(&o.port.sent());
}

#[gpui_kit::test]
fn new_frame_drops_previous(cx: &mut TestAppContext) {
    let o = open(cx);
    let dropped = Rc::new(Cell::new(0));
    let slot = cx.read(|cx| o.model.read(cx).frame_slot());
    let counter = dropped.clone();
    slot.update(cx, |slot, _| {
        slot.set_image_drop(Box::new(move |_, _| counter.set(counter.get() + 1)))
    });

    o.port.frames.borrow_mut().push_back(frame(1280, 720));
    apply(&o.model, RuntimeEvent::FrameReady, cx);
    cx.update_window(o.window.into(), |_, window, cx| window.render_frame(cx))
        .unwrap();
    assert_eq!(dropped.get(), 1);
    let shown = cx.read(|cx| {
        slot.read(cx)
            .frame()
            .map(|f| (f.size(0).width.0, f.size(0).height.0))
    });
    assert_eq!(shown, Some((1280, 720)));
}

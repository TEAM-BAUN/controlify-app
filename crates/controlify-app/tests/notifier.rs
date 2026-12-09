//! Session notifier flows in a headless Root window.

#[path = "support/fake_port.rs"]
mod fake_port;

use std::rc::Rc;
use std::time::Duration;

use controlify_app::config::Config;
use controlify_app::runtime::{Requester, RuntimeCommand, RuntimeEvent};
use controlify_app::text::{I18n, Lang};
use controlify_app::ui::model::AppModel;
use controlify_app::ui::notifier::{NotifierWindow, notifier_height};
use controlify_app::ui::theme;
use controlify_net::msg::Mode;
use controlify_platform::permissions::{Capabilities, Limitation};
use fake_port::FakePort;
use gpui_kit::base::Root;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AppContext, Context, TestAppContext, Window, WindowHandle, px, size};

const MAC: Capabilities = Capabilities {
    capture: true,
    input: true,
    note: None,
};

struct Opened {
    port: FakePort,
    window: WindowHandle<Root>,
}

/// A notifier for an active session where this side is the target.
fn open(mode: Mode, caps: Capabilities, cx: &mut TestAppContext) -> Opened {
    cx.update(gpui_kit::init);
    cx.update(theme::apply);
    cx.update(|cx| cx.set_global(I18n(Lang::En)));
    let port = FakePort::default();
    let model = cx.new(|cx| {
        AppModel::new(Rc::new(port.clone()), Config::defaults(), cx).with_capabilities(caps)
    });
    model.update(cx, |m, cx| {
        m.apply(
            RuntimeEvent::SessionStarted {
                mode: mode.clone(),
                initiator: false,
                peer: Requester {
                    id: "R3MZ8KPT".into(),
                    name: "Ahmet's MacBook Air".into(),
                    os: "macos".into(),
                    ip: None,
                },
            },
            &mut Vec::new(),
            cx,
        )
    });
    let window = cx.open_window(
        size(px(340.), px(274.)),
        move |window: &mut Window, cx: &mut Context<Root>| {
            let view = cx.new(|cx| NotifierWindow::new(model, mode, window, cx));
            Root::new(view, window, cx)
        },
    );
    cx.run_until_parked();
    port.commands.borrow_mut().clear();
    Opened { port, window }
}

#[gpui_kit::test]
fn view_only_switch_sends_command(cx: &mut TestAppContext) {
    let o = open(Mode::RemoteControl, MAC, cx);
    cx.update_window(o.window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("view-only", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(o.window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("view-only", cx);
    })
    .unwrap();
    assert_eq!(
        o.port.sent(),
        vec![
            RuntimeCommand::SetViewOnly(true),
            RuntimeCommand::SetViewOnly(false)
        ]
    );
}

#[gpui_kit::test]
fn end_button_ends_session(cx: &mut TestAppContext) {
    let o = open(Mode::FileTransfer, MAC, cx);
    cx.update_window(o.window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("end-session", cx);
    })
    .unwrap();
    assert_eq!(o.port.sent(), vec![RuntimeCommand::EndSession]);
}

#[gpui_kit::test]
fn files_variant_has_no_switch(cx: &mut TestAppContext) {
    let o = open(Mode::FileTransfer, MAC, cx);
    cx.update_window(o.window.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find("end-session").visible());
        assert!(window.try_find("view-only").is_none());
    })
    .unwrap();
}

#[gpui_kit::test]
fn timer_advances(cx: &mut TestAppContext) {
    let o = open(Mode::RemoteControl, MAC, cx);
    cx.executor().advance_clock(Duration::from_secs(3));
    cx.run_until_parked();
    cx.update_window(o.window.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find("timer").label(), Some("00:00:03"));
    })
    .unwrap();
}

#[gpui_kit::test]
fn no_switch_when_input_is_unsupported(cx: &mut TestAppContext) {
    let wayland = Capabilities {
        capture: true,
        input: false,
        note: Some(Limitation::WaylandViewOnly),
    };
    let o = open(Mode::RemoteControl, wayland, cx);
    cx.update_window(o.window.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("view-only").is_none());
        assert!(window.find("limitation").visible());
    })
    .unwrap();
}

#[gpui_kit::test]
fn alert_follows_the_platform_note(cx: &mut TestAppContext) {
    let windows = Capabilities {
        capture: true,
        input: true,
        note: Some(Limitation::WindowsElevatedWindows),
    };
    let o = open(Mode::RemoteControl, windows, cx);
    cx.update_window(o.window.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find("limitation").visible());
        assert!(window.find("view-only").visible());
    })
    .unwrap();

    let o = open(Mode::RemoteControl, MAC, cx);
    cx.update_window(o.window.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("limitation").is_none());
    })
    .unwrap();
}

/// The window opens at an estimate and then fits its content, so End session
/// always sits one padding (16 px) above the bottom edge, wrapped text or not.
/// The estimate is never shorter than the fit: it is all a platform that
/// ignores `resize` would show.
#[gpui_kit::test]
fn window_fits_its_content(cx: &mut TestAppContext) {
    let windows = Capabilities {
        capture: true,
        input: true,
        note: Some(Limitation::WindowsElevatedWindows),
    };
    let wayland = Capabilities {
        capture: true,
        input: false,
        note: Some(Limitation::WaylandViewOnly),
    };
    for lang in [Lang::En, Lang::Tr] {
        for (mode, caps) in [
            (Mode::RemoteControl, windows),
            (Mode::RemoteControl, wayland),
            (Mode::RemoteControl, MAC),
            (Mode::FileTransfer, MAC),
        ] {
            let estimate = notifier_height(&mode, caps);
            let o = open(mode, caps, cx);
            cx.update(|cx| cx.set_global(I18n(lang)));
            cx.update_window(o.window.into(), |_, window, cx| window.render_frame(cx))
                .unwrap();
            cx.run_until_parked();
            cx.update_window(o.window.into(), |_, window, cx| {
                window.render_frame(cx);
                let height = window.bounds().size.height;
                let bottom = window.find("end-session").bounds().bottom();
                // Within half a pixel: text metrics and rounding differ by platform.
                let gap = height - bottom;
                assert!(
                    (gap - px(16.)).abs() <= px(0.5),
                    "{lang:?} {caps:?}: {gap:?}"
                );
                assert!(
                    estimate >= height,
                    "{lang:?} {caps:?}: {estimate:?} < {height:?}"
                );
            })
            .unwrap();
        }
    }
}

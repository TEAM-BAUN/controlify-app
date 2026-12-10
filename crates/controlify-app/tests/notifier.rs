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
use controlify_platform::permissions::{Capabilities, Limitation, Pane};
use fake_port::FakePort;
use gpui_kit::base::Root;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AppContext, Context, Entity, TestAppContext, Window, WindowHandle, px, size};

const MAC: Capabilities = Capabilities {
    capture: true,
    input: true,
    note: None,
};

struct Opened {
    port: FakePort,
    model: Entity<AppModel>,
    window: WindowHandle<Root>,
}

/// A notifier for an active session where this side is the target, with
/// every macOS permission granted.
fn open(mode: Mode, caps: Capabilities, cx: &mut TestAppContext) -> Opened {
    open_with(mode, caps, |_| true, cx)
}

fn open_with(
    mode: Mode,
    caps: Capabilities,
    granted: fn(Pane) -> bool,
    cx: &mut TestAppContext,
) -> Opened {
    cx.update(gpui_kit::init);
    cx.update(theme::apply);
    cx.update(|cx| cx.set_global(I18n(Lang::En)));
    let port = FakePort::default();
    let model = cx.new(|cx| {
        AppModel::new(Rc::new(port.clone()), Config::defaults(), cx)
            .with_capabilities(caps)
            .with_pane_check(granted)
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
    let view_model = model.clone();
    let window = cx.open_window(
        size(px(340.), px(274.)),
        move |window: &mut Window, cx: &mut Context<Root>| {
            let view = cx.new(|cx| NotifierWindow::new(view_model, mode, window, cx));
            Root::new(view, window, cx)
        },
    );
    cx.run_until_parked();
    port.commands.borrow_mut().clear();
    Opened {
        port,
        model,
        window,
    }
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
    let missing: fn(Pane) -> bool = |pane| pane != Pane::ScreenRecording;
    for lang in [Lang::En, Lang::Tr] {
        for (mode, caps, granted) in [
            (Mode::RemoteControl, windows, missing),
            (Mode::RemoteControl, wayland, missing),
            (Mode::RemoteControl, MAC, missing),
            (Mode::RemoteControl, MAC, |_: Pane| true),
            (Mode::FileTransfer, MAC, missing),
        ] {
            let o = open_with(mode.clone(), caps, granted, cx);
            let estimate = cx.read(|cx| notifier_height(&mode, o.model.read(cx)));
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

fn shows(o: &Opened, id: &'static str, cx: &mut TestAppContext) -> bool {
    cx.update_window(o.window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.try_find(id).is_some_and(|e| e.visible())
    })
    .unwrap()
}

#[gpui_kit::test]
fn stream_failure_shows_a_notice(cx: &mut TestAppContext) {
    let o = open(Mode::RemoteControl, MAC, cx);
    assert!(!shows(&o, "screen-not-shared", cx));
    o.model.update(cx, |m, cx| {
        m.apply(
            RuntimeEvent::StreamFailed("capture failed".into()),
            &mut Vec::new(),
            cx,
        )
    });
    cx.run_until_parked();
    assert!(shows(&o, "screen-not-shared", cx));
}

/// Screen Recording missing on a Mac: the notice shows before any failure.
#[gpui_kit::test]
fn missing_screen_recording_shows_a_notice(cx: &mut TestAppContext) {
    let o = open_with(
        Mode::RemoteControl,
        MAC,
        |pane| pane != Pane::ScreenRecording,
        cx,
    );
    assert_eq!(
        shows(&o, "screen-not-shared", cx),
        cfg!(target_os = "macos")
    );
    // A file session shares no screen.
    let o = open_with(
        Mode::FileTransfer,
        MAC,
        |pane| pane != Pane::ScreenRecording,
        cx,
    );
    assert!(!shows(&o, "screen-not-shared", cx));
}

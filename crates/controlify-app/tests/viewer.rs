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
use controlify_app::ui::remote_surface::NO_FRAME_NOTICE;
use controlify_app::ui::theme;
use controlify_app::ui::viewer::ViewerWindow;
use controlify_net::msg::{Mode, MonitorInfo, MouseButton, Msg, Quality, ViewOnlyReason};
use controlify_platform::jpeg::Bgra;
use fake_port::FakePort;
use gpui_kit::base::Root;
use gpui_kit::test::{TestEventExt, TestWindowExt};
use gpui_kit::{
    AppContext, Context, Entity, Modifiers, TestAppContext, VisualTestContext, Window,
    WindowHandle, point, px, size,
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
    open_with_frame(true, cx)
}

fn open_with_frame(with_frame: bool, cx: &mut TestAppContext) -> Opened {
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
    if with_frame {
        port.frames.borrow_mut().push_back(frame(1920, 1080));
        apply(&model, RuntimeEvent::FrameReady, cx);
    }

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

fn visible(o: &Opened, id: &'static str, cx: &mut TestAppContext) -> bool {
    cx.update_window(o.window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.try_find(id).is_some_and(|e| e.visible())
    })
    .unwrap()
}

/// Until the first frame the surface says it is waiting; after
/// `NO_FRAME_NOTICE` it explains what may be wrong on the other side.
#[gpui_kit::test]
fn waiting_for_the_first_frame(cx: &mut TestAppContext) {
    let o = open_with_frame(false, cx);
    assert!(visible(&o, "waiting-for-screen", cx));
    assert!(!visible(&o, "no-screen", cx));

    cx.executor().advance_clock(NO_FRAME_NOTICE);
    cx.run_until_parked();
    assert!(visible(&o, "no-screen", cx));
    assert!(!visible(&o, "waiting-for-screen", cx));

    o.port.frames.borrow_mut().push_back(frame(1920, 1080));
    apply(&o.model, RuntimeEvent::FrameReady, cx);
    assert!(!visible(&o, "no-screen", cx));
    assert!(!visible(&o, "waiting-for-screen", cx));
}

#[gpui_kit::test]
fn a_frame_in_time_shows_no_notice(cx: &mut TestAppContext) {
    let o = open(cx);
    assert!(!visible(&o, "waiting-for-screen", cx));
    cx.executor().advance_clock(NO_FRAME_NOTICE);
    cx.run_until_parked();
    assert!(!visible(&o, "no-screen", cx));
}

fn key(hid_usage: u16, down: bool) -> RuntimeCommand {
    RuntimeCommand::Input(Msg::Key { hid_usage, down })
}

/// Root binds Tab and Shift+Tab to focus moves; on the surface they are
/// keys for the remote side and focus stays.
#[gpui_kit::test]
fn tab_goes_to_the_remote_and_keeps_focus(cx: &mut TestAppContext) {
    let o = open(cx);
    cx.update_window(o.window.into(), |_, window, cx| {
        window.press("tab", cx);
        assert_eq!(window.find("remote-surface").focused(), Some(true));
        window.change_modifiers(Modifiers::shift(), cx);
        window.press("tab", cx);
        window.change_modifiers(Modifiers::none(), cx);
        assert_eq!(window.find("remote-surface").focused(), Some(true));
        window.press("a", cx);
    })
    .unwrap();
    let sent = o.port.sent();
    let shift = 0xE1;
    assert_eq!(
        sent,
        vec![
            key(0x2B, true),
            key(0x2B, false),
            key(shift, true),
            key(0x2B, true),
            key(0x2B, false),
            key(shift, false),
            key(0x04, true),
            key(0x04, false),
        ],
        "{sent:?}"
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

#[gpui_kit::test]
fn frames_do_not_rerender_the_header(cx: &mut TestAppContext) {
    let o = open(cx);
    let header = cx.update_window(o.window.into(), |root, _, cx| {
        let view = root.downcast::<Root>().unwrap().read(cx).view().clone();
        view.downcast::<ViewerWindow>()
            .unwrap()
            .read(cx)
            .header()
            .clone()
    });
    let header = header.unwrap();
    let before = cx.read(|cx| header.read(cx).render_count());
    for _ in 0..3 {
        o.port.frames.borrow_mut().push_back(frame(1920, 1080));
        apply(&o.model, RuntimeEvent::FrameReady, cx);
        // A plain draw, as the platform does; `render_frame` refreshes the
        // whole window, which bypasses every cache.
        let surface_renders = cx
            .update_window(o.window.into(), |_, window, cx| {
                window.draw(cx).clear(cx);
                window.find("remote-surface").visible()
            })
            .unwrap();
        assert!(surface_renders);
    }
    assert_eq!(cx.read(|cx| header.read(cx).render_count()), before);

    // A model change still reaches it.
    apply(&o.model, RuntimeEvent::ClipboardActive(true), cx);
    cx.update_window(o.window.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find("clipboard-synced").visible());
    })
    .unwrap();
    assert!(cx.read(|cx| header.read(cx).render_count()) > before);
}

#[gpui_kit::test]
fn quality_select_still_opens_and_sends(cx: &mut TestAppContext) {
    let o = open(cx);
    cx.update_window(o.window.into(), |_, window, cx| {
        window.within("quality").click("input", cx);
        window.press("down", cx);
        window.press("enter", cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert_eq!(
        o.port.sent().last(),
        Some(&RuntimeCommand::SetQuality(Quality::High))
    );
}

/// A window point at `(x, y)` from the surface's top-left corner.
fn surface_point(window: &Window, x: f32, y: f32) -> gpui_kit::Point<gpui_kit::Pixels> {
    window.find("remote-surface").bounds().origin + point(px(x), px(y))
}

#[gpui_kit::test]
fn os_close_releases_held_input_before_ending(cx: &mut TestAppContext) {
    let o = open(cx);
    cx.update_window(o.window.into(), |_, window, cx| {
        let centre = surface_point(window, 400., 400.);
        window.pointer_move(centre, None, cx);
        window.pointer_down(centre, gpui_kit::MouseButton::Left, cx);
        window.key_down("a", false, cx);
    })
    .unwrap();
    o.port.commands.borrow_mut().clear();
    assert!(VisualTestContext::from_window(o.window.into(), cx).simulate_close());
    assert_eq!(
        o.port.sent(),
        vec![
            RuntimeCommand::Input(Msg::Key {
                hid_usage: 0x04,
                down: false
            }),
            RuntimeCommand::Input(Msg::MouseButton {
                button: MouseButton::Left,
                down: false
            }),
            RuntimeCommand::EndSession,
        ]
    );
}

/// The runtime drops input once the session is gone, so this up never
/// reaches the target (its own teardown releases held keys); the viewer
/// still clears its held state and sends the up.
#[gpui_kit::test]
fn session_end_releases_held_keys(cx: &mut TestAppContext) {
    let o = open(cx);
    cx.update_window(o.window.into(), |_, window, cx| {
        window.key_down("a", false, cx)
    })
    .unwrap();
    o.port.commands.borrow_mut().clear();
    apply(&o.model, RuntimeEvent::SessionEnded { by_peer: true }, cx);
    assert_eq!(
        o.port.sent(),
        vec![RuntimeCommand::Input(Msg::Key {
            hid_usage: 0x04,
            down: false
        })]
    );
}

fn moves(sent: &[RuntimeCommand]) -> Vec<(f32, f32)> {
    sent.iter()
        .filter_map(|c| match c {
            RuntimeCommand::Input(Msg::MouseMove { x, y, .. }) => Some((*x, *y)),
            _ => None,
        })
        .collect()
}

#[gpui_kit::test]
fn drag_past_the_image_edge_clamps(cx: &mut TestAppContext) {
    let o = open(cx);
    let left = gpui_kit::MouseButton::Left;
    cx.update_window(o.window.into(), |_, window, cx| {
        let centre = surface_point(window, 400., 400.);
        window.pointer_move(centre, None, cx);
        window.pointer_down(centre, left, cx);
    })
    .unwrap();
    o.port.commands.borrow_mut().clear();
    cx.update_window(o.window.into(), |_, window, cx| {
        // Onto the top bar, then above the surface (the header).
        window.pointer_move(surface_point(window, 200., 80.), Some(left), cx);
        window.pointer_move(surface_point(window, 600., -10.), Some(left), cx);
    })
    .unwrap();
    let got = moves(&o.port.sent());
    assert_eq!(got.len(), 2, "{:?}", o.port.sent());
    assert!(close(got[0].0, 0.25) && close(got[0].1, 0.0), "{got:?}");
    assert!(close(got[1].0, 0.75) && close(got[1].1, 0.0), "{got:?}");
}

#[gpui_kit::test]
fn move_off_the_image_without_a_button_sends_nothing(cx: &mut TestAppContext) {
    let o = open(cx);
    cx.update_window(o.window.into(), |_, window, cx| {
        window.pointer_move(surface_point(window, 200., 80.), None, cx);
        window.pointer_move(surface_point(window, 600., -10.), None, cx);
    })
    .unwrap();
    assert_eq!(o.port.sent(), vec![]);
}

#[gpui_kit::test]
fn default_quality_change_updates_the_viewer_select(cx: &mut TestAppContext) {
    let o = open(cx);
    let header = cx
        .update_window(o.window.into(), |root, _, cx| {
            let view = root.downcast::<Root>().unwrap().read(cx).view().clone();
            view.downcast::<ViewerWindow>()
                .unwrap()
                .read(cx)
                .header()
                .clone()
        })
        .unwrap();
    o.port.commands.borrow_mut().clear();
    // Settings' default quality, while the session runs.
    o.model
        .update(cx, |m, cx| m.set_default_quality(Quality::Low, cx));
    cx.run_until_parked();
    cx.read(|cx| assert_eq!(header.read(cx).quality(cx), Some(Quality::Low)));
    assert_eq!(
        o.port.sent(),
        vec![RuntimeCommand::SetDefaultQuality(Quality::Low)]
    );
}

#[gpui_kit::test]
fn session_quality_pick_survives_model_changes(cx: &mut TestAppContext) {
    let o = open(cx);
    cx.update_window(o.window.into(), |_, window, cx| {
        window.within("quality").click("input", cx);
        window.press("down", cx);
        window.press("enter", cx);
    })
    .unwrap();
    cx.run_until_parked();
    // An unrelated model change does not reset the viewer's own pick.
    apply(&o.model, RuntimeEvent::ClipboardActive(true), cx);
    let header = cx
        .update_window(o.window.into(), |root, _, cx| {
            let view = root.downcast::<Root>().unwrap().read(cx).view().clone();
            view.downcast::<ViewerWindow>()
                .unwrap()
                .read(cx)
                .header()
                .clone()
        })
        .unwrap();
    cx.read(|cx| assert_eq!(header.read(cx).quality(cx), Some(Quality::High)));
}

/// At the 640 px minimum width, in Turkish, with two monitors, the clipboard
/// synced and view-only on, End session stays inside the window and no two
/// toolbar controls overlap.
#[gpui_kit::test]
fn toolbar_fits_the_minimum_width(cx: &mut TestAppContext) {
    let o = open(cx);
    cx.update(|cx| cx.set_global(I18n(Lang::Tr)));
    apply(
        &o.model,
        RuntimeEvent::Monitors(vec![monitor(7, true), monitor(8, false)]),
        cx,
    );
    apply(&o.model, RuntimeEvent::ClipboardActive(true), cx);
    apply(
        &o.model,
        RuntimeEvent::ViewOnly(Some(ViewOnlyReason::User)),
        cx,
    );
    VisualTestContext::from_window(o.window.into(), cx).simulate_resize(size(px(640.), px(400.)));
    cx.update_window(o.window.into(), |_, window, cx| {
        window.render_frame(cx);
        let width = window.viewport_size().width;
        let end = window.find("end-session").bounds();
        assert!(
            end.origin.x >= px(0.) && end.right() <= width,
            "End session {end:?} outside 0..{width:?}"
        );
        let ids = [
            "peer-name",
            "session-timer",
            "view-only",
            "monitor",
            "quality",
            "swap",
            "clipboard-synced",
            "end-session",
        ];
        let bounds: Vec<_> = ids
            .iter()
            .map(|id| (*id, window.find(*id).bounds()))
            .collect();
        for (i, (a, ab)) in bounds.iter().enumerate() {
            assert!(ab.right() <= width, "{a} {ab:?} past {width:?}");
            for (b, bb) in &bounds[i + 1..] {
                let apart =
                    ab.right() <= bb.origin.x + px(0.5) || bb.right() <= ab.origin.x + px(0.5);
                assert!(apart, "{a} {ab:?} overlaps {b} {bb:?}");
            }
        }
    })
    .unwrap();
}

/// At full width in Turkish the Quality box fits "Kalite: Otomatik" instead
/// of truncating it in the Figma 140 px box.
#[gpui_kit::test]
fn quality_label_fits_at_full_width_in_turkish(cx: &mut TestAppContext) {
    let o = open(cx);
    cx.update(|cx| cx.set_global(I18n(Lang::Tr)));
    VisualTestContext::from_window(o.window.into(), cx).simulate_resize(size(px(1280.), px(800.)));
    cx.update_window(o.window.into(), |_, window, cx| {
        window.render_frame(cx);
        // Only the Select's "input" box is test-visible; its title gets the box
        // minus 2 × 10 px padding, 2 × 1 px border, 4 px gap and the 16 px caret.
        let input = window.within("quality").find("input").bounds();
        let title = input.size.width - px(42.);
        let text: gpui_kit::SharedString = "Kalite: Otomatik".into();
        let run = window.text_style().to_run(text.len());
        let font_size = gpui_kit::rems(0.875).to_pixels(window.rem_size());
        let needed = window
            .text_system()
            .shape_line(text, font_size, &[run], None)
            .width;
        assert!(
            title >= needed,
            "title {title:?} narrower than its label {needed:?}"
        );
    })
    .unwrap();
}

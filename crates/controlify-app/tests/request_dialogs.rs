//! Request dialog flows: keys and clicks in a headless Root window. The
//! incoming dialog must never accept by accident.

#[path = "support/fake_port.rs"]
mod fake_port;

use std::rc::Rc;

use controlify_app::config::Config;
use controlify_app::runtime::{Failure, Requester, RuntimeCommand, RuntimeEvent, Target};
use controlify_app::text::{I18n, Lang};
use controlify_app::ui::main_window::MainWindow;
use controlify_app::ui::model::{AppModel, Overlay};
use controlify_app::ui::request_dialogs::{ALLOW_ARM_DELAY, answer_for, confirm_for};
use controlify_app::ui::widgets::sas_code::SasCode;
use controlify_net::msg::Mode;
use fake_port::FakePort;
use gpui_kit::base::Root;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    AppContext, Context, Entity, Modifiers, TestAppContext, VisualTestContext, Window,
    WindowHandle, point, px, size,
};

struct Opened {
    port: FakePort,
    model: Entity<AppModel>,
    window: WindowHandle<Root>,
}

fn open(cx: &mut TestAppContext) -> Opened {
    cx.update(gpui_kit::init);
    cx.update(|cx| cx.set_global(I18n(Lang::En)));
    let port = FakePort::default();
    let model = cx.new(|cx| {
        AppModel::new(Rc::new(port.clone()), Config::defaults(), cx)
            .with_device_id("R3MZ8KPT".into())
            .with_permission_check(|| true)
    });
    let view_model = model.clone();
    let window = cx.open_window(
        size(px(760.), px(720.)),
        |window: &mut Window, cx: &mut Context<Root>| {
            let view = cx.new(|cx| MainWindow::new(view_model, window, cx));
            Root::new(view, window, cx)
        },
    );
    cx.run_until_parked();
    Opened {
        port,
        model,
        window,
    }
}

fn apply(o: &Opened, ev: RuntimeEvent, cx: &mut TestAppContext) {
    o.model.update(cx, |m, cx| m.apply(ev, &mut Vec::new(), cx));
    cx.run_until_parked();
    render(o, cx);
}

fn render(o: &Opened, cx: &mut TestAppContext) {
    cx.update_window(o.window.into(), |_, window, cx| window.render_frame(cx))
        .unwrap();
    cx.run_until_parked();
}

fn incoming(request: u64) -> RuntimeEvent {
    RuntimeEvent::Incoming {
        request,
        from: Requester {
            id: "K7F29QX4".into(),
            name: "Mac Studio".into(),
            os: "macos".into(),
            ip: Some("192.168.1.14".parse().unwrap()),
        },
        mode: Mode::RemoteControl,
        sas: "482913".into(),
    }
}

/// Opens the incoming dialog for request 7 and checks that neither button
/// holds focus.
fn open_incoming(cx: &mut TestAppContext) -> Opened {
    let o = open(cx);
    apply(&o, incoming(7), cx);
    cx.update_window(o.window.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find("allow").visible());
        assert_ne!(window.find("allow").focused(), Some(true));
        assert_ne!(window.find("decline").focused(), Some(true));
    })
    .unwrap();
    o
}

/// Lets the arming timer fire. Advances the clock only; tests that need a
/// fresh frame render one themselves.
fn arm(cx: &mut TestAppContext) {
    cx.executor().advance_clock(ALLOW_ARM_DELAY);
    cx.run_until_parked();
}

fn accepted(o: &Opened) -> bool {
    o.port
        .sent()
        .iter()
        .any(|c| matches!(c, RuntimeCommand::Answer { accept: true, .. }))
}

fn press(o: &Opened, key: &str, cx: &mut TestAppContext) {
    cx.update_window(o.window.into(), |_, window, cx| window.press(key, cx))
        .unwrap();
    cx.run_until_parked();
    render(o, cx);
}

fn click(o: &Opened, id: &'static str, cx: &mut TestAppContext) {
    cx.update_window(o.window.into(), |_, window, cx| window.click(id, cx))
        .unwrap();
    cx.run_until_parked();
    render(o, cx);
}

fn shows(o: &Opened, id: &'static str, cx: &mut TestAppContext) -> bool {
    cx.update_window(o.window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.try_find(id).is_some_and(|e| e.visible())
    })
    .unwrap()
}

fn overlay(o: &Opened, cx: &mut TestAppContext) -> Overlay {
    cx.read(|cx| o.model.read(cx).overlay().clone())
}

#[gpui_kit::test]
fn enter_does_not_accept(cx: &mut TestAppContext) {
    let o = open_incoming(cx);
    press(&o, "enter", cx);
    assert!(o.port.sent().is_empty());
    assert!(shows(&o, "allow", cx));
}

#[gpui_kit::test]
fn space_does_not_accept(cx: &mut TestAppContext) {
    let o = open_incoming(cx);
    press(&o, "space", cx);
    assert!(o.port.sent().is_empty());
    assert!(shows(&o, "allow", cx));
}

#[gpui_kit::test]
fn escape_declines(cx: &mut TestAppContext) {
    let o = open_incoming(cx);
    press(&o, "escape", cx);
    assert_eq!(
        o.port.sent(),
        vec![RuntimeCommand::Answer {
            request: 7,
            accept: false
        }]
    );
    assert_eq!(overlay(&o, cx), Overlay::None);
}

#[gpui_kit::test]
fn overlay_click_does_nothing(cx: &mut TestAppContext) {
    let o = open_incoming(cx);
    // Left of the 440 px surface, below the title bar: the backdrop.
    VisualTestContext::from_window(o.window.into(), cx)
        .simulate_click(point(px(10.), px(360.)), Modifiers::none());
    cx.run_until_parked();
    assert!(o.port.sent().is_empty());
    assert!(shows(&o, "allow", cx));
}

#[gpui_kit::test]
fn allow_click_accepts(cx: &mut TestAppContext) {
    let o = open_incoming(cx);
    arm(cx);
    render(&o, cx);
    click(&o, "allow", cx);
    assert_eq!(
        o.port.sent(),
        vec![RuntimeCommand::Answer {
            request: 7,
            accept: true
        }]
    );
    assert_eq!(overlay(&o, cx), Overlay::None);
}

#[gpui_kit::test]
fn allow_is_disabled_until_armed(cx: &mut TestAppContext) {
    let o = open_incoming(cx);
    cx.update_window(o.window.into(), |_, window, _| {
        assert_eq!(window.find("allow").disabled(), Some(true));
        // Decline works at once.
        assert_eq!(window.find("decline").disabled(), None);
    })
    .unwrap();
    click(&o, "allow", cx);
    assert!(o.port.sent().is_empty());

    cx.executor()
        .advance_clock(ALLOW_ARM_DELAY - std::time::Duration::from_millis(50));
    cx.run_until_parked();
    render(&o, cx);
    click(&o, "allow", cx);
    assert!(o.port.sent().is_empty());

    arm(cx);
    render(&o, cx);
    cx.update_window(o.window.into(), |_, window, _| {
        assert_eq!(window.find("allow").disabled(), None);
    })
    .unwrap();
    click(&o, "allow", cx);
    assert_eq!(
        o.port.sent(),
        vec![RuntimeCommand::Answer {
            request: 7,
            accept: true
        }]
    );
}

/// The timer redraws the window itself: a click on Allow's spot right
/// after arming, with no frame rendered by the test, accepts.
#[gpui_kit::test]
fn arming_redraws_the_dialog(cx: &mut TestAppContext) {
    let o = open_incoming(cx);
    // Past the entrance transition, still before arming.
    let half = ALLOW_ARM_DELAY / 2;
    cx.executor().advance_clock(half);
    cx.run_until_parked();
    let center = cx
        .update_window(o.window.into(), |_, window, cx| {
            window.render_frame(cx);
            assert_eq!(window.find("allow").disabled(), Some(true));
            window.find("allow").bounds().center()
        })
        .unwrap();
    cx.executor().advance_clock(ALLOW_ARM_DELAY - half);
    cx.run_until_parked();
    VisualTestContext::from_window(o.window.into(), cx).simulate_click(center, Modifiers::none());
    cx.run_until_parked();
    assert!(accepted(&o));
}

/// Tab, Tab, then `key` within the first second. An enabled Allow would be
/// focused after two Tabs and Space would accept; the disabled one is out
/// of the tab order. Enter never activates a button here: the dialog's Enter
/// binding (`on_ok`, a no-op) takes it.
fn tab_to_allow_then(key: &str, cx: &mut TestAppContext) -> Opened {
    let o = open_incoming(cx);
    press(&o, "tab", cx);
    press(&o, "tab", cx);
    press(&o, key, cx);
    o
}

#[gpui_kit::test]
fn tab_tab_enter_does_not_accept_before_arming(cx: &mut TestAppContext) {
    let o = tab_to_allow_then("enter", cx);
    assert!(!accepted(&o));
}

#[gpui_kit::test]
fn tab_tab_space_does_not_accept_before_arming(cx: &mut TestAppContext) {
    let o = tab_to_allow_then("space", cx);
    assert!(!accepted(&o));
}

/// After arming: `keys` pressed in order, each on a fresh frame.
fn armed_then(keys: &[&str], cx: &mut TestAppContext) -> Opened {
    let o = open_incoming(cx);
    arm(cx);
    render(&o, cx);
    for key in keys {
        press(&o, key, cx);
    }
    o
}

#[gpui_kit::test]
fn armed_tab_tab_enter_does_not_accept(cx: &mut TestAppContext) {
    let o = armed_then(&["tab", "tab", "enter"], cx);
    assert!(o.port.sent().is_empty());
    assert!(shows(&o, "allow", cx));
}

#[gpui_kit::test]
fn armed_tab_tab_space_accepts(cx: &mut TestAppContext) {
    let o = armed_then(&["tab", "tab", "space"], cx);
    assert_eq!(
        o.port.sent(),
        vec![RuntimeCommand::Answer {
            request: 7,
            accept: true
        }]
    );
}

#[gpui_kit::test]
fn armed_tab_space_declines(cx: &mut TestAppContext) {
    let o = armed_then(&["tab", "space"], cx);
    assert_eq!(
        o.port.sent(),
        vec![RuntimeCommand::Answer {
            request: 7,
            accept: false
        }]
    );
}

#[gpui_kit::test]
fn armed_space_or_enter_without_tab_does_nothing(cx: &mut TestAppContext) {
    let o = armed_then(&["space", "enter"], cx);
    assert!(o.port.sent().is_empty());
    assert!(shows(&o, "allow", cx));
}

#[gpui_kit::test]
fn allow_double_click_answers_once(cx: &mut TestAppContext) {
    let o = open_incoming(cx);
    arm(cx);
    render(&o, cx);
    // Both clicks land before the model's change closes the dialog.
    cx.update_window(o.window.into(), |_, window, cx| {
        window.click("allow", cx);
        window.click("allow", cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert_eq!(
        o.port.sent(),
        vec![RuntimeCommand::Answer {
            request: 7,
            accept: true
        }]
    );
}

#[gpui_kit::test]
fn stale_answer_does_not_reach_the_replacing_request(cx: &mut TestAppContext) {
    let o = open_incoming(cx);
    apply(&o, incoming(8), cx);
    // What request 7's Allow runs if a click reaches it while it leaves.
    cx.update(|cx| answer_for(&o.model, 7, true, cx));
    cx.run_until_parked();
    assert!(o.port.sent().is_empty());
    assert!(matches!(
        overlay(&o, cx),
        Overlay::Incoming { request: 8, .. }
    ));

    apply(&o, RuntimeEvent::IncomingCancelled, cx);
    cx.update(|cx| answer_for(&o.model, 8, true, cx));
    assert!(o.port.sent().is_empty());
}

#[gpui_kit::test]
fn cancelled_request_closes_its_dialog(cx: &mut TestAppContext) {
    let o = open_incoming(cx);
    apply(&o, RuntimeEvent::IncomingCancelled, cx);
    assert!(!shows(&o, "allow", cx));
    assert!(o.port.sent().is_empty());
}

#[gpui_kit::test]
fn replaced_request_answers_only_the_new_one(cx: &mut TestAppContext) {
    let o = open_incoming(cx);
    apply(&o, incoming(8), cx);
    press(&o, "escape", cx);
    assert_eq!(
        o.port.sent(),
        vec![RuntimeCommand::Answer {
            request: 8,
            accept: false
        }]
    );
}

#[gpui_kit::test]
fn waiting_escape_cancels(cx: &mut TestAppContext) {
    let o = open(cx);
    apply(
        &o,
        RuntimeEvent::Waiting {
            name: "Mac Studio".into(),
            mode: Mode::RemoteControl,
            sas: "482913".into(),
        },
        cx,
    );
    assert!(shows(&o, "cancel", cx));
    press(&o, "escape", cx);
    assert_eq!(o.port.sent(), vec![RuntimeCommand::CancelOutgoing]);
    assert_eq!(overlay(&o, cx), Overlay::None);
}

#[gpui_kit::test]
fn result_ok_dismisses(cx: &mut TestAppContext) {
    let o = open(cx);
    apply(
        &o,
        RuntimeEvent::RequestFailed {
            name: "Mac Studio".into(),
            failure: Failure::Declined,
        },
        cx,
    );
    click(&o, "ok", cx);
    assert_eq!(overlay(&o, cx), Overlay::None);
    assert!(!shows(&o, "ok", cx));
    assert!(o.port.sent().is_empty());
}

#[gpui_kit::test]
fn busy_try_again_sends_the_request_again(cx: &mut TestAppContext) {
    let o = open(cx);
    o.model
        .update(cx, |m, cx| m.set_address("10.8.0.12:54546".into(), cx));
    apply(
        &o,
        RuntimeEvent::RequestFailed {
            name: "10.8.0.12:54546".into(),
            failure: Failure::Busy,
        },
        cx,
    );
    click(&o, "try-again", cx);
    assert_eq!(
        o.port.sent(),
        vec![RuntimeCommand::Connect {
            target: Target::Address("10.8.0.12:54546".into()),
            mode: Mode::RemoteControl,
        }]
    );
}

#[test]
fn sas_groups_digits() {
    assert_eq!(SasCode::new("482913").text(), "482 913");
    // Anything that is not six digits is shown as it came.
    assert_eq!(SasCode::new("48291").text(), "48291");
}

fn open_code_check(cx: &mut TestAppContext) -> Opened {
    let o = open(cx);
    apply(
        &o,
        RuntimeEvent::ConfirmCode {
            request: 5,
            name: "Mac Studio".into(),
            mode: Mode::RemoteControl,
            sas: "482913".into(),
        },
        cx,
    );
    o
}

fn confirmed(accept: bool) -> Vec<RuntimeCommand> {
    vec![RuntimeCommand::ConfirmCode { request: 5, accept }]
}

#[gpui_kit::test]
fn code_check_shows_the_code(cx: &mut TestAppContext) {
    let o = open_code_check(cx);
    cx.update_window(o.window.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find("code").label(), Some("482 913"));
        assert!(window.find("codes-match").visible());
        assert!(window.find("cancel").visible());
    })
    .unwrap();
}

#[gpui_kit::test]
fn codes_match_confirms(cx: &mut TestAppContext) {
    let o = open_code_check(cx);
    click(&o, "codes-match", cx);
    assert_eq!(o.port.sent(), confirmed(true));
    assert_eq!(overlay(&o, cx), Overlay::None);
    assert!(!shows(&o, "codes-match", cx));
}

#[gpui_kit::test]
fn code_check_cancel_and_escape_reject(cx: &mut TestAppContext) {
    let o = open_code_check(cx);
    click(&o, "cancel", cx);
    assert_eq!(o.port.sent(), confirmed(false));

    let o = open_code_check(cx);
    press(&o, "escape", cx);
    assert_eq!(o.port.sent(), confirmed(false));
    assert_eq!(overlay(&o, cx), Overlay::None);
}

#[gpui_kit::test]
fn code_check_enter_does_nothing(cx: &mut TestAppContext) {
    let o = open_code_check(cx);
    press(&o, "enter", cx);
    assert!(o.port.sent().is_empty());
    assert!(shows(&o, "codes-match", cx));
}

#[gpui_kit::test]
fn stale_code_check_click_does_not_confirm_a_newer_one(cx: &mut TestAppContext) {
    let o = open_code_check(cx);
    cx.update(|cx| confirm_for(&o.model, 4, true, cx));
    assert!(o.port.sent().is_empty());
}

#[gpui_kit::test]
fn connecting_shows_cancel(cx: &mut TestAppContext) {
    let o = open(cx);
    o.model.update(cx, |m, cx| {
        m.set_address("10.8.0.12:54546".into(), cx);
        m.connect(cx);
    });
    cx.run_until_parked();
    render(&o, cx);
    assert!(shows(&o, "cancel", cx));
    press(&o, "escape", cx);
    assert_eq!(o.port.sent().last(), Some(&RuntimeCommand::CancelOutgoing));
    assert_eq!(overlay(&o, cx), Overlay::None);
}

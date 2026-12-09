//! Main window UI flows: real clicks and typing in a headless Root window.

#[path = "support/fake_port.rs"]
mod fake_port;

use std::net::SocketAddr;
use std::rc::Rc;
use std::time::Duration;

use controlify_app::config::Config;
use controlify_app::runtime::{PeerView, RuntimeCommand, RuntimeEvent, Target};
use controlify_app::text::{I18n, Lang};
use controlify_app::ui::bridge::Offline;
use controlify_app::ui::main_window::MainWindow;
use controlify_app::ui::model::{AppModel, RuntimePort};
use controlify_app::visibility::RECEIVE_WINDOW;
use controlify_net::msg::Mode;
use fake_port::FakePort;
use gpui_kit::base::Root;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    AppContext, Context, Entity, TestAppContext, VisualTestContext, Window, WindowHandle, px, size,
};

struct Opened {
    port: FakePort,
    model: Entity<AppModel>,
    window: WindowHandle<Root>,
}

fn open_with(
    port: Rc<dyn RuntimePort>,
    cx: &mut TestAppContext,
) -> (Entity<AppModel>, WindowHandle<Root>) {
    cx.update(gpui_kit::init);
    cx.update(|cx| cx.set_global(I18n(Lang::En)));
    let model =
        cx.new(|_| AppModel::new(port, Config::defaults()).with_device_id("R3MZ8KPT".into()));
    let view_model = model.clone();
    let window = cx.open_window(
        size(px(760.), px(720.)),
        |window: &mut Window, cx: &mut Context<Root>| {
            let view = cx.new(|cx| MainWindow::new(view_model, window, cx));
            Root::new(view, window, cx)
        },
    );
    (model, window)
}

fn open(cx: &mut TestAppContext) -> Opened {
    let port = FakePort::default();
    let (model, window) = open_with(Rc::new(port.clone()), cx);
    Opened {
        port,
        model,
        window,
    }
}

fn peer(id: &str, busy: bool) -> PeerView {
    PeerView {
        id: id.into(),
        name: format!("peer {id}"),
        os: "linux".into(),
        addr: "192.168.1.30:54546".parse::<SocketAddr>().unwrap(),
        busy,
        compatible: true,
    }
}

fn apply(model: &Entity<AppModel>, ev: RuntimeEvent, cx: &mut TestAppContext) {
    model.update(cx, |m, cx| m.apply(ev, &mut Vec::new(), cx));
    cx.run_until_parked();
}

#[gpui_kit::test]
fn toggle_receive_sends_command(cx: &mut TestAppContext) {
    let o = open(cx);
    cx.update_window(o.window.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find("receive").checked(), Some(false));
        window.click("receive", cx);
    })
    .unwrap();
    assert_eq!(o.port.sent(), vec![RuntimeCommand::SetReceiving(true)]);

    // The switch follows the runtime, not the click.
    apply(
        &o.model,
        RuntimeEvent::Receiving {
            on: true,
            addr: Some("192.168.1.14:54546".parse().unwrap()),
        },
        cx,
    );
    cx.update_window(o.window.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find("receive").checked(), Some(true));
        assert!(window.find("receive-countdown").visible());
        assert!(window.find("copy-address").visible());
        window.click("receive", cx);
    })
    .unwrap();
    assert_eq!(
        o.port.sent(),
        vec![
            RuntimeCommand::SetReceiving(true),
            RuntimeCommand::SetReceiving(false)
        ]
    );
    cx.read(|cx| {
        let left = o.model.read(cx).receiving_left().expect("receiving");
        assert!(left <= RECEIVE_WINDOW && left > RECEIVE_WINDOW - Duration::from_secs(5));
    });
    apply(
        &o.model,
        RuntimeEvent::Receiving {
            on: false,
            addr: None,
        },
        cx,
    );
    cx.read(|cx| assert_eq!(o.model.read(cx).receiving_left(), None));
}

#[gpui_kit::test]
fn clicking_row_selects_peer(cx: &mut TestAppContext) {
    let o = open(cx);
    apply(
        &o.model,
        RuntimeEvent::Peers(vec![peer("AAAA1111", false), peer("BBBB2222", true)]),
        cx,
    );
    cx.update_window(o.window.into(), |_, window, cx| {
        window.render_frame(cx);
        // A busy device cannot be selected.
        window.click("device-BBBB2222".to_string(), cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.read(|cx| assert_eq!(o.model.read(cx).selected(), None));

    cx.update_window(o.window.into(), |_, window, cx| {
        window.click("device-AAAA1111".to_string(), cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.read(|cx| {
        assert_eq!(o.model.read(cx).selected(), Some("AAAA1111"));
        assert!(o.model.read(cx).can_connect());
    });
}

#[gpui_kit::test]
fn typing_address_enables_connect(cx: &mut TestAppContext) {
    let o = open(cx);
    cx.update_window(o.window.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find("connect").disabled(), Some(true));
        window.click("address", cx);
        window.input("10.8.0", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(o.window.into(), |_, window, cx| {
        window.render_frame(cx);
        // A partial address is a host name, so this is still valid.
        assert!(window.try_find("address-error").is_none());
        window.input(":0", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(o.window.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find("address-error").visible());
        assert_eq!(window.find("connect").disabled(), Some(true));
        window.press("backspace", cx);
        window.press("backspace", cx);
        window.input(".5", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.read(|cx| {
        assert_eq!(o.model.read(cx).address_input(), "10.8.0.5");
        assert!(o.model.read(cx).can_connect());
    });
    cx.update_window(o.window.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("address-error").is_none());
        assert_eq!(window.find("connect").disabled(), None);
    })
    .unwrap();
}

#[gpui_kit::test]
fn connect_click_sends_connect(cx: &mut TestAppContext) {
    let o = open(cx);
    apply(
        &o.model,
        RuntimeEvent::Peers(vec![peer("AAAA1111", false)]),
        cx,
    );
    cx.update_window(o.window.into(), |_, window, cx| {
        window.render_frame(cx);
        // Disabled: nothing is sent.
        window.click("connect", cx);
        window.click("device-AAAA1111".to_string(), cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert!(o.port.sent().is_empty());
    o.model
        .update(cx, |m, cx| m.set_mode(Mode::FileTransfer, cx));
    cx.run_until_parked();
    cx.update_window(o.window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("connect", cx);
    })
    .unwrap();
    assert_eq!(
        o.port.sent(),
        vec![RuntimeCommand::Connect {
            target: Target::Peer("AAAA1111".into()),
            mode: Mode::FileTransfer,
        }]
    );
}

#[gpui_kit::test]
fn empty_state_when_no_peers(cx: &mut TestAppContext) {
    let o = open(cx);
    cx.update_window(o.window.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find("no-devices").visible());
    })
    .unwrap();
    apply(
        &o.model,
        RuntimeEvent::Peers(vec![peer("AAAA1111", false)]),
        cx,
    );
    cx.update_window(o.window.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("no-devices").is_none());
        assert!(window.find("device-AAAA1111".to_string()).visible());
    })
    .unwrap();
}

#[gpui_kit::test]
fn offline_disables_receive_and_connect(cx: &mut TestAppContext) {
    let (model, window) = open_with(Rc::new(Offline), cx);
    model.update(cx, |m, cx| m.set_address("10.0.0.2".into(), cx));
    cx.run_until_parked();
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find("offline").visible());
        assert_eq!(window.find("receive").disabled(), Some(true));
        assert_eq!(window.find("connect").disabled(), Some(true));
    })
    .unwrap();
    cx.read(|cx| assert!(!model.read(cx).can_connect()));
}

#[gpui_kit::test]
fn closing_main_window_is_allowed(cx: &mut TestAppContext) {
    let o = open(cx);
    // The handler quits the app; the test platform's quit does nothing, so
    // only the close itself is observable here.
    let mut visual = VisualTestContext::from_window(o.window.into(), cx);
    assert!(visual.simulate_close());
}

//! App model flows: runtime events in, commands and window intents out.

#[path = "support/fake_port.rs"]
mod fake_port;

use std::cell::{Cell, RefCell};
use std::net::SocketAddr;
use std::rc::Rc;
use std::sync::Arc;

use controlify_app::config::Config;
use controlify_app::runtime::{
    Failure, FileUpdate, PeerView, Requester, RuntimeCommand, RuntimeEvent, Target,
};
use controlify_app::text::{I18n, Lang};
use controlify_app::ui::WindowManager;
use controlify_app::ui::model::{AppModel, Overlay, RuntimePort, SessionView, WindowIntent};
use controlify_app::ui::theme;
use controlify_net::msg::Mode;
use controlify_platform::jpeg::Bgra;
use fake_port::FakePort;
use gpui_kit::{AppContext, Entity, ImageId, TestAppContext, VisualTestContext};

fn setup(
    cx: &mut TestAppContext,
    permissions_granted: fn() -> bool,
) -> (FakePort, Entity<AppModel>) {
    cx.update(gpui_kit::init);
    cx.update(theme::apply);
    cx.update(|cx| cx.set_global(I18n(Lang::En)));
    let port = FakePort::default();
    let shared: Rc<dyn RuntimePort> = Rc::new(port.clone());
    let model = cx.new(|cx| {
        AppModel::new(shared, Config::defaults(), cx).with_permission_check(permissions_granted)
    });
    (port, model)
}

fn apply(model: &Entity<AppModel>, ev: RuntimeEvent, cx: &mut TestAppContext) -> Vec<WindowIntent> {
    model.update(cx, |m, cx| {
        let mut intents = Vec::new();
        m.apply(ev, &mut intents, cx);
        intents
    })
}

fn requester() -> Requester {
    Requester {
        id: "ABCD1234".into(),
        name: "Ada's Mac".into(),
        os: "macos".into(),
        ip: Some("192.168.1.20".parse().unwrap()),
    }
}

fn incoming(mode: Mode) -> RuntimeEvent {
    RuntimeEvent::Incoming {
        request: 7,
        from: requester(),
        mode,
        sas: "123456".into(),
    }
}

fn started(mode: Mode, initiator: bool) -> RuntimeEvent {
    RuntimeEvent::SessionStarted {
        mode,
        initiator,
        peer: requester(),
    }
}

fn peer(id: &str, compatible: bool, busy: bool) -> PeerView {
    PeerView {
        id: id.into(),
        name: format!("peer {id}"),
        os: "linux".into(),
        addr: "192.168.1.30:54546".parse::<SocketAddr>().unwrap(),
        busy,
        compatible,
    }
}

fn frame(shade: u8) -> Bgra {
    Bgra {
        width: 2,
        height: 2,
        pixels: vec![shade; 16],
    }
}

#[gpui_kit::test]
fn incoming_then_accept_opens_notifier(cx: &mut TestAppContext) {
    let (port, model) = setup(cx, || true);
    let intents = apply(&model, incoming(Mode::RemoteControl), cx);
    // Permissions granted: only the attention request (dock bounce or
    // taskbar flash; no focus change).
    assert_eq!(intents, vec![WindowIntent::RequestAttention]);
    cx.read(|cx| {
        assert!(matches!(
            model.read(cx).overlay(),
            Overlay::Incoming { request: 7, .. }
        ));
    });

    model.update(cx, |m, cx| m.answer(true, cx));
    assert_eq!(
        port.sent(),
        vec![RuntimeCommand::Answer {
            request: 7,
            accept: true
        }]
    );
    cx.read(|cx| assert_eq!(model.read(cx).overlay(), &Overlay::None));

    let intents = apply(&model, started(Mode::RemoteControl, false), cx);
    assert_eq!(
        intents,
        vec![WindowIntent::OpenNotifier(Mode::RemoteControl)]
    );
    cx.read(|cx| {
        let session = model.read(cx).session().expect("session");
        assert_eq!(session.view(), SessionView::Controlled);
        assert_eq!(session.peer(), &requester());
    });
}

#[gpui_kit::test]
fn incoming_control_without_permissions_opens_guide(cx: &mut TestAppContext) {
    let (_, model) = setup(cx, || false);
    let intents = apply(&model, incoming(Mode::RemoteControl), cx);
    if cfg!(target_os = "macos") {
        assert_eq!(
            intents,
            vec![
                WindowIntent::OpenPermissions,
                WindowIntent::RequestAttention
            ]
        );
    } else {
        assert_eq!(intents, vec![WindowIntent::RequestAttention]);
    }
    // File transfer needs no permission.
    let intents = apply(&model, incoming(Mode::FileTransfer), cx);
    assert_eq!(intents, vec![WindowIntent::RequestAttention]);
}

#[gpui_kit::test]
fn incoming_then_decline_sends_answer_false(cx: &mut TestAppContext) {
    let (port, model) = setup(cx, || true);
    apply(&model, incoming(Mode::FileTransfer), cx);
    model.update(cx, |m, cx| m.answer(false, cx));
    assert_eq!(
        port.sent(),
        vec![RuntimeCommand::Answer {
            request: 7,
            accept: false
        }]
    );
    cx.read(|cx| assert_eq!(model.read(cx).overlay(), &Overlay::None));
    // No dialog left: a second answer sends nothing.
    model.update(cx, |m, cx| m.answer(true, cx));
    assert_eq!(port.sent().len(), 1);
}

#[gpui_kit::test]
fn incoming_cancelled_clears_overlay(cx: &mut TestAppContext) {
    let (port, model) = setup(cx, || true);
    apply(&model, incoming(Mode::RemoteControl), cx);
    let intents = apply(&model, RuntimeEvent::IncomingCancelled, cx);
    assert!(intents.is_empty());
    cx.read(|cx| assert_eq!(model.read(cx).overlay(), &Overlay::None));
    assert!(port.sent().is_empty());
}

#[gpui_kit::test]
fn waiting_then_declined_shows_result(cx: &mut TestAppContext) {
    let (port, model) = setup(cx, || true);
    apply(
        &model,
        RuntimeEvent::Peers(vec![peer("P1", true, false)]),
        cx,
    );
    model.update(cx, |m, cx| {
        m.select_peer("P1".into(), cx);
        m.set_mode(Mode::FileTransfer, cx);
        m.connect(cx);
    });
    assert_eq!(
        port.sent(),
        vec![RuntimeCommand::Connect {
            target: Target::Peer("P1".into()),
            mode: Mode::FileTransfer
        }]
    );
    apply(
        &model,
        RuntimeEvent::Waiting {
            name: "peer P1".into(),
            mode: Mode::FileTransfer,
            sas: "654321".into(),
        },
        cx,
    );
    cx.read(|cx| assert!(matches!(model.read(cx).overlay(), Overlay::Waiting { .. })));
    // A request is in flight: no second one.
    cx.read(|cx| assert!(!model.read(cx).can_connect()));

    apply(
        &model,
        RuntimeEvent::RequestFailed {
            name: "peer P1".into(),
            failure: Failure::Declined,
        },
        cx,
    );
    cx.read(|cx| {
        assert_eq!(
            model.read(cx).overlay(),
            &Overlay::Result {
                name: "peer P1".into(),
                failure: Failure::Declined
            }
        );
    });
    model.update(cx, |m, cx| m.dismiss_result(cx));
    cx.read(|cx| assert_eq!(model.read(cx).overlay(), &Overlay::None));
    assert_eq!(port.sent().len(), 1);
}

#[gpui_kit::test]
fn cancel_outgoing_sends_cancel_and_clears_overlay(cx: &mut TestAppContext) {
    let (port, model) = setup(cx, || true);
    apply(
        &model,
        RuntimeEvent::Waiting {
            name: "host".into(),
            mode: Mode::RemoteControl,
            sas: "111111".into(),
        },
        cx,
    );
    model.update(cx, |m, cx| m.cancel_outgoing(cx));
    assert_eq!(port.sent(), vec![RuntimeCommand::CancelOutgoing]);
    cx.read(|cx| assert_eq!(model.read(cx).overlay(), &Overlay::None));
}

#[gpui_kit::test]
fn address_typing_clears_selection(cx: &mut TestAppContext) {
    let (port, model) = setup(cx, || true);
    apply(
        &model,
        RuntimeEvent::Peers(vec![peer("P1", true, false)]),
        cx,
    );
    model.update(cx, |m, cx| m.select_peer("P1".into(), cx));
    model.update(cx, |m, cx| m.set_address("10.0.0.5:9000".into(), cx));
    cx.read(|cx| {
        let m = model.read(cx);
        assert_eq!(m.selected(), None);
        assert!(m.can_connect());
    });

    // Selecting a peer clears the address; an emptied input keeps the selection.
    model.update(cx, |m, cx| {
        m.select_peer("P1".into(), cx);
        m.set_address(String::new(), cx);
    });
    cx.read(|cx| {
        let m = model.read(cx);
        assert_eq!(m.selected(), Some("P1"));
        assert_eq!(m.address_input(), "");
    });

    model.update(cx, |m, cx| {
        m.set_address("10.0.0.5:9000".into(), cx);
        m.connect(cx);
    });
    assert_eq!(
        port.sent(),
        vec![RuntimeCommand::Connect {
            target: Target::Address("10.0.0.5:9000".into()),
            mode: Mode::RemoteControl
        }]
    );

    model.update(cx, |m, cx| m.set_address("10.0.0.5:0".into(), cx));
    cx.read(|cx| assert!(!model.read(cx).can_connect()));
}

#[gpui_kit::test]
fn connect_disabled_for_incompatible_peer(cx: &mut TestAppContext) {
    let (port, model) = setup(cx, || true);
    apply(
        &model,
        RuntimeEvent::Peers(vec![
            peer("OLD", false, false),
            peer("BUSY", true, true),
            peer("OK", true, false),
        ]),
        cx,
    );
    for id in ["OLD", "BUSY", "GONE"] {
        model.update(cx, |m, cx| {
            m.select_peer(id.into(), cx);
            assert!(!m.can_connect(), "{id}");
            m.connect(cx);
        });
    }
    assert!(port.sent().is_empty());
    model.update(cx, |m, cx| m.select_peer("OK".into(), cx));
    cx.read(|cx| assert!(model.read(cx).can_connect()));
}

#[gpui_kit::test]
fn file_session_opens_files_on_both_sides_and_notifier_on_target(cx: &mut TestAppContext) {
    let (_, requester_side) = setup(cx, || true);
    let intents = apply(&requester_side, started(Mode::FileTransfer, true), cx);
    assert_eq!(intents, vec![WindowIntent::OpenFiles]);

    let (_, target_side) = setup(cx, || true);
    let intents = apply(&target_side, started(Mode::FileTransfer, false), cx);
    assert_eq!(
        intents,
        vec![
            WindowIntent::OpenFiles,
            WindowIntent::OpenNotifier(Mode::FileTransfer)
        ]
    );
    cx.read(|cx| {
        assert_eq!(
            target_side.read(cx).session().map(|s| s.view()),
            Some(SessionView::Files)
        );
    });

    let (_, viewer) = setup(cx, || true);
    let intents = apply(&viewer, started(Mode::RemoteControl, true), cx);
    assert_eq!(intents, vec![WindowIntent::OpenViewer]);
}

#[gpui_kit::test]
fn session_end_closes_windows(cx: &mut TestAppContext) {
    let (port, model) = setup(cx, || true);
    apply(&model, started(Mode::FileTransfer, true), cx);
    apply(
        &model,
        RuntimeEvent::File(controlify_app::runtime::FileUpdate::Queued {
            id: 1,
            name: "a.txt".into(),
            size: 10,
            outgoing: true,
        }),
        cx,
    );
    apply(&model, RuntimeEvent::ClipboardActive(true), cx);
    let intents = apply(&model, RuntimeEvent::SessionEnded { by_peer: true }, cx);
    assert_eq!(intents, vec![WindowIntent::CloseSessionWindows]);
    cx.read(|cx| {
        let m = model.read(cx);
        assert!(m.session().is_none());
        assert!(m.files().is_empty());
        assert!(!m.clipboard_active());
    });
    // No session: ending it again sends nothing.
    model.update(cx, |m, cx| m.end_session(cx));
    assert!(port.sent().is_empty());
}

#[gpui_kit::test]
fn file_updates_for_unknown_ids_are_ignored(cx: &mut TestAppContext) {
    use controlify_app::runtime::FileUpdate;
    let (_, model) = setup(cx, || true);
    apply(&model, started(Mode::FileTransfer, true), cx);
    // A refused offer: Cancelled without Queued.
    apply(
        &model,
        RuntimeEvent::File(FileUpdate::Cancelled { id: 9 }),
        cx,
    );
    apply(
        &model,
        RuntimeEvent::File(FileUpdate::Queued {
            id: 1,
            name: "a.txt".into(),
            size: 10,
            outgoing: true,
        }),
        cx,
    );
    apply(
        &model,
        RuntimeEvent::File(FileUpdate::Progress { id: 1, done: 4 }),
        cx,
    );
    apply(
        &model,
        RuntimeEvent::File(FileUpdate::Progress { id: 2, done: 4 }),
        cx,
    );
    cx.read(|cx| {
        let files = model.read(cx).files();
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].id(), 1);
        assert_eq!(files[0].done(), 4);
    });
}

#[gpui_kit::test]
fn frame_ready_keeps_one_image(cx: &mut TestAppContext) {
    let (port, model) = setup(cx, || true);
    port.frames.borrow_mut().extend([frame(1), frame(2)]);
    apply(&model, RuntimeEvent::FrameReady, cx);
    let first = cx.read(|cx| {
        model
            .read(cx)
            .frame_slot()
            .read(cx)
            .frame()
            .cloned()
            .expect("first frame")
    });
    apply(&model, RuntimeEvent::FrameReady, cx);
    let second = cx.read(|cx| {
        model
            .read(cx)
            .frame_slot()
            .read(cx)
            .frame()
            .cloned()
            .expect("second frame")
    });
    assert!(!Arc::ptr_eq(&first, &second));
    assert_eq!(
        Arc::strong_count(&first),
        1,
        "model let go of the old frame"
    );
    assert_eq!(Arc::strong_count(&second), 2, "model holds exactly one");
    drop(first);
    // An empty slot keeps the current frame.
    apply(&model, RuntimeEvent::FrameReady, cx);
    cx.read(|cx| {
        assert!(Arc::ptr_eq(
            model.read(cx).frame_slot().read(cx).frame().unwrap(),
            &second
        ))
    });
}

#[gpui_kit::test]
fn replaced_and_ended_frames_leave_the_atlas(cx: &mut TestAppContext) {
    let (port, model) = setup(cx, || true);
    let dropped: Rc<RefCell<Vec<ImageId>>> = Rc::default();
    let log = dropped.clone();
    let slot = cx.read(|cx| model.read(cx).frame_slot());
    slot.update(cx, |s, _| {
        s.set_image_drop(Box::new(move |image, _| log.borrow_mut().push(image.id)));
    });
    port.frames.borrow_mut().extend([frame(1), frame(2)]);
    apply(&model, RuntimeEvent::FrameReady, cx);
    let first = cx.read(|cx| model.read(cx).frame_slot().read(cx).frame().unwrap().id);
    assert!(dropped.borrow().is_empty());
    apply(&model, RuntimeEvent::FrameReady, cx);
    let second = cx.read(|cx| model.read(cx).frame_slot().read(cx).frame().unwrap().id);
    assert_eq!(*dropped.borrow(), vec![first]);
    apply(&model, RuntimeEvent::SessionEnded { by_peer: true }, cx);
    assert_eq!(*dropped.borrow(), vec![first, second]);
}

#[gpui_kit::test]
fn frame_ready_notifies_only_the_frame_slot(cx: &mut TestAppContext) {
    let (port, model) = setup(cx, || true);
    let slot = cx.read(|cx| model.read(cx).frame_slot());
    let model_calls = Rc::new(Cell::new(0));
    let slot_calls = Rc::new(Cell::new(0));
    cx.update(|cx| {
        let calls = model_calls.clone();
        cx.observe(&model, move |_, _| calls.set(calls.get() + 1))
            .detach();
        let calls = slot_calls.clone();
        cx.observe(&slot, move |_, _| calls.set(calls.get() + 1))
            .detach();
    });
    port.frames.borrow_mut().push_back(frame(1));
    apply(&model, RuntimeEvent::FrameReady, cx);
    cx.run_until_parked();
    assert_eq!(
        model_calls.get(),
        0,
        "a frame must not redraw model observers"
    );
    assert_eq!(slot_calls.get(), 1);
}

#[gpui_kit::test]
fn closing_a_session_window_ends_the_session(cx: &mut TestAppContext) {
    let (port, model) = setup(cx, || true);
    let intents = apply(&model, started(Mode::RemoteControl, true), cx);
    cx.update(|cx| WindowManager::execute(intents, &model, cx));
    cx.run_until_parked();
    let windows = cx.windows();
    assert_eq!(windows.len(), 1);

    assert!(VisualTestContext::from_window(windows[0], cx).simulate_close());
    assert_eq!(port.sent(), vec![RuntimeCommand::EndSession]);

    let intents = apply(&model, RuntimeEvent::SessionEnded { by_peer: false }, cx);
    cx.update(|cx| WindowManager::execute(intents, &model, cx));
    cx.run_until_parked();
    assert!(cx.windows().is_empty());
    // Exactly once: closing the windows does not end the session again.
    assert_eq!(port.sent().len(), 1);
}

#[gpui_kit::test]
fn window_opened_after_session_end_closes_itself(cx: &mut TestAppContext) {
    let (_, model) = setup(cx, || true);
    let intents = apply(&model, started(Mode::FileTransfer, false), cx);
    cx.update(|cx| WindowManager::execute(intents, &model, cx));
    // The session ends before the windows finish opening.
    let intents = apply(&model, RuntimeEvent::SessionEnded { by_peer: true }, cx);
    cx.update(|cx| WindowManager::execute(intents, &model, cx));
    cx.run_until_parked();
    assert!(cx.windows().is_empty());
}

#[gpui_kit::test]
fn settings_window_opens_once(cx: &mut TestAppContext) {
    let (_, model) = setup(cx, || true);
    cx.update(|cx| WindowManager::execute(vec![WindowIntent::OpenSettings], &model, cx));
    cx.run_until_parked();
    cx.update(|cx| WindowManager::execute(vec![WindowIntent::OpenSettings], &model, cx));
    cx.run_until_parked();
    assert_eq!(cx.windows().len(), 1);
}

fn confirm_code(request: u64) -> RuntimeEvent {
    RuntimeEvent::ConfirmCode {
        request,
        name: "Mac Studio".into(),
        mode: Mode::RemoteControl,
        sas: "482913".into(),
    }
}

#[gpui_kit::test]
fn accepted_request_asks_to_check_the_code(cx: &mut TestAppContext) {
    let (port, model) = setup(cx, || true);
    apply(&model, confirm_code(3), cx);
    cx.read(|cx| {
        assert_eq!(
            model.read(cx).overlay(),
            &Overlay::Confirming {
                request: 3,
                name: "Mac Studio".into(),
                mode: Mode::RemoteControl,
                sas: "482913".into(),
            }
        );
        assert!(!model.read(cx).can_connect());
    });
    model.update(cx, |m, cx| m.confirm_code(true, cx));
    assert_eq!(
        port.sent(),
        vec![RuntimeCommand::ConfirmCode {
            request: 3,
            accept: true
        }]
    );
    cx.read(|cx| assert_eq!(model.read(cx).overlay(), &Overlay::None));
}

#[gpui_kit::test]
fn code_check_cancel_and_timeout_clear_the_dialog(cx: &mut TestAppContext) {
    let (port, model) = setup(cx, || true);
    apply(&model, confirm_code(3), cx);
    model.update(cx, |m, cx| m.confirm_code(false, cx));
    assert_eq!(
        port.sent(),
        vec![RuntimeCommand::ConfirmCode {
            request: 3,
            accept: false
        }]
    );
    cx.read(|cx| assert_eq!(model.read(cx).overlay(), &Overlay::None));

    apply(&model, confirm_code(4), cx);
    apply(&model, RuntimeEvent::ConfirmCancelled, cx);
    cx.read(|cx| assert_eq!(model.read(cx).overlay(), &Overlay::None));
    // A late cancel leaves a newer dialog alone.
    apply(&model, incoming(Mode::FileTransfer), cx);
    apply(&model, RuntimeEvent::ConfirmCancelled, cx);
    cx.read(|cx| assert!(matches!(model.read(cx).overlay(), Overlay::Incoming { .. })));
}

#[gpui_kit::test]
fn connect_shows_connecting_until_the_runtime_answers(cx: &mut TestAppContext) {
    let (port, model) = setup(cx, || true);
    apply(
        &model,
        RuntimeEvent::Peers(vec![peer("P1", true, false)]),
        cx,
    );
    model.update(cx, |m, cx| {
        m.select_peer("P1".into(), cx);
        m.connect(cx);
    });
    cx.read(|cx| {
        assert_eq!(
            model.read(cx).overlay(),
            &Overlay::Connecting {
                name: "peer P1".into()
            }
        );
        assert!(!model.read(cx).can_connect());
    });
    // A second click sends nothing (no false Busy).
    model.update(cx, |m, cx| m.connect(cx));
    assert_eq!(port.sent().len(), 1);

    apply(
        &model,
        RuntimeEvent::RequestFailed {
            name: "peer P1".into(),
            failure: Failure::Busy,
        },
        cx,
    );
    cx.read(|cx| assert!(matches!(model.read(cx).overlay(), Overlay::Result { .. })));

    model.update(cx, |m, cx| {
        m.dismiss_result(cx);
        m.set_address("10.0.0.5:9000".into(), cx);
        m.connect(cx);
    });
    cx.read(|cx| {
        assert_eq!(
            model.read(cx).overlay(),
            &Overlay::Connecting {
                name: "10.0.0.5:9000".into()
            }
        )
    });
    model.update(cx, |m, cx| m.cancel_outgoing(cx));
    assert_eq!(port.sent().last(), Some(&RuntimeCommand::CancelOutgoing));
    cx.read(|cx| assert_eq!(model.read(cx).overlay(), &Overlay::None));
}

fn saved_file(model: &Entity<AppModel>, id: u32, cx: &mut TestAppContext) {
    let file = |update| RuntimeEvent::File(update);
    apply(
        model,
        file(FileUpdate::Queued {
            id,
            name: format!("f{id}"),
            size: 1,
            outgoing: false,
        }),
        cx,
    );
    apply(
        model,
        file(FileUpdate::Saved {
            id,
            path: format!("/tmp/f{id}").into(),
        }),
        cx,
    );
}

#[gpui_kit::test]
fn session_ended_by_the_peer_leaves_a_notice(cx: &mut TestAppContext) {
    let (_, model) = setup(cx, || true);
    apply(&model, started(Mode::FileTransfer, false), cx);
    saved_file(&model, 2, cx);
    saved_file(&model, 4, cx);
    apply(
        &model,
        RuntimeEvent::File(FileUpdate::Cancelled { id: 6 }),
        cx,
    );
    apply(&model, RuntimeEvent::SessionEnded { by_peer: true }, cx);
    let notice = model
        .update(cx, |m, _| m.take_end_notice())
        .expect("a notice");
    assert_eq!(notice.name(), "Ada's Mac");
    assert_eq!(notice.saved(), 2);
    // Shown once.
    assert_eq!(model.update(cx, |m, _| m.take_end_notice()), None);
}

#[gpui_kit::test]
fn session_ended_here_leaves_no_notice(cx: &mut TestAppContext) {
    let (_, model) = setup(cx, || true);
    apply(&model, started(Mode::FileTransfer, true), cx);
    saved_file(&model, 2, cx);
    apply(&model, RuntimeEvent::SessionEnded { by_peer: false }, cx);
    assert_eq!(model.update(cx, |m, _| m.take_end_notice()), None);
}

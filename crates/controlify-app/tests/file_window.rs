//! File transfer window flows in a headless Root window.

#[path = "support/fake_port.rs"]
mod fake_port;

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use controlify_app::config::Config;
use controlify_app::runtime::{FileUpdate, Requester, RuntimeCommand, RuntimeEvent};
use controlify_app::text::{I18n, Lang};
use controlify_app::ui::file_window::FileWindow;
use controlify_app::ui::model::AppModel;
use controlify_app::ui::theme;
use controlify_net::msg::Mode;
use fake_port::FakePort;
use gpui_kit::base::Root;
use gpui_kit::component::WindowExt as _;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    AppContext, Context, Entity, ExternalPaths, FileDropEvent, InputEvent as _, TestAppContext,
    Window, WindowHandle, px, size,
};

struct Opened {
    port: FakePort,
    model: Entity<AppModel>,
    window: WindowHandle<Root>,
    revealed: Rc<RefCell<Vec<PathBuf>>>,
}

fn apply(o: &Opened, update: FileUpdate, cx: &mut TestAppContext) {
    o.model.update(cx, |m, cx| {
        m.apply(RuntimeEvent::File(update), &mut Vec::new(), cx)
    });
    cx.run_until_parked();
}

fn queued(id: u32, size: u64, outgoing: bool) -> FileUpdate {
    FileUpdate::Queued {
        id,
        name: format!("file-{id}.bin"),
        size,
        outgoing,
    }
}

/// A file window for an active file session this side started.
fn open(cx: &mut TestAppContext) -> Opened {
    cx.update(gpui_kit::init);
    cx.update(theme::apply);
    cx.update(|cx| cx.set_global(I18n(Lang::En)));
    let port = FakePort::default();
    let revealed = Rc::new(RefCell::new(Vec::new()));
    let seen = revealed.clone();
    let model = cx.new(|cx| {
        AppModel::new(Rc::new(port.clone()), Config::defaults(), cx)
            .with_reveal(move |path, _| seen.borrow_mut().push(path.to_owned()))
    });
    model.update(cx, |m, cx| {
        m.apply(
            RuntimeEvent::SessionStarted {
                mode: Mode::FileTransfer,
                initiator: true,
                peer: Requester {
                    id: "K7F29QX4".into(),
                    name: "Mac Studio".into(),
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
        size(px(1000.), px(700.)),
        move |window: &mut Window, cx: &mut Context<Root>| {
            let view = cx.new(|cx| FileWindow::new(view_model, window, cx));
            Root::new(view, window, cx)
        },
    );
    cx.run_until_parked();
    port.commands.borrow_mut().clear();
    Opened {
        port,
        model,
        window,
        revealed,
    }
}

#[gpui_kit::test]
fn drop_sends_files_and_skips_folders(cx: &mut TestAppContext) {
    let o = open(cx);
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("report.pdf");
    std::fs::write(&file, b"pdf").unwrap();
    let folder = dir.path().join("photos");
    std::fs::create_dir(&folder).unwrap();
    let paths = vec![file.clone(), folder];
    cx.update_window(o.window.into(), |_, window, cx| {
        window.render_frame(cx);
        let position = window.find("drop-zone").bounds().center();
        window.dispatch_event(
            FileDropEvent::Entered {
                position,
                paths: ExternalPaths(paths.into()),
            }
            .to_platform_input(),
            cx,
        );
        window.dispatch_event(FileDropEvent::Submit { position }.to_platform_input(), cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert_eq!(o.port.sent(), vec![RuntimeCommand::SendFiles(vec![file])]);
    cx.update_window(o.window.into(), |_, window, cx| {
        assert_eq!(window.notifications(cx).len(), 1);
    })
    .unwrap();
}

#[gpui_kit::test]
fn cancel_button_cancels_file(cx: &mut TestAppContext) {
    let o = open(cx);
    apply(&o, queued(1, 1_000_000, true), cx);
    apply(&o, FileUpdate::Progress { id: 1, done: 10 }, cx);
    cx.update_window(o.window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("cancel-1", cx);
    })
    .unwrap();
    assert_eq!(o.port.sent(), vec![RuntimeCommand::CancelFile(1)]);
    // The row stays active until the runtime answers.
    cx.update_window(o.window.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find("cancel-1").visible());
    })
    .unwrap();
}

#[gpui_kit::test]
fn progress_updates_row(cx: &mut TestAppContext) {
    let o = open(cx);
    apply(&o, queued(2, 100_000_000, false), cx);
    apply(
        &o,
        FileUpdate::Progress {
            id: 2,
            done: 50_000_000,
        },
        cx,
    );
    cx.update_window(o.window.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find("status-2").label(), Some("50 MB of 100 MB"));
        assert!(window.find("progress-2").visible());
    })
    .unwrap();
}

#[gpui_kit::test]
fn saved_row_has_reveal_button(cx: &mut TestAppContext) {
    let o = open(cx);
    let saved = PathBuf::from("/tmp/Downloads/file-2.bin");
    apply(&o, queued(1, 3, true), cx);
    apply(&o, FileUpdate::Sent { id: 1 }, cx);
    apply(&o, queued(2, 3, false), cx);
    apply(
        &o,
        FileUpdate::Saved {
            id: 2,
            path: saved.clone(),
        },
        cx,
    );
    cx.update_window(o.window.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("reveal-1").is_none());
        // Both done states carry the check.
        assert!(window.find("done-1").visible());
        assert!(window.find("done-2").visible());
        assert_eq!(window.find("status-1").label(), Some("Sent · 3 B"));
        window.click("reveal-2", cx);
    })
    .unwrap();
    assert_eq!(*o.revealed.borrow(), vec![saved]);
}

#[gpui_kit::test]
fn rate_is_computed(cx: &mut TestAppContext) {
    let o = open(cx);
    apply(&o, queued(1, 1_000_000_000, true), cx);
    apply(&o, FileUpdate::Progress { id: 1, done: 0 }, cx);
    cx.executor().advance_clock(Duration::from_millis(500));
    apply(
        &o,
        FileUpdate::Progress {
            id: 1,
            done: 50_000_000,
        },
        cx,
    );
    cx.executor().advance_clock(Duration::from_millis(500));
    apply(
        &o,
        FileUpdate::Progress {
            id: 1,
            done: 100_000_000,
        },
        cx,
    );
    let now = cx.executor().now();
    assert_eq!(
        o.model.read_with(cx, |m, _| m.files()[0].rate(now)),
        Some(100_000_000)
    );
    cx.update_window(o.window.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(
            window.find("status-1").label(),
            Some("100 MB of 1.0 GB · 100 MB/s")
        );
    })
    .unwrap();
    // A stalled transfer shows no rate once its samples are older than 1 s.
    cx.executor().advance_clock(Duration::from_secs(2));
    cx.run_until_parked();
    cx.update_window(o.window.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find("status-1").label(), Some("100 MB of 1.0 GB"));
    })
    .unwrap();
}

#[gpui_kit::test]
fn many_files_scroll_inside_the_window(cx: &mut TestAppContext) {
    let o = open(cx);
    for id in 1..=30 {
        apply(&o, queued(id, 1_000, true), cx);
    }
    cx.update_window(o.window.into(), |_, window, cx| {
        window.render_frame(cx);
        let list = window.find("outgoing").bounds();
        assert!(
            list.bottom() <= px(700.),
            "list ends at {:?}",
            list.bottom()
        );
        // Rows keep their height and scroll instead of shrinking.
        let row = window.find("file-1").bounds();
        assert!(
            row.size.height >= px(48.),
            "row is {:?} tall",
            row.size.height
        );
    })
    .unwrap();
}

#[gpui_kit::test]
fn chosen_files_are_sent(cx: &mut TestAppContext) {
    let o = open(cx);
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("a.txt");
    std::fs::write(&file, b"a").unwrap();
    cx.update_window(o.window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("choose-files", cx);
    })
    .unwrap();
    cx.run_until_parked();
    let chosen = file.clone();
    cx.simulate_path_prompt_response(move |_| Some(vec![chosen]));
    cx.run_until_parked();
    assert_eq!(o.port.sent(), vec![RuntimeCommand::SendFiles(vec![file])]);
}

#[gpui_kit::test]
fn received_count_counts_saved_files(cx: &mut TestAppContext) {
    let o = open(cx);
    apply(&o, queued(2, 3, false), cx);
    apply(
        &o,
        FileUpdate::Saved {
            id: 2,
            path: PathBuf::from("/tmp/Downloads/file-2.bin"),
        },
        cx,
    );
    apply(&o, queued(4, 3, false), cx);
    apply(
        &o,
        FileUpdate::Failed {
            id: 4,
            error: "disk full".into(),
        },
        cx,
    );
    apply(&o, queued(6, 3, false), cx);
    cx.update_window(o.window.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find("received-count").label(), Some("1 file"));
    })
    .unwrap();
}

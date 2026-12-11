//! Settings window, first-run permissions guide and update notice, in
//! headless Root windows. Config writes go to a temp dir.

#[path = "support/fake_port.rs"]
mod fake_port;

use std::path::{Path, PathBuf};
use std::rc::Rc;

use controlify_app::config::Config;
use controlify_app::runtime::RuntimeCommand;
use controlify_app::text::{I18n, Lang};
use controlify_app::ui::main_window::MainWindow;
use controlify_app::ui::model::AppModel;
use controlify_app::ui::settings_window::SettingsWindow;
use controlify_app::ui::theme;
use controlify_app::update::self_updates;
use fake_port::FakePort;
use gpui_kit::base::Root;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AppContext, Context, Entity, TestAppContext, Window, WindowHandle, px, size};

struct Opened {
    port: FakePort,
    model: Entity<AppModel>,
    settings: WindowHandle<Root>,
    main: WindowHandle<Root>,
    path: PathBuf,
    _dir: tempfile::TempDir,
}

fn config() -> Config {
    Config {
        device_name: "Old".into(),
        lang: Lang::En,
        check_updates: true,
        quality: controlify_net::msg::Quality::Auto,
        permissions_guide_seen: false,
        last_update_check: None,
        latest_version: None,
        notified_version: None,
    }
}

#[cfg(target_os = "macos")]
fn model(
    port: &FakePort,
    path: &Path,
    edit: impl FnOnce(AppModel) -> AppModel,
    cx: &mut TestAppContext,
) -> Entity<AppModel> {
    model_with(config(), port, path, edit, cx)
}

fn model_with(
    config: Config,
    port: &FakePort,
    path: &Path,
    edit: impl FnOnce(AppModel) -> AppModel,
    cx: &mut TestAppContext,
) -> Entity<AppModel> {
    cx.update(gpui_kit::init);
    cx.update(theme::apply);
    cx.update(|cx| cx.set_global(I18n(Lang::En)));
    let port = Rc::new(port.clone());
    let path = path.to_path_buf();
    cx.new(|cx| edit(AppModel::new(port, config, cx).with_config_path(path)))
}

/// The main window and the settings window over one model.
fn open(edit: impl FnOnce(AppModel) -> AppModel, cx: &mut TestAppContext) -> Opened {
    open_with(config(), edit, cx)
}

fn open_with(
    config: Config,
    edit: impl FnOnce(AppModel) -> AppModel,
    cx: &mut TestAppContext,
) -> Opened {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.json");
    let port = FakePort::default();
    let model = model_with(config, &port, &path, edit, cx);
    let main_model = model.clone();
    let main = cx.open_window(
        size(px(760.), px(720.)),
        move |window: &mut Window, cx: &mut Context<Root>| {
            let view = cx.new(|cx| MainWindow::new(main_model, window, cx));
            Root::new(view, window, cx)
        },
    );
    let settings_model = model.clone();
    let settings = cx.open_window(
        size(px(640.), px(666.)),
        move |window: &mut Window, cx: &mut Context<Root>| {
            let view = cx.new(|cx| SettingsWindow::new(settings_model, window, cx));
            Root::new(view, window, cx)
        },
    );
    cx.run_until_parked();
    Opened {
        port,
        model,
        settings,
        main,
        path,
        _dir: dir,
    }
}

fn saved(path: &Path) -> Config {
    Config::load(path, || panic!("config was not saved"))
}

#[gpui_kit::test]
fn device_name_change_saves_and_sends(cx: &mut TestAppContext) {
    let o = open(|m| m, cx);
    cx.update_window(o.settings.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("device-name", cx);
        window.press("end", cx);
        for _ in 0.."Old".len() {
            window.press("backspace", cx);
        }
        window.input("  New Mac  ", cx);
    })
    .unwrap();
    cx.run_until_parked();
    // Typing alone restarts nothing.
    assert!(o.port.sent().is_empty());
    cx.update_window(o.settings.into(), |_, window, cx| window.press("enter", cx))
        .unwrap();
    cx.run_until_parked();
    assert_eq!(
        o.port.sent(),
        vec![RuntimeCommand::SetDeviceName("New Mac".into())]
    );
    assert_eq!(saved(&o.path).device_name, "New Mac");
    cx.read(|cx| assert_eq!(o.model.read(cx).config().device_name, "New Mac"));

    // An empty name is refused and the input shows the saved one again.
    cx.update_window(o.settings.into(), |_, window, cx| {
        for _ in 0.."New Mac".len() {
            window.press("backspace", cx);
        }
        window.input("   ", cx);
        window.press("enter", cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert_eq!(o.port.sent().len(), 1);
    cx.update_window(o.settings.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find("device-name").value(), Some("New Mac"));
    })
    .unwrap();
}

#[gpui_kit::test]
fn language_switch_rerenders_turkish(cx: &mut TestAppContext) {
    let o = open(|m| m, cx);
    cx.update_window(o.main.into(), |_, window, cx| {
        window.draw(cx).clear(cx);
        assert_eq!(window.find("settings").label(), Some("Settings"));
    })
    .unwrap();
    cx.update_window(o.settings.into(), |_, window, cx| {
        window.render_frame(cx);
        window.within("language").click("input", cx);
        window.press("down", cx);
        window.press("enter", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.read(|cx| assert_eq!(cx.global::<I18n>().0, Lang::Tr));
    assert_eq!(saved(&o.path).lang, Lang::Tr);
    // The other window redraws through the normal path, not `render_frame`.
    cx.update_window(o.main.into(), |_, window, cx| {
        window.draw(cx).clear(cx);
        assert_eq!(window.find("settings").label(), Some("Ayarlar"));
    })
    .unwrap();
    if self_updates() {
        cx.update_window(o.settings.into(), |_, window, cx| {
            window.draw(cx).clear(cx);
            assert_eq!(window.find("check-now").label(), Some("Şimdi denetle"));
        })
        .unwrap();
    }
}

#[gpui_kit::test]
fn update_switch_persists(cx: &mut TestAppContext) {
    // The Store updates the app there: no update UI or check.
    if !self_updates() {
        return;
    }
    let o = open(|m| m, cx);
    cx.update_window(o.settings.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find("check-updates").checked(), Some(true));
        window.click("check-updates", cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert!(!saved(&o.path).check_updates);
    cx.update_window(o.settings.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find("check-updates").checked(), Some(false));
    })
    .unwrap();
}

#[cfg(target_os = "macos")]
#[gpui_kit::test]
fn permissions_guide_shows_once_on_first_run(cx: &mut TestAppContext) {
    use controlify_app::ui::model::WindowIntent;

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.json");
    let port = FakePort::default();

    // Everything granted: no guide, and it stays unseen for later.
    let granted = model(&port, &path, |m| m.with_permission_check(|| true), cx);
    let intents = granted.update(cx, |m, _| m.first_run_intents());
    assert!(intents.is_empty());
    assert!(!cx.read(|cx| granted.read(cx).config().permissions_guide_seen));

    let missing = model(&port, &path, |m| m.with_permission_check(|| false), cx);
    let intents = missing.update(cx, |m, _| m.first_run_intents());
    assert_eq!(intents, vec![WindowIntent::OpenPermissions]);
    assert!(saved(&path).permissions_guide_seen);
    let again = missing.update(cx, |m, _| m.first_run_intents());
    assert!(again.is_empty());

    // The next start reads the saved flag.
    let next = Config::load(&path, Config::defaults);
    assert!(next.permissions_guide_seen);
}

#[gpui_kit::test]
fn newer_release_shows_notice_in_main_window(cx: &mut TestAppContext) {
    // The Store updates the app there: no update UI or check.
    if !self_updates() {
        return;
    }
    let o = open(|m| m.with_update_fetch(|| Ok("v99.0.0".into())), cx);
    o.model.update(cx, |m, cx| m.check_for_updates(cx));
    cx.run_until_parked();
    cx.read(|cx| assert_eq!(o.model.read(cx).update_available(), Some("99.0.0")));
    assert!(saved(&o.path).last_update_check.is_some());
    cx.update_window(o.main.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find("view-release").visible());
    })
    .unwrap();
    cx.update_window(o.settings.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find("version-available").visible());
    })
    .unwrap();
}

#[gpui_kit::test]
fn failed_or_current_check_shows_no_notice(cx: &mut TestAppContext) {
    let current = concat!("v", env!("CARGO_PKG_VERSION"));
    let o = open(move |m| m.with_update_fetch(move || Ok(current.into())), cx);
    o.model.update(cx, |m, cx| m.check_for_updates(cx));
    cx.run_until_parked();
    cx.read(|cx| assert_eq!(o.model.read(cx).update_available(), None));
    cx.update_window(o.main.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("view-release").is_none());
    })
    .unwrap();

    let o = open(|m| m.with_update_fetch(|| Err("offline".into())), cx);
    o.model.update(cx, |m, cx| m.check_for_updates(cx));
    cx.run_until_parked();
    assert!(!o.path.exists(), "a failed check is not recorded");
    cx.update_window(o.main.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("view-release").is_none());
    })
    .unwrap();
}

/// A newer version found by an earlier run, checked less than 24 h ago.
fn found_earlier(version: &str) -> Config {
    Config {
        last_update_check: Some(controlify_app::update::now_unix()),
        latest_version: Some(version.into()),
        ..config()
    }
}

#[gpui_kit::test]
fn saved_newer_version_shows_after_restart_without_fetch(cx: &mut TestAppContext) {
    // The Store updates the app there: no update UI or check.
    if !self_updates() {
        return;
    }
    let o = open_with(
        found_earlier("99.0.0"),
        |m| m.with_update_fetch(|| panic!("no check is due")),
        cx,
    );
    o.model.update(cx, |m, cx| m.startup_update_check(cx));
    cx.run_until_parked();
    cx.read(|cx| assert_eq!(o.model.read(cx).update_available(), Some("99.0.0")));
    cx.update_window(o.settings.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find("version-available").visible());
    })
    .unwrap();
    // The notice shows once per version, also across launches.
    cx.update_window(o.main.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find("view-release").visible());
    })
    .unwrap();
    let saved = saved(&o.path);
    assert_eq!(saved.notified_version.as_deref(), Some("99.0.0"));

    let again = open_with(
        saved,
        |m| m.with_update_fetch(|| panic!("no check is due")),
        cx,
    );
    cx.update_window(again.main.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("view-release").is_none());
    })
    .unwrap();
    cx.update_window(again.settings.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find("version-available").visible());
    })
    .unwrap();
}

#[gpui_kit::test]
fn saved_version_not_newer_is_ignored(cx: &mut TestAppContext) {
    let o = open_with(found_earlier(env!("CARGO_PKG_VERSION")), |m| m, cx);
    cx.read(|cx| assert_eq!(o.model.read(cx).update_available(), None));
    cx.update_window(o.settings.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("version-available").is_none());
    })
    .unwrap();
    cx.update_window(o.main.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("view-release").is_none());
    })
    .unwrap();
}

#[gpui_kit::test]
fn check_finding_nothing_newer_clears_the_saved_version(cx: &mut TestAppContext) {
    // The Store updates the app there: no update UI or check.
    if !self_updates() {
        return;
    }
    let current = concat!("v", env!("CARGO_PKG_VERSION"));
    let o = open_with(
        Config {
            last_update_check: None,
            ..found_earlier("99.0.0")
        },
        move |m| m.with_update_fetch(move || Ok(current.into())),
        cx,
    );
    o.model.update(cx, |m, cx| m.check_for_updates(cx));
    cx.run_until_parked();
    cx.read(|cx| assert_eq!(o.model.read(cx).update_available(), None));
    assert_eq!(saved(&o.path).latest_version, None);
}

#[gpui_kit::test]
fn update_check_follows_platform(cx: &mut TestAppContext) {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    let count = Arc::new(AtomicUsize::new(0));
    let seen = count.clone();
    let o = open(
        move |m| {
            m.with_update_fetch(move || {
                seen.fetch_add(1, Ordering::SeqCst);
                Ok("v99.0.0".into())
            })
        },
        cx,
    );
    o.model.update(cx, |m, cx| m.startup_update_check(cx));
    cx.run_until_parked();
    let expected = usize::from(self_updates());
    assert_eq!(count.load(Ordering::SeqCst), expected);
}

#[gpui_kit::test]
fn settings_hides_update_controls_where_the_store_updates(cx: &mut TestAppContext) {
    let o = open(|m| m, cx);
    cx.update_window(o.settings.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(window.try_find("check-now").is_some(), self_updates());
        assert_eq!(window.try_find("check-updates").is_some(), self_updates());
    })
    .unwrap();
}

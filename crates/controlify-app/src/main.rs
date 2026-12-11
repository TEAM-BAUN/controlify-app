#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::io;
use std::rc::Rc;

use controlify_app::config::{Config, clean_device_name, config_dir, downloads_dir};
use controlify_app::identity_store::{KeyringStore, load_identity};
use controlify_app::runtime::{PlatformHooks, RuntimeOptions, Timing};
use controlify_app::text::I18n;
use controlify_app::ui::WindowManager;
use controlify_app::ui::assets::{AppAssets, load_fonts};
use controlify_app::ui::bridge::{Offline, RuntimeBridge};
use controlify_app::ui::main_window::MainWindow;
use controlify_app::ui::model::{AppModel, RuntimePort};
use controlify_app::ui::theme;
use controlify_net::identity::device_id;
use gpui_kit::component::TitleBar;
use gpui_kit::prelude::*;
use gpui_kit::{App, Bounds, WeakEntity, WindowBounds, WindowOptions, px, size};

/// Returns the bridge and this machine's device ID.
fn start_runtime(
    config: &Config,
    model: WeakEntity<AppModel>,
    cx: &mut App,
) -> io::Result<(RuntimeBridge, String)> {
    let identity = load_identity(&KeyringStore::new(), &config_dir().join("identity.key"))?;
    let id = device_id(&identity.public());
    let opts = RuntimeOptions {
        identity,
        device_name: clean_device_name(&config.device_name)
            .unwrap_or_else(|| "Controlify".to_owned()),
        downloads: downloads_dir(),
        discovery: true,
        platform: PlatformHooks::real(),
        timing: Timing::default(),
        quality: config.quality.clone(),
    };
    Ok((RuntimeBridge::start(opts, model, cx)?, id))
}

fn main() {
    if std::env::args().nth(1).as_deref() == Some("--version") {
        println!("Controlify {}", env!("CARGO_PKG_VERSION"));
        return;
    }
    // gpui-pre's embedded manifest sets DPI awareness first; this call is a fallback no-op.
    controlify_platform::monitor::enable_dpi_awareness();
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn")).init();
    let config_path = config_dir().join("config.json");
    let config = Config::load(&config_path, Config::defaults);
    gpui_kit::application()
        .with_assets(AppAssets)
        .run(move |cx: &mut App| {
            gpui_kit::init(cx);
            if let Err(err) = load_fonts(cx) {
                log::error!("bundled fonts not loaded: {err:#}");
            }
            theme::apply(cx);
            cx.set_global(I18n(config.lang));
            let model = cx.new(|cx| {
                let model = match start_runtime(&config, cx.weak_entity(), cx) {
                    Ok((bridge, id)) => {
                        AppModel::new(Rc::new(bridge), config, cx).with_device_id(id)
                    }
                    Err(err) => {
                        log::error!("runtime not started, running offline: {err}");
                        let port: Rc<dyn RuntimePort> = Rc::new(Offline);
                        AppModel::new(port, config, cx)
                    }
                };
                model.with_config_path(config_path)
            });
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                    None,
                    size(px(760.), px(720.)),
                    cx,
                ))),
                ..TitleBar::window_options()
            };
            let main_model = model.clone();
            gpui_kit::open_window(options, cx, move |window, cx| {
                cx.new(|cx| MainWindow::new(main_model, window, cx))
            })
            .detach_and_log_err(cx);
            // After the main window: the first-run guide opens over it, and an
            // update notice needs it.
            let intents = model.update(cx, |m, cx| {
                m.startup_update_check(cx);
                m.first_run_intents()
            });
            WindowManager::execute(intents, &model, cx);
        });
}

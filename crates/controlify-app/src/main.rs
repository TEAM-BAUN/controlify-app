use std::io;
use std::rc::Rc;

use controlify_app::config::{Config, clean_device_name, config_dir};
use controlify_app::identity_store::{KeyringStore, load_identity};
use controlify_app::runtime::{PlatformHooks, RuntimeOptions, Timing};
use controlify_app::text::I18n;
use controlify_app::ui::Placeholder;
use controlify_app::ui::assets::{AppAssets, load_fonts};
use controlify_app::ui::bridge::{Offline, RuntimeBridge};
use controlify_app::ui::model::{AppModel, RuntimePort};
use controlify_app::ui::theme;
use gpui_kit::prelude::*;
use gpui_kit::{
    App, Bounds, Entity, TitlebarOptions, WeakEntity, Window, WindowBounds, WindowOptions, px, size,
};

/// shortcut: stand-in until `MainWindow` lands (Plan 3, Task 13). It owns
/// the model, so the model lives as long as the main window.
struct MainPlaceholder {
    _model: Entity<AppModel>,
    label: Entity<Placeholder>,
}

impl Render for MainPlaceholder {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.label.clone()
    }
}

fn start_runtime(
    config: &Config,
    model: WeakEntity<AppModel>,
    cx: &mut App,
) -> io::Result<RuntimeBridge> {
    let identity = load_identity(&KeyringStore::new(), &config_dir().join("identity.key"))?;
    let downloads = dirs::download_dir()
        .or_else(|| dirs::home_dir().map(|home| home.join("Downloads")))
        .unwrap_or_default();
    let opts = RuntimeOptions {
        identity,
        device_name: clean_device_name(&config.device_name)
            .unwrap_or_else(|| "Controlify".to_owned()),
        downloads,
        discovery: true,
        platform: PlatformHooks::real(),
        timing: Timing::default(),
        quality: config.quality.clone(),
    };
    RuntimeBridge::start(opts, model, cx)
}

fn main() {
    controlify_platform::monitor::enable_dpi_awareness();
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn")).init();
    let config = Config::load(&config_dir().join("config.json"), Config::defaults);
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
                let port: Rc<dyn RuntimePort> = match start_runtime(&config, cx.weak_entity(), cx) {
                    Ok(bridge) => Rc::new(bridge),
                    Err(err) => {
                        log::error!("runtime not started, running offline: {err}");
                        Rc::new(Offline)
                    }
                };
                AppModel::new(port, config)
            });
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                    None,
                    size(px(760.), px(720.)),
                    cx,
                ))),
                titlebar: Some(TitlebarOptions {
                    title: Some("Controlify".into()),
                    ..Default::default()
                }),
                ..Default::default()
            };
            gpui_kit::open_window(options, cx, move |_, cx| {
                let label = cx.new(|_| Placeholder::new("Controlify 2.0"));
                cx.new(|_| MainPlaceholder {
                    _model: model,
                    label,
                })
            })
            .detach_and_log_err(cx);
        });
}

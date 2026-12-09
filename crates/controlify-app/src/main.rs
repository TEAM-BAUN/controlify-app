use controlify_app::ui::assets::{AppAssets, load_fonts};
use controlify_app::ui::theme;
use gpui_kit::component::ActiveTheme;
use gpui_kit::prelude::*;
use gpui_kit::{App, Bounds, TitlebarOptions, Window, WindowBounds, WindowOptions, div, px, size};

/// Stand-in until the main window lands (Plan 3, Task 13).
struct Placeholder;

impl Render for Placeholder {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(cx.theme().background)
            .text_color(cx.theme().muted_foreground)
            .font_family(theme::MONO_FONT)
            .child("Controlify 2.0")
    }
}

fn main() {
    controlify_platform::monitor::enable_dpi_awareness();
    gpui_kit::application()
        .with_assets(AppAssets)
        .run(|cx: &mut App| {
            gpui_kit::init(cx);
            if let Err(err) = load_fonts(cx) {
                eprintln!("bundled fonts not loaded: {err:#}");
            }
            theme::apply(cx);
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
            gpui_kit::open_window(options, cx, |_, cx| cx.new(|_| Placeholder))
                .detach_and_log_err(cx);
        });
}

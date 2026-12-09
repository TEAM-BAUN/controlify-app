//! Gate B (Plan 3, Task 2): can a small session notifier stay above other
//! apps' windows and still take clicks?
//!
//! `cargo run -p controlify-app --example notifier_spike`
//! Kind: `PopUp` everywhere. `Floating` failed on macOS: it is an NSPanel that
//! hides whenever the app deactivates. Wayland has no always-on-top and makes
//! `PopUp` a normal window; X11 makes it override-redirect.
//! Check by hand: focus Finder (or another full-size app) and see that the
//! window stays above it; click the switch and the button (the counter below
//! changes); drag the window by its title bar.

use controlify_app::ui::{
    assets::{AppAssets, load_fonts},
    theme,
};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{ActiveTheme, TitleBar, switch::Switch};
use gpui_kit::prelude::*;
use gpui_kit::{
    App, Bounds, SharedString, Window, WindowBounds, WindowKind, WindowOptions, div, px, size,
};

struct Notifier {
    view_only: bool,
    clicks: u32,
}

impl Render for Notifier {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let status = SharedString::from(format!(
            "view only: {}, button clicks: {}",
            self.view_only, self.clicks
        ));
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .child(TitleBar::new().child("Gate B: notifier"))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .p_4()
                    .child(
                        Switch::new("view-only")
                            .label("View only")
                            .checked(self.view_only)
                            .on_click(cx.listener(|this, checked: &bool, _, cx| {
                                this.view_only = *checked;
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("end-session")
                            .danger()
                            .label("End session")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.clicks += 1;
                                cx.notify();
                            })),
                    )
                    .child(div().text_sm().child(status)),
            )
    }
}

fn main() {
    gpui_kit::application()
        .with_assets(AppAssets)
        .run(|cx: &mut App| {
            gpui_kit::init(cx);
            load_fonts(cx).expect("bundled fonts");
            theme::apply(cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                    None,
                    size(px(340.), px(274.)),
                    cx,
                ))),
                kind: WindowKind::PopUp,
                is_resizable: false,
                ..TitleBar::window_options()
            };
            gpui_kit::open_window(options, cx, |_, cx| {
                cx.new(|_| Notifier {
                    view_only: false,
                    clicks: 0,
                })
            })
            .detach_and_log_err(cx);
        });
}

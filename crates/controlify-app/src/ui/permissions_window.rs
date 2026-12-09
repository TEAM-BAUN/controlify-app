//! The macOS permissions guide (Figma `14:621`): Screen Recording and
//! Accessibility, re-checked every second while the window is open.

use std::time::Duration;

use controlify_platform::permissions::Pane;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{
    ActiveTheme, Disableable as _, StyledExt as _, TitleBar, h_flex, v_flex,
};
use gpui_kit::prelude::*;
use gpui_kit::{App, Context, Entity, Subscription, Task, Window, div, px};

use crate::text::{Text, t};
use crate::ui::model::AppModel;
use crate::ui::theme::dim_disabled_primary;
use crate::ui::widgets::permission_row::permission_row;

const PANES: [Pane; 2] = [Pane::ScreenRecording, Pane::Accessibility];

pub struct PermissionsWindow {
    model: Entity<AppModel>,
    granted: [bool; 2],
    /// Re-checks the permissions; dropped with the window, which stops it.
    _poll: Task<()>,
    /// Redraws on a language change.
    _subscription: Subscription,
}

impl PermissionsWindow {
    pub fn new(model: Entity<AppModel>, _window: &mut Window, cx: &mut Context<Self>) -> Self {
        let granted = check(&model, cx);
        let poll = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                let alive = this.update(cx, |this, cx| {
                    let granted = check(&this.model, cx);
                    if granted != this.granted {
                        this.granted = granted;
                        cx.notify();
                    }
                });
                if alive.is_err() {
                    break;
                }
            }
        });
        let subscription = cx.observe(&model, |_, _, cx| cx.notify());
        PermissionsWindow {
            model,
            granted,
            _poll: poll,
            _subscription: subscription,
        }
    }
}

fn check(model: &Entity<AppModel>, cx: &App) -> [bool; 2] {
    PANES.map(|pane| model.read(cx).permission_granted(pane))
}

impl Render for PermissionsWindow {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let all = self.granted.iter().all(|g| *g);
        v_flex()
            .size_full()
            .bg(theme.background)
            .text_color(theme.foreground)
            .child(
                TitleBar::new().child(
                    div()
                        .flex_1()
                        .flex()
                        .justify_center()
                        .text_xs()
                        .line_height(px(16.))
                        .font_medium()
                        .text_color(theme.muted_foreground)
                        // The product name is not translated.
                        .child("Controlify"),
                ),
            )
            .child(
                v_flex()
                    .id("permissions-body")
                    .flex_1()
                    .min_h_0()
                    // Longer (Turkish) copy scrolls instead of running under the footer.
                    .overflow_y_scroll()
                    .p_6()
                    .gap_4()
                    .child(
                        v_flex()
                            .gap_1()
                            .child(
                                div()
                                    .text_lg()
                                    .line_height(px(24.))
                                    .font_semibold()
                                    .child(t(cx, Text::PermissionsTitle)),
                            )
                            .child(
                                div()
                                    .text_sm()
                                    .line_height(px(20.))
                                    .text_color(theme.muted_foreground)
                                    .child(t(cx, Text::PermissionsHint)),
                            ),
                    )
                    .children(
                        PANES
                            .iter()
                            .zip(self.granted)
                            .map(|(pane, granted)| permission_row(*pane, granted, cx)),
                    )
                    .child(
                        div()
                            .text_xs()
                            .line_height(px(16.))
                            .text_color(theme.muted_foreground)
                            .child(t(cx, Text::PermissionsRelaunchHint)),
                    ),
            )
            .child(
                h_flex()
                    .flex_none()
                    .justify_end()
                    .gap_2()
                    .px_6()
                    .py_3()
                    .bg(theme.title_bar)
                    .border_t_1()
                    .border_color(theme.border)
                    .child(
                        Button::new("skip")
                            .ghost()
                            .label(t(cx, Text::SkipForNow))
                            .on_click(|_, window, _| window.remove_window()),
                    )
                    .child(
                        Button::new("continue")
                            .primary()
                            .label(t(cx, Text::Continue))
                            .disabled(!all)
                            .when(!all, |b| dim_disabled_primary(b, cx))
                            .on_click(|_, window, _| window.remove_window()),
                    ),
            )
    }
}

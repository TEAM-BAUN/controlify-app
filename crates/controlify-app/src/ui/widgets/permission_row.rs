//! One macOS permission in the permissions guide (Figma "Permission row"
//! `11:187`): icon tile, name and hint, then "Granted" or a button that
//! opens its System Settings pane.

use controlify_platform::permissions::{Pane, open_settings};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{App, TestSupportExt as _, div, px};

use crate::text::{Text, t};
use crate::ui::widgets::icon_tile::icon_tile;

pub fn permission_row(pane: Pane, granted: bool, cx: &App) -> impl IntoElement {
    let theme = cx.theme();
    let (key, icon, title, hint) = match pane {
        Pane::ScreenRecording => (
            "screen-recording",
            IconName::Monitor,
            Text::ScreenRecording,
            Text::ScreenRecordingHint,
        ),
        Pane::Accessibility => (
            "accessibility",
            IconName::MousePointer2,
            Text::Accessibility,
            Text::AccessibilityHint,
        ),
    };
    let state = if granted {
        h_flex()
            .id(format!("granted-{key}"))
            .test_support()
            .flex_none()
            .gap_1()
            .text_xs()
            .line_height(px(16.))
            .font_medium()
            .text_color(theme.success)
            .child(Icon::new(IconName::CircleCheck).small())
            .child(t(cx, Text::Granted))
            .into_any_element()
    } else {
        Button::new(format!("open-{key}"))
            .secondary()
            .label(t(cx, Text::OpenSettings))
            .on_click(move |_, _, _| {
                if let Err(err) = open_settings(pane) {
                    log::warn!("System Settings not opened: {err}");
                }
            })
            .into_any_element()
    };
    h_flex()
        .id(format!("permission-{key}"))
        .gap_3()
        .px_4()
        .py_3()
        .bg(theme.group_box)
        .border_1()
        .border_color(theme.border)
        .rounded(theme.radius_lg)
        .child(
            icon_tile(icon, px(32.), theme.radius)
                .bg(theme.muted)
                .text_color(theme.muted_foreground),
        )
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap_0p5()
                .child(
                    div()
                        .text_sm()
                        .line_height(px(20.))
                        .font_medium()
                        .child(t(cx, title)),
                )
                .child(
                    div()
                        .text_xs()
                        .line_height(px(16.))
                        .text_color(theme.muted_foreground)
                        .child(t(cx, hint)),
                ),
        )
        .child(state)
}

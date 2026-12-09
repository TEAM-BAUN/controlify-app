//! An inline alert as in Figma `11:77`: tinted fill, the color only on the
//! icon, a light title and a muted body (12/16). gpui-kit's `Alert` paints
//! title and message in the variant color and draws a colored border, and a
//! plain-string message cannot take a second color, so this replaces it. Text
//! stays plain: peer names are part of it.

use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, Icon, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{App, Div, ElementId, Role, SharedString, Stateful, div, px};

/// Figma `derived/warning_tint` and `derived/danger_tint`.
const TINT: f32 = 0.14;

#[derive(Clone, Copy)]
pub enum NoticeKind {
    Info,
    Warning,
    Error,
}

/// `title` in the foreground color, then `body` (if any) muted.
pub fn notice(
    id: impl Into<ElementId>,
    kind: NoticeKind,
    title: impl Into<SharedString>,
    body: Option<SharedString>,
    cx: &App,
) -> Stateful<Div> {
    let theme = cx.theme();
    let (icon, color) = match kind {
        NoticeKind::Info => (IconName::Info, theme.info),
        NoticeKind::Warning => (IconName::TriangleAlert, theme.warning),
        NoticeKind::Error => (IconName::CircleX, theme.danger),
    };
    h_flex()
        .id(id)
        .role(Role::Alert)
        .w_full()
        .items_start()
        .gap_2()
        .p_3()
        .rounded(theme.radius_lg)
        .map(|this| match kind {
            // Figma's info alert is a muted card, the others a tint.
            NoticeKind::Info => this.bg(theme.muted).border_1().border_color(theme.border),
            _ => this.bg(color.opacity(TINT)),
        })
        .child(Icon::new(icon).size_4().flex_none().text_color(color))
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap_0p5()
                .text_xs()
                .line_height(px(16.))
                .child(
                    div()
                        .font_medium()
                        .text_color(theme.foreground)
                        .child(title.into()),
                )
                .children(body.map(|body| div().text_color(theme.muted_foreground).child(body))),
        )
}

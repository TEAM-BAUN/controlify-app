//! The verification code (Figma component `6:113`): six digits in
//! JetBrains Mono, grouped `123 456`. Display only; gpui-kit's `OtpInput` is
//! editable, so it is not used.

use gpui_kit::component::{ActiveTheme as _, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{App, FontWeight, SharedString, Window, div, px};

use crate::ui::theme::MONO_FONT;

#[derive(IntoElement)]
pub struct SasCode {
    text: SharedString,
}

impl SasCode {
    /// A code that is not six ASCII digits is shown as it came.
    pub fn new(code: &str) -> Self {
        let text = match (code.len(), code.bytes().all(|b| b.is_ascii_digit())) {
            (6, true) => format!("{} {}", &code[..3], &code[3..]),
            _ => code.to_owned(),
        };
        SasCode { text: text.into() }
    }

    /// The text as displayed.
    pub fn text(&self) -> &str {
        &self.text
    }
}

impl RenderOnce for SasCode {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme();
        v_flex()
            .w_full()
            .items_center()
            .px_6()
            .py_4()
            .bg(theme.muted)
            .border_1()
            .border_color(theme.border)
            .rounded(theme.radius_lg)
            .child(
                div()
                    .font_family(MONO_FONT)
                    .font_weight(FontWeight::MEDIUM)
                    .text_size(px(36.))
                    .line_height(px(44.))
                    .text_color(theme.foreground)
                    .child(self.text),
            )
    }
}

//! The dot inside status chips. A plain rounded div: gpui-kit's `Marker` is a
//! full-width row.

use gpui_kit::{Div, Hsla, Styled, div, px};

pub fn status_dot(color: Hsla) -> Div {
    div().flex_none().size(px(6.)).rounded_full().bg(color)
}

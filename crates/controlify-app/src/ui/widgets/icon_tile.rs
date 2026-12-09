//! A square tile with one centered icon: device rows and empty states.
//! The caller sets the background and icon color.

use gpui_kit::component::{Icon, h_flex};
use gpui_kit::{Div, ParentElement, Pixels, Styled};

pub fn icon_tile(icon: impl Into<Icon>, side: Pixels, radius: Pixels) -> Div {
    h_flex()
        .flex_none()
        .size(side)
        .justify_center()
        .rounded(radius)
        .child(Icon::new(icon))
}

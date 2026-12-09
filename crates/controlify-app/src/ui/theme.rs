//! Product theme: the Figma "Color" collection, mode "Dark"
//! (file `B1juldZJM4jXJ88aiP0byl`, Foundations page). This is the token
//! definition, so it is the one place raw colors are allowed.

use gpui_kit::component::{Theme, ThemeMode};
use gpui_kit::{App, Global, Hsla, px, rgb, rgba};

/// Bundled by [`super::assets::load_fonts`]; used for IDs, addresses and the
/// verification code so they look the same on both machines.
pub const MONO_FONT: &str = "JetBrains Mono";

/// App tokens that have no `ThemeColor` field.
pub struct AppColors {
    viewer_background: Hsla,
}

impl Global for AppColors {}

impl AppColors {
    pub fn get(cx: &App) -> &AppColors {
        cx.global::<AppColors>()
    }

    /// Behind the remote screen, outside the letterboxed frame.
    pub fn viewer_background(&self) -> Hsla {
        self.viewer_background
    }
}

/// Switches to dark mode, then applies the Figma colors, radius and mono font.
/// Call after `gpui_kit::init` and `load_fonts`.
pub fn apply(cx: &mut App) {
    Theme::change(ThemeMode::Dark, None, cx);
    // A second update: setting the mode reloads the registered dark theme,
    // which would overwrite colors edited in the same closure.
    Theme::update(cx, |t| {
        let c = &mut t.colors;
        c.background = rgb(0x111317).into();
        c.foreground = rgb(0xe8ebf0).into();
        c.title_bar = rgb(0x15181d).into();
        c.title_bar_border = rgb(0x22262d).into();
        c.group_box = rgb(0x171a1f).into();
        c.popover = rgb(0x1b1e24).into();
        c.popover_foreground = rgb(0xe8ebf0).into();
        c.muted = rgb(0x1f2329).into();
        c.muted_foreground = rgb(0x9198a5).into();
        c.border = rgb(0x262a31).into();
        c.input = rgb(0x353b46).into();
        c.ring = rgb(0x6f9cf3).into();
        c.primary = rgb(0x3d6fe0).into();
        c.primary_hover = rgb(0x4a7bea).into();
        c.primary_active = rgb(0x3463cc).into();
        c.primary_foreground = rgb(0xffffff).into();
        c.secondary = rgb(0x23272e).into();
        c.secondary_hover = rgb(0x2b3038).into();
        c.secondary_foreground = rgb(0xe8ebf0).into();
        c.list_hover = rgb(0x1c2026).into();
        c.list_active = rgb(0x1c2740).into();
        c.list_active_border = rgb(0x2f4a85).into();
        c.success = rgb(0x3fb877).into();
        c.warning = rgb(0xd9a13c).into();
        c.danger = rgb(0xcf3f3f).into();
        c.danger_foreground = rgb(0xffffff).into();
        c.info = rgb(0x6f9cf3).into();
        c.overlay = rgba(0x0000008c).into();
        c.switch = rgb(0x353b46).into();
        c.switch_thumb = rgb(0xffffff).into();
        c.progress_bar = rgb(0x3d6fe0).into();
        t.radius = px(6.);
        t.mono_font_family = MONO_FONT.into();
    });
    cx.set_global(AppColors {
        viewer_background: rgb(0x090a0c).into(),
    });
}

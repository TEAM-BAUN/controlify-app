use controlify_app::ui::theme::{self, AppColors, MONO_FONT};
use gpui_kit::component::ActiveTheme;
use gpui_kit::{Hsla, Rgba, TestAppContext, px};

/// 0xRRGGBBAA, rounded to 8 bits so float noise from the HSL round trip
/// cannot fail the comparison.
fn hex(color: Hsla) -> u32 {
    let c = Rgba::from(color);
    [c.r, c.g, c.b, c.a]
        .map(|v| (v * 255.0).round() as u32)
        .into_iter()
        .fold(0, |acc, v| (acc << 8) | v)
}

#[gpui_kit::test]
fn theme_applies_figma_tokens(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    cx.update(theme::apply);
    cx.update(|cx| {
        let t = cx.theme();
        assert!(t.is_dark());
        // Figma file B1juldZJM4jXJ88aiP0byl, collection "Color", mode "Dark".
        assert_eq!(hex(t.background), 0x111317ff);
        assert_eq!(hex(t.primary), 0x3d6fe0ff);
        assert_eq!(hex(t.danger), 0xcf3f3fff);
        assert_eq!(hex(t.overlay), 0x0000008c);
        // Buttons read their own fields (Figma Button 5:82).
        assert_eq!(hex(t.button_primary), 0x3d6fe0ff);
        assert_eq!(hex(t.button_primary_foreground), 0xffffffff);
        assert_eq!(hex(t.button_secondary), 0x23272eff);
        assert_eq!(hex(t.button_danger), 0xcf3f3fff);
        assert_eq!(hex(t.button_danger_foreground), 0xffffffff);
        assert_eq!(hex(t.switch), 0x353b46ff);
        assert_eq!(hex(AppColors::get(cx).viewer_background()), 0x090a0cff);
        assert_eq!(t.radius, px(6.));
        assert_eq!(t.mono_font_family.as_ref(), MONO_FONT);
    });
}

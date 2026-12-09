use controlify_app::ui::assets::AppAssets;
use gpui_kit::AssetSource;

/// Every icon on the Figma Foundations icon board (rounds 1 and 2).
const FIGMA_ICONS: [&str; 29] = [
    "arrow-left-right",
    "check",
    "circle-alert",
    "copy",
    "folder",
    "globe",
    "laptop",
    "loader-circle",
    "monitor",
    "mouse-pointer-2",
    "radar",
    "settings",
    "shield-check",
    "wifi-off",
    "x",
    "chevron-down",
    "clipboard-check",
    "eye",
    "arrow-up",
    "arrow-down",
    "folder-open",
    "file",
    "circle-check",
    "triangle-alert",
    "info",
    "circle-x",
    "command",
    "upload",
    "timer",
];

#[test]
fn every_figma_icon_loads() {
    for name in FIGMA_ICONS {
        let path = format!("icons/{name}.svg");
        assert!(
            matches!(AppAssets.load(&path), Ok(Some(_))),
            "{path} is not embedded"
        );
    }
    // A component icon only the default bundle has still loads.
    assert!(matches!(AppAssets.load("icons/close.svg"), Ok(Some(_))));
}

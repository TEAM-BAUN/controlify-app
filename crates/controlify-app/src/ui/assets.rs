use gpui_kit::assets::{Assets, icon_assets};
use gpui_kit::{App, AssetSource, Result, SharedString};
use std::borrow::Cow;

// Figma icons that gpui-kit's default bundle (default-icons.txt) lacks.
// `X` is Lucide's x.svg; the default bundle draws the same glyph as `Close`.
icon_assets!(
    ExtraIcons,
    [
        ArrowLeftRight,
        ClipboardCheck,
        Command,
        Laptop,
        Monitor,
        MousePointer2,
        Radar,
        ShieldCheck,
        Timer,
        Upload,
        WifiOff,
        X,
    ]
);

/// The app's asset source: the extra icons, then gpui-kit's component icons.
pub struct AppAssets;

impl AssetSource for AppAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        if let Some(bytes) = ExtraIcons.load(path)? {
            return Ok(Some(bytes));
        }
        Assets.load(path)
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut paths = Assets.list(path)?;
        paths.extend(ExtraIcons.list(path)?);
        paths.sort();
        paths.dedup();
        Ok(paths)
    }
}

/// Registers the bundled JetBrains Mono (OFL, see assets/OFL.txt).
pub fn load_fonts(cx: &mut App) -> Result<()> {
    cx.text_system().add_fonts(vec![
        Cow::Borrowed(include_bytes!(
            "../../assets/fonts/JetBrainsMono-Regular.ttf"
        )),
        Cow::Borrowed(include_bytes!("../../assets/fonts/JetBrainsMono-Bold.ttf")),
    ])
}

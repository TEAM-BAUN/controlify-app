//! User settings, stored as JSON in [`config_dir`].

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use controlify_net::msg::Quality;
use serde::{Deserialize, Serialize};

use crate::text::{Lang, system_lang};

const MAX_DEVICE_NAME: usize = 64;

/// Fields missing from an older file take their `Config::defaults()` value.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub device_name: String,
    pub lang: Lang,
    pub check_updates: bool,
    /// Default image quality for new sessions.
    pub quality: Quality,
    pub permissions_guide_seen: bool,
    /// Unix seconds of the last update check.
    pub last_update_check: Option<u64>,
    /// The newest release version the last successful check found, if newer
    /// than the build that ran it; kept so a restart within 24 h still shows it.
    pub latest_version: Option<String>,
    /// The version the main-window notice was shown for: once per version.
    pub notified_version: Option<String>,
}

impl Config {
    /// A missing or unreadable file gives `defaults()`; a corrupt one is logged.
    pub fn load(path: &Path, defaults: impl FnOnce() -> Config) -> Config {
        let bytes = match fs::read(path) {
            Ok(bytes) => bytes,
            Err(err) => {
                if err.kind() != io::ErrorKind::NotFound {
                    log::warn!("config {} not read: {err}", path.display());
                }
                return defaults();
            }
        };
        serde_json::from_slice(&bytes).unwrap_or_else(|err| {
            log::warn!(
                "config {} is corrupt, using defaults: {err}",
                path.display()
            );
            defaults()
        })
    }

    /// Writes a temp file next to `path`, then renames it over `path`, so a
    /// crash never leaves a half-written config.
    pub fn save(&self, path: &Path) -> io::Result<()> {
        let dir = path.parent().unwrap_or(Path::new("."));
        fs::create_dir_all(dir)?;
        let mut name = path.file_name().unwrap_or_default().to_owned();
        name.push(".tmp");
        let tmp = dir.join(name);
        let result = (|| {
            let mut file = fs::File::create(&tmp)?;
            file.write_all(&serde_json::to_vec_pretty(self)?)?;
            file.sync_all()?;
            fs::rename(&tmp, path)
        })();
        if result.is_err() {
            let _ = fs::remove_file(&tmp);
        }
        result
    }

    pub fn defaults() -> Config {
        let device_name = whoami::devicename()
            .ok()
            .and_then(|n| clean_device_name(&n))
            .or_else(|| clean_device_name(&gethostname::gethostname().to_string_lossy()))
            .unwrap_or_else(|| "Controlify".to_owned());
        Config {
            device_name,
            lang: system_lang(sys_locale::get_locale().as_deref()),
            check_updates: true,
            quality: Quality::Auto,
            permissions_guide_seen: false,
            last_update_check: None,
            latest_version: None,
            notified_version: None,
        }
    }
}

impl Default for Config {
    fn default() -> Self {
        Config::defaults()
    }
}

/// Trims and caps at 64 bytes on a char boundary; `None` when empty.
pub fn clean_device_name(s: &str) -> Option<String> {
    let s = s.trim();
    let s = s[..s.floor_char_boundary(MAX_DEVICE_NAME)].trim_end();
    (!s.is_empty()).then(|| s.to_owned())
}

pub fn config_dir() -> PathBuf {
    dirs::config_dir().unwrap_or_default().join("Controlify")
}

/// Where received files go: the user's Downloads folder.
pub fn downloads_dir() -> PathBuf {
    dirs::download_dir()
        .or_else(|| dirs::home_dir().map(|home| home.join("Downloads")))
        .unwrap_or_default()
}

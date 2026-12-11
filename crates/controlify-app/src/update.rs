//! GitHub release update check. Pure helpers; the UI decides when to call them
//! (only if `Config::check_updates`, at most once per 24 h at startup, plus the
//! user's "Check now"). The request sends nothing but the User-Agent below.

use std::sync::Arc;
use std::time::Duration;

use semver::Version;
use serde::Deserialize;

pub const REPO: &str = "TEAM-BAUN/controlify-app";

const DAY_SECS: u64 = 24 * 3600;

/// This build's version.
pub const CURRENT: &str = env!("CARGO_PKG_VERSION");

/// False on Windows, where the Microsoft Store updates the app: there is no
/// release check and no update UI.
pub const fn self_updates() -> bool {
    !cfg!(windows)
}

/// Where a found update is downloaded.
pub fn release_page() -> String {
    format!("https://github.com/{REPO}/releases/latest")
}

/// Seconds since the Unix epoch; 0 if the clock is before it.
pub fn now_unix() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// `Some(tag version)` if `tag` (optionally `v`-prefixed) is strictly newer than
/// `current`. Unparseable input gives `None`; semver ordering already ranks a
/// pre-release below its release.
pub fn newer_than(current: &str, tag: &str) -> Option<Version> {
    let current = Version::parse(current.trim_start_matches('v')).ok()?;
    let tag = Version::parse(tag.trim_start_matches('v')).ok()?;
    (tag > current).then_some(tag)
}

/// True if the check never ran or 24 h have passed. A last-check time in the
/// future (clock moved back) is not due.
pub fn due(last: Option<u64>, now_unix: u64) -> bool {
    last.is_none_or(|last| now_unix.saturating_sub(last) >= DAY_SECS && now_unix >= last)
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
}

/// Blocking: asks GitHub for the latest release of `repo` and returns its
/// `tag_name`. Any failure (network, timeout, non-2xx, bad JSON) is an `Err`.
#[allow(deprecated)] // ring has no post-quantum groups; fine for one public GET
pub fn fetch_latest(repo: &str) -> Result<String, String> {
    // ring provider on the agent: avoids aws-lc-sys (needs a C/CMake toolchain).
    let tls = ureq::tls::TlsConfig::builder()
        .unversioned_rustls_crypto_provider(Arc::new(rustls::crypto::ring::default_provider()))
        .build();
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(5)))
        .tls_config(tls)
        .build()
        .into();
    let url = format!("https://api.github.com/repos/{repo}/releases/latest");
    let release: Release = agent
        .get(&url)
        .header(
            "User-Agent",
            concat!("Controlify/", env!("CARGO_PKG_VERSION")),
        )
        .header("Accept", "application/vnd.github+json")
        .call()
        .map_err(|e| e.to_string())? // non-2xx is an error by default
        .body_mut()
        .read_json()
        .map_err(|e| e.to_string())?;
    Ok(release.tag_name)
}

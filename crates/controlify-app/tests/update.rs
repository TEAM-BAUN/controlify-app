use controlify_app::update::{REPO, due, fetch_latest, newer_than, self_updates};
use semver::Version;

#[test]
fn newer_patch_with_v_prefix() {
    assert_eq!(newer_than("2.0.0", "v2.0.1"), Some(Version::new(2, 0, 1)));
}

#[test]
fn same_version_is_not_newer() {
    assert_eq!(newer_than("2.0.0", "v2.0.0"), None);
}

#[test]
fn older_is_not_newer() {
    assert_eq!(newer_than("2.0.1", "v2.0.0"), None);
}

#[test]
fn prerelease_is_not_newer_than_release() {
    assert_eq!(newer_than("2.1.0", "v2.1.0-rc.1"), None);
}

#[test]
fn garbage_is_none() {
    assert_eq!(newer_than("2.0.0", "garbage"), None);
    assert_eq!(newer_than("nope", "v2.0.1"), None);
}

#[test]
fn due_when_never_ran_or_a_day_passed() {
    let t = 1_765_000_000;
    assert!(due(None, t));
    assert!(!due(Some(t - 3600), t));
    assert!(due(Some(t - 24 * 3600), t));
    assert!(!due(Some(t + 10), t)); // clock went backwards: wait
}

#[test]
#[ignore = "network"]
fn fetch_latest_live() {
    let tag = fetch_latest(REPO);
    println!("{tag:?}");
    // The repo may have no release yet; either a tag or a clean Err is fine.
    if let Ok(tag) = tag {
        assert!(!tag.is_empty());
    }
}

#[test]
fn self_updates_everywhere_but_windows() {
    // The Microsoft Store updates the Windows app.
    assert_eq!(self_updates(), !cfg!(windows));
}

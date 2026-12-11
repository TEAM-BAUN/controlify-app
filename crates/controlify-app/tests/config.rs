use std::fs;

use controlify_app::config::{Config, clean_device_name, config_dir};
use controlify_app::text::Lang;
use controlify_net::msg::Quality;

fn sample() -> Config {
    Config {
        device_name: "Ahmet's Mac".into(),
        lang: Lang::Tr,
        check_updates: false,
        quality: Quality::High,
        permissions_guide_seen: true,
        last_update_check: Some(1_765_000_000),
        latest_version: Some("2.1.0".into()),
        notified_version: Some("2.1.0".into()),
    }
}

fn other() -> Config {
    Config {
        device_name: "fallback".into(),
        lang: Lang::En,
        check_updates: true,
        quality: Quality::Auto,
        permissions_guide_seen: false,
        last_update_check: None,
        latest_version: None,
        notified_version: None,
    }
}

#[test]
fn config_round_trip() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("nested").join("config.json");
    sample().save(&path).unwrap();
    assert_eq!(Config::load(&path, other), sample());
}

#[test]
fn missing_config_gives_defaults() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(
        Config::load(&dir.path().join("config.json"), other),
        other()
    );
}

#[test]
fn corrupt_config_gives_defaults() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.json");
    fs::write(&path, b"{ not json").unwrap();
    assert_eq!(Config::load(&path, other), other());
}

#[test]
fn save_is_atomic() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.json");
    other().save(&path).unwrap();
    sample().save(&path).unwrap();
    let names: Vec<_> = fs::read_dir(dir.path())
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(names, ["config.json"]);
    assert_eq!(Config::load(&path, other), sample());
}

#[test]
fn clean_device_name_caps_64_bytes_on_char_boundary() {
    let name = clean_device_name(&"ş".repeat(40)).unwrap();
    assert_eq!(name, "ş".repeat(32));
    // 63 ASCII bytes + a 2-byte char: the char would cross byte 64.
    let name = clean_device_name(&format!("{}ş", "a".repeat(63))).unwrap();
    assert_eq!(name, "a".repeat(63));
    assert_eq!(clean_device_name("  Mac  ").as_deref(), Some("Mac"));
    assert_eq!(clean_device_name(" \t\n"), None);
}

#[test]
fn defaults_are_usable() {
    let d = Config::defaults();
    assert_eq!(
        clean_device_name(&d.device_name).as_deref(),
        Some(d.device_name.as_str())
    );
    assert!(d.check_updates);
    assert_eq!(d.quality, Quality::Auto);
    assert!(!d.permissions_guide_seen);
    assert_eq!(d.last_update_check, None);
    assert!(config_dir().ends_with("Controlify"));
}

#[test]
fn old_file_missing_new_fields_keeps_its_values() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.json");
    // Written before `permissions_guide_seen` and `last_update_check` existed.
    fs::write(
        &path,
        br#"{"device_name":"Ahmet's Mac","lang":"Tr","check_updates":false,"quality":"High"}"#,
    )
    .unwrap();
    let config = Config::load(&path, other);
    assert_eq!(config.device_name, "Ahmet's Mac");
    assert_eq!(config.lang, Lang::Tr);
    assert!(!config.check_updates);
    assert_eq!(config.quality, Quality::High);
    assert!(!config.permissions_guide_seen);
    assert_eq!(config.last_update_check, None);
}

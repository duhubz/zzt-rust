//! Integration coverage for the startup path.
//!
//! Reference: `GameConfigure` reads `zzt.cfg` (`SRC/ZZT.PAS:55-127`),
//! `StartupWorldFileName` defaults to `TOWN` (`SRC/ZZT.PAS:150`), and
//! `WorldLoad` appends `.ZZT` (`SRC/GAME.PAS:711`, `1493`).

use std::fs;
use std::path::PathBuf;

use zzt_port::startup::{StartupConfig, StartupError, load, resolve_world};

fn temp_dir(name: &str) -> PathBuf {
    let dir =
        std::env::temp_dir().join(format!("zzt-port-startup-it-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

#[test]
fn no_config_starts_the_default_town_world() {
    let dir = temp_dir("town");
    fs::write(dir.join("TOWN.ZZT"), b"placeholder").expect("write TOWN.ZZT");

    let config = load(&dir);
    assert_eq!(config, StartupConfig::default());
    assert_eq!(
        resolve_world(&dir, &config).expect("resolve TOWN"),
        dir.join("TOWN.ZZT")
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn config_selects_the_world_and_disables_the_editor() {
    let dir = temp_dir("configured");
    fs::write(dir.join("CAVES.ZZT"), b"placeholder").expect("write CAVES.ZZT");
    fs::write(dir.join("zzt.cfg"), "*CAVES\r\nRegistered Player\r\n").expect("write config");

    let config = load(&dir);
    assert_eq!(config.world, "CAVES");
    assert!(!config.editor_enabled);
    assert_eq!(config.registration.as_deref(), Some("Registered Player"));
    assert_eq!(
        resolve_world(&dir, &config).expect("resolve CAVES"),
        dir.join("CAVES.ZZT")
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_missing_startup_world_is_a_typed_error() {
    let dir = temp_dir("missing");
    let config = load(&dir);
    let error = resolve_world(&dir, &config).expect_err("TOWN.ZZT is absent");
    assert!(matches!(
        error,
        StartupError::WorldNotFound { ref name, .. } if name == "TOWN"
    ));

    let _ = fs::remove_dir_all(&dir);
}

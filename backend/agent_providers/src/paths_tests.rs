use std::{collections::BTreeMap, ffi::OsString, path::PathBuf};

use super::*;

fn anchors() -> PathAnchors {
    let root = PathBuf::from("/fixture/root");
    PathAnchors::rooted(
        root.join("home"),
        root.join("config"),
        root.join("local-data"),
        root.join("data"),
        root.join("cache"),
    )
}

#[test]
fn expand_prefers_app_root_then_falls_back_to_legacy_os_root() {
    let dir = tempfile::tempdir().expect("temp dir");
    let new_root = dir.path().join("new");
    let legacy_root = dir.path().join("legacy");
    let anchors = PathAnchors {
        home: dir.path().join("home"),
        config: new_root.join("config"),
        local_data: new_root.join("local-data"),
        data: new_root.join("data"),
        cache: new_root.join("cache"),
        legacy: LegacyRoots {
            config: Some(legacy_root.join("config")),
            local_data: Some(legacy_root.join("local-data")),
            data: Some(legacy_root.join("data")),
            cache: Some(legacy_root.join("cache")),
        },
    };

    for (anchor, new_base, legacy_base) in [
        ("@config", &anchors.config, legacy_root.join("config")),
        (
            "@local-data",
            &anchors.local_data,
            legacy_root.join("local-data"),
        ),
        ("@data", &anchors.data, legacy_root.join("data")),
        ("@cache", &anchors.cache, legacy_root.join("cache")),
    ] {
        let portable = format!("{anchor}/app");
        let new_path = new_base.join("app");
        let legacy_path = legacy_base.join("app");

        // Neither exists: the app-owned root wins, so a fresh row still materializes correctly.
        assert_eq!(anchors.expand(&portable), new_path);

        // Legacy only: an existing pre-#421 row is rescued instead of pointing at nothing.
        std::fs::create_dir_all(&legacy_path).expect("legacy dir");
        assert_eq!(anchors.expand(&portable), legacy_path);

        // New exists too: the app-owned root is authoritative again.
        std::fs::create_dir_all(&new_path).expect("new dir");
        assert_eq!(anchors.expand(&portable), new_path);
    }
}

#[test]
fn folds_and_expands_home_and_system_anchors() {
    let anchors = anchors();
    for (path, anchor) in [
        (anchors.home.join("skills"), "~/skills"),
        (anchors.config.join("app"), "@config/app"),
        (anchors.local_data.join("app"), "@local-data/app"),
        (anchors.data.join("app"), "@data/app"),
        (anchors.cache.join("app"), "@cache/app"),
    ] {
        let folded = anchors.fold(&path);
        assert_eq!(folded, anchor);
        assert_eq!(anchors.expand(&folded), path);
    }
}

#[test]
fn roundtrips_nested_paths_without_creating_directories() {
    let anchors = anchors();
    let path = anchors.home.join("a").join("b").join("c.txt");
    let folded = anchors.fold(&path);
    assert_eq!(folded, "~/a/b/c.txt");
    assert_eq!(anchors.expand(&folded), path);
}

#[test]
fn normalizes_existing_windows_anchors() {
    let anchors = anchors();
    assert_eq!(anchors.fold(Path::new("%USERPROFILE%\\work")), "~/work");
    assert_eq!(anchors.fold(Path::new("%APPDATA%\\app")), "@config/app");
    assert_eq!(
        anchors.fold(Path::new("%LOCALAPPDATA%\\app")),
        "@local-data/app"
    );
    assert_eq!(anchors.expand("~"), anchors.home);
    assert_eq!(anchors.expand("@config"), anchors.config);
}

#[test]
fn keeps_unfoldable_absolute_paths() {
    let anchors = anchors();
    let path = Path::new("/Volumes/External/assets");
    assert_eq!(anchors.fold(path), "/Volumes/External/assets");
    assert_eq!(anchors.expand("/Volumes/External/assets"), path);
}

#[test]
fn paths_resolve_supports_environment_overrides() {
    let env: BTreeMap<OsString, OsString> = BTreeMap::from([
        ("ASSETIWEAVE_HOME".into(), OsString::from("/fixture/home")),
        (
            "ASSETIWEAVE_CONTROL_PLANE_DB".into(),
            OsString::from("/fixture/db.sqlite"),
        ),
    ]);
    let paths = ControlPlanePaths::resolve(&env);
    assert_eq!(paths.home_dir, PathBuf::from("/fixture/home"));
    assert_eq!(paths.database_path, PathBuf::from("/fixture/db.sqlite"));
    assert_eq!(
        paths.credentials_dir,
        PathBuf::from("/fixture/home/credentials")
    );
}

#[test]
fn paths_resolve_ignores_blank_overrides() {
    let env: BTreeMap<OsString, OsString> = BTreeMap::from([
        ("ASSETIWEAVE_HOME".into(), OsString::from("   ")),
        ("ASSETIWEAVE_CONTROL_PLANE_DB".into(), OsString::from("")),
    ]);
    let paths = ControlPlanePaths::resolve(&env);
    assert!(paths.database_path.ends_with("control_plane.sqlite"));
    assert!(paths.home_dir.ends_with(".assetiweave"));
}

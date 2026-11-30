use std::{collections::BTreeMap, ffi::OsString, path::PathBuf};

use super::*;

fn anchors() -> PathAnchors {
    let root = PathBuf::from("/fixture/root");
    PathAnchors {
        home: root.join("home"),
        config: root.join("config"),
        local_data: root.join("local-data"),
        data: root.join("data"),
        cache: root.join("cache"),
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

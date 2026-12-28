use super::*;

#[test]
fn cli_install_metadata_round_trips_all_fields() {
    let meta = CliInstallMetadata {
        schema_version: CLI_INSTALL_META_SCHEMA_VERSION,
        managed_by: CliManagedBy::Desktop,
        installed_version: "0.7.0".to_string(),
        installed_sha256: "abc123".to_string(),
        install_path: "/Users/demo/.local/bin/aiwc".to_string(),
        desktop_app_path: Some(
            "/Applications/AssetIWeave.app/Contents/MacOS/assetiweave".to_string(),
        ),
        path_auto_configured_once: true,
        updated_at: "2026-12-29T00:00:00Z".to_string(),
    };
    let encoded = serialize_cli_install_metadata(&meta).expect("serialize metadata");
    let decoded = parse_cli_install_metadata(&encoded).expect("parse metadata");
    assert_eq!(decoded, meta);
    assert_eq!(decoded.managed_by.as_str(), "desktop");
    assert_eq!(CliManagedBy::Standalone.as_str(), "standalone");
}

#[test]
fn cli_install_metadata_defaults_optional_fields() {
    let raw = r#"{
        "schema_version": 1,
        "managed_by": "standalone",
        "installed_version": "0.7.0",
        "installed_sha256": "deadbeef",
        "install_path": "/home/user/.local/bin/aiwc",
        "updated_at": "2026-12-29T00:00:00Z"
    }"#;
    let decoded = parse_cli_install_metadata(raw).expect("parse minimal metadata");
    assert_eq!(decoded.managed_by, CliManagedBy::Standalone);
    assert!(decoded.desktop_app_path.is_none());
    assert!(!decoded.path_auto_configured_once);
}

#[test]
fn cli_install_meta_path_uses_canonical_file_name() {
    let home = Path::new("/tmp/assetiweave-home");
    assert_eq!(
        cli_install_meta_path(home),
        home.join(CLI_INSTALL_META_FILE_NAME)
    );
    assert_eq!(CLI_INSTALL_META_FILE_NAME, "cli-install-meta.json");
}

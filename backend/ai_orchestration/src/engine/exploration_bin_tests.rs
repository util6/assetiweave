use std::collections::HashMap;
use std::path::{Path, PathBuf};

use asset_core::contracts::cli_install_meta::{
    cli_install_meta_path, serialize_cli_install_metadata, CliInstallMetadata, CliManagedBy,
};
use tempfile::TempDir;

use super::*;

#[derive(Debug, Default)]
struct FakeProbe {
    versions: HashMap<PathBuf, Result<String, String>>,
}

impl AiwcBinaryProbe for FakeProbe {
    fn is_executable(&self, path: &Path) -> bool {
        self.versions.contains_key(path)
    }

    fn probe_version(&self, path: &Path) -> Result<String, String> {
        self.versions
            .get(path)
            .cloned()
            .unwrap_or_else(|| Err("not executable".to_string()))
    }
}

#[test]
fn selects_first_matching_version_and_skips_incompatible_candidates() {
    let stale = PathBuf::from("/fake/stale/aiwc");
    let matching = PathBuf::from("/fake/good/aiwc");
    let probe = FakeProbe {
        versions: HashMap::from([
            (stale.clone(), Ok("0.5.0".to_string())),
            (matching.clone(), Ok("0.7.0".to_string())),
        ]),
    };

    let res =
        resolve_compatible_aiwc_bin_from_candidates(&[stale, matching.clone()], "0.7.0", &probe);
    assert_eq!(res, AiwcBinaryResolution::Compatible(matching));
}

#[test]
fn reports_mismatch_over_probe_error_and_not_found() {
    let broken = PathBuf::from("/fake/broken/aiwc");
    let stale = PathBuf::from("/fake/stale/aiwc");
    let probe = FakeProbe {
        versions: HashMap::from([
            (broken.clone(), Err("exit status 1".to_string())),
            (stale.clone(), Ok("0.6.0".to_string())),
        ]),
    };

    let mismatch =
        resolve_compatible_aiwc_bin_from_candidates(&[broken.clone(), stale], "0.7.0", &probe);
    match mismatch {
        AiwcBinaryResolution::Fallback { reason } => {
            assert!(reason.starts_with("aiwc_version_mismatch:"));
            assert!(reason.contains("found 0.6.0"));
            assert!(reason.contains("expected 0.7.0"));
        }
        other => panic!("expected fallback, got {other:?}"),
    }

    let probe_err = resolve_compatible_aiwc_bin_from_candidates(&[broken], "0.7.0", &probe);
    match probe_err {
        AiwcBinaryResolution::Fallback { reason } => {
            assert!(reason.starts_with("aiwc_probe_failed:"));
        }
        other => panic!("expected fallback, got {other:?}"),
    }

    let missing = resolve_compatible_aiwc_bin_from_candidates(&[], "0.7.0", &probe);
    assert_eq!(
        missing,
        AiwcBinaryResolution::Fallback {
            reason: "aiwc_binary_not_found".to_string(),
        }
    );
}

#[test]
fn discovers_override_and_cli_install_meta_in_priority_order() {
    let dir = TempDir::new().expect("tempdir");
    let meta_bin = dir.path().join("meta-aiwc");
    let override_bin = dir.path().join("override-aiwc");
    let meta_path = cli_install_meta_path(dir.path());
    std::fs::create_dir_all(meta_path.parent().expect("parent")).expect("mkdir");
    let json = serialize_cli_install_metadata(&CliInstallMetadata {
        schema_version: 1,
        managed_by: CliManagedBy::Standalone,
        installed_version: env!("CARGO_PKG_VERSION").to_string(),
        installed_sha256: "abc".to_string(),
        install_path: meta_bin.to_string_lossy().to_string(),
        desktop_app_path: None,
        path_auto_configured_once: false,
        updated_at: "2026-12-29T00:00:00Z".to_string(),
    })
    .expect("serialize");
    std::fs::write(&meta_path, json).expect("write meta");

    let probe = FakeProbe {
        versions: HashMap::from([
            (meta_bin.clone(), Ok(env!("CARGO_PKG_VERSION").to_string())),
            (
                override_bin.clone(),
                Ok(env!("CARGO_PKG_VERSION").to_string()),
            ),
        ]),
    };

    assert_eq!(
        resolve_compatible_aiwc_bin(Some(&override_bin), dir.path(), &probe),
        AiwcBinaryResolution::Compatible(override_bin)
    );
    assert_eq!(
        resolve_compatible_aiwc_bin(None, dir.path(), &probe),
        AiwcBinaryResolution::Compatible(meta_bin)
    );
}

#[test]
fn extracts_cli_version_from_envelope_json() {
    assert_eq!(
        extract_version_from_json(
            r#"{"ok":true,"data":{"cli_version":"0.7.0","engine_version":"0.7.0"}}"#
        ),
        Ok("0.7.0".to_string())
    );
    assert_eq!(
        extract_version_from_json(r#"{"version":"0.8.0"}"#),
        Ok("0.8.0".to_string())
    );
    assert!(extract_version_from_json(r#"{"ok":true,"data":{}}"#).is_err());
}

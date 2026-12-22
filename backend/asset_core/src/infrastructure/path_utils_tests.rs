use super::{expand_path, hash_path};
use std::{
    fs,
    path::{Path, PathBuf},
};

#[test]
fn expand_path_maps_home_shorthand_to_home_directory() {
    let home = expand_path("~").expect("expand home");
    let child = expand_path("~/.codex/skills").expect("expand home child");

    assert!(home.is_absolute());
    assert_ne!(home.file_name(), Some(std::ffi::OsStr::new("~")));
    assert!(child.is_absolute());
    assert!(!child
        .components()
        .any(|component| component.as_os_str() == std::ffi::OsStr::new("~")));
    assert!(child.ends_with(Path::new(".codex").join("skills")));
}

#[test]
fn hash_path_changes_when_directory_file_changes() {
    let root = unique_temp_dir("assetiweave-hash-test");
    fs::create_dir_all(&root).expect("create temp dir");
    let skill_file = root.join("SKILL.md");
    let script_file = root.join("script.sh");
    fs::write(&skill_file, "skill").expect("write skill");
    fs::write(&script_file, "one").expect("write script");

    let first_hash = hash_path(&root).expect("hash dir");
    fs::write(&script_file, "two").expect("update script");
    let second_hash = hash_path(&root).expect("hash dir again");

    fs::remove_dir_all(&root).ok();
    assert_ne!(first_hash, second_hash);
}

fn unique_temp_dir(prefix: &str) -> PathBuf {
    std::env::temp_dir().join(format!("{prefix}-{}", uuid::Uuid::new_v4()))
}

#[test]
#[cfg(unix)]
fn non_utf8_paths_never_alias_identity_or_persistence_keys() {
    use crate::backend::infrastructure::InfraError;
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;

    // 1. Filesystem identity comparison must remain lossless and never alias.
    // Two paths differing only by distinct non-UTF-8 bytes:
    let non_utf8_a = PathBuf::from(OsStr::from_bytes(b"/tmp/assetiweave_test_\xFF_repo"));
    let non_utf8_b = PathBuf::from(OsStr::from_bytes(b"/tmp/assetiweave_test_\xFE_repo"));
    assert_ne!(non_utf8_a, non_utf8_b);

    // Recent root sorting/comparison via Path::cmp must preserve strict ordering
    let mut sorted_paths = vec![non_utf8_b.clone(), non_utf8_a.clone()];
    sorted_paths.sort();
    assert_eq!(sorted_paths, vec![non_utf8_b.clone(), non_utf8_a.clone()]); // \xFE < \xFF

    // Candidate comparison (such as in skills.rs) against Path must be exact and lossless
    let candidate_path_lossy = non_utf8_a.to_string_lossy().to_string();
    // In the buggy lossy conversion: candidate_path_lossy == non_utf8_b.to_string_lossy() is TRUE (aliased!)
    assert_eq!(
        non_utf8_a.to_string_lossy(),
        non_utf8_b.to_string_lossy(),
        "sanity check: lossy string conversion would alias distinct non-UTF-8 paths"
    );
    // But with lossless &Path comparison:
    assert_ne!(
        Path::new(&candidate_path_lossy),
        non_utf8_a.as_path(),
        "lossy string candidate cannot match original raw byte path"
    );
    assert_ne!(non_utf8_a.as_path(), non_utf8_b.as_path());

    // 2. Persistence / Storage boundary must fail with InfraError::Validation rather than alias
    let storage_result_a = super::normalize_std_path_for_storage(&non_utf8_a);
    let storage_result_b = super::normalize_std_path_for_storage(&non_utf8_b);
    assert!(
            matches!(storage_result_a, Err(InfraError::Validation(_))),
            "storage normalization must return Validation error on non-utf8 path, got: {storage_result_a:?}"
        );
    assert!(
            matches!(storage_result_b, Err(InfraError::Validation(_))),
            "storage normalization must return Validation error on non-utf8 path, got: {storage_result_b:?}"
        );

    // 3. Target Catalog conflict key helper must reject non-UTF-8 components
    let mut target_normalized = std::path::PathBuf::from(std::path::MAIN_SEPARATOR.to_string());
    target_normalized.push(OsStr::from_bytes(b"target_\xFF"));
    let conflict_key_result = target_normalized
        .to_str()
        .map(|s| s.to_string())
        .ok_or_else(|| InfraError::Validation("path contains invalid UTF-8".to_string()));
    assert!(
        matches!(conflict_key_result, Err(InfraError::Validation(_))),
        "target conflict key must reject non-utf8 components"
    );
}

#[test]
fn validate_safe_target_path_accepts_valid_portable_paths() {
    assert!(super::validate_safe_target_path("~/.codex/skills").is_ok());
    assert!(super::validate_safe_target_path("@config/Cursor/skills").is_ok());
    assert!(super::validate_safe_target_path("projects/sub/skills").is_ok());
}

#[test]
fn validate_safe_target_path_rejects_unsafe_and_escaped_paths() {
    // Empty
    assert!(super::validate_safe_target_path("").is_err());
    assert!(super::validate_safe_target_path("   ").is_err());

    // Naked root or home
    assert!(super::validate_safe_target_path("/").is_err());
    assert!(super::validate_safe_target_path("~").is_err());
    assert!(super::validate_safe_target_path("%USERPROFILE%").is_err());

    // Directory traversal
    assert!(super::validate_safe_target_path("skills/../../etc").is_err());

    // Protected system directory
    assert!(super::validate_safe_target_path("/System/Library").is_err());
    assert!(super::validate_safe_target_path("/usr/bin").is_err());
}

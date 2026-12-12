use std::path::Path;

use agent_contracts::{ProviderInstanceId, StorageLayout};

use super::*;

fn instance(id: &str) -> ProviderInstanceId {
    ProviderInstanceId::parse(id).expect("valid instance id")
}

fn resolve(root: &Path, id: &str, layout: StorageLayout) -> AntigravityInstanceDirectories {
    resolve_instance_directories(
        root,
        &root.join("accounts"),
        &root.join("native"),
        &instance(id),
        layout,
    )
    .expect("layout resolves")
}

#[test]
fn storage_key_is_deterministic_and_case_sensitive() {
    let key = instance_storage_key(&instance("antigravity-work"));
    assert_eq!(key.len(), 64);
    assert!(key.chars().all(|ch| ch.is_ascii_hexdigit()));
    assert_eq!(key, instance_storage_key(&instance("antigravity-work")));
    assert_ne!(key, instance_storage_key(&instance("ANTIGRAVITY-WORK")));
}

#[test]
fn an_overlay_profile_is_named_by_the_instance_id_under_accounts_root() {
    let root = Path::new("/tmp/asset-iweave-state");
    let first = resolve(root, "google-personal", StorageLayout::AuthOverlay);
    let second = resolve(root, "google-work", StorageLayout::AuthOverlay);

    assert_ne!(first.profile, second.profile);
    assert_ne!(first.runtime_temp, second.runtime_temp);
    // The ticket anchor: @local-data/provider-accounts/antigravity/<instance_id>.
    assert_eq!(first.profile, root.join("accounts").join("google-personal"));
    assert_eq!(second.profile, root.join("accounts").join("google-work"));
    // The overlay projects from the native home.
    assert_eq!(
        first.native_home.as_deref(),
        Some(root.join("native").as_path())
    );
    assert!(first.is_overlay());
    // The runtime temp prefix stays short for Windows' 260-character limit.
    assert!(first.runtime_temp.starts_with(root.join("antigravity-tmp")));
    assert_eq!(
        first
            .runtime_temp
            .file_name()
            .and_then(|name| name.to_str()),
        Some(&instance_storage_key(&instance("google-personal"))[..12])
    );
}

#[test]
fn the_profile_directory_is_no_longer_a_sha256_hash() {
    let root = Path::new("/state");
    let dirs = resolve(root, "google-personal", StorageLayout::AuthOverlay);
    assert_eq!(
        dirs.profile.file_name().and_then(|name| name.to_str()),
        Some("google-personal"),
        "the managed root must be readable and instance-scoped, not a hash"
    );
}

#[test]
fn acp_paths_stay_inside_the_instance_profile() {
    let dirs = resolve(Path::new("/state"), "work", StorageLayout::AuthOverlay);
    assert_eq!(dirs.acp_directory(), dirs.profile.join("antigravity-acp"));
    assert_eq!(
        dirs.token_path(),
        dirs.profile.join("antigravity-acp").join("acp_token.json")
    );
    assert_eq!(
        dirs.cli_token_path(),
        dirs.profile
            .join("antigravity-acp")
            .join("antigravity-oauth-token")
    );
    assert_eq!(
        dirs.settings_path(),
        dirs.profile.join("antigravity-acp").join("settings.json")
    );
}

#[test]
fn native_primary_reuses_the_native_home_and_never_projects() {
    let root = Path::new("/state");
    let dirs = resolve(root, "work", StorageLayout::NativePrimary);
    assert_eq!(dirs.profile, root.join("native"));
    assert_eq!(
        dirs.acp_directory(),
        root.join("native").join("antigravity-acp")
    );
    assert!(
        dirs.native_home.is_none(),
        "a native-primary profile is the native home; nothing may be projected or chmod-ed"
    );
    assert!(!dirs.is_overlay());
    assert!(
        dirs.runtime_temp.starts_with(root),
        "only the runtime temp directory stays inside app state"
    );
}

#[test]
fn the_isolated_data_layout_is_refused() {
    let error = resolve_instance_directories(
        Path::new("/state"),
        Path::new("/state/accounts"),
        Path::new("/state/native"),
        &instance("work"),
        StorageLayout::IsolatedData,
    )
    .expect_err("isolated data has no Antigravity meaning");
    assert!(
        matches!(error, ProviderError::Validation { .. }),
        "unexpected error: {error:?}"
    );
}

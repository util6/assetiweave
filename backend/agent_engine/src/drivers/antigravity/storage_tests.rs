use std::path::Path;

use agent_contracts::{ProviderInstanceId, StorageLayout};

use super::*;

fn instance(id: &str) -> ProviderInstanceId {
    ProviderInstanceId::parse(id).expect("valid instance id")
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
fn t3_isolated_layout_places_every_instance_under_its_own_hash() {
    let root = Path::new("/tmp/asset-iweave-state");
    let first = resolve_instance_directories(
        root,
        &instance("google-personal"),
        StorageLayout::AuthOverlay,
    )
    .expect("layout resolves");
    let second =
        resolve_instance_directories(root, &instance("google-work"), StorageLayout::AuthOverlay)
            .expect("layout resolves");

    assert_ne!(first.profile, second.profile);
    assert_ne!(first.runtime_temp, second.runtime_temp);
    assert!(first
        .profile
        .starts_with(root.join("providers").join("antigravity")));
    assert!(first.runtime_temp.starts_with(root.join("antigravity-tmp")));
    assert_eq!(
        first.profile.file_name().and_then(|name| name.to_str()),
        Some(instance_storage_key(&instance("google-personal")).as_str())
    );
    // The runtime temp prefix is the first 12 hash characters.
    assert_eq!(
        first
            .runtime_temp
            .file_name()
            .and_then(|name| name.to_str()),
        Some(&instance_storage_key(&instance("google-personal"))[..12])
    );
}

#[test]
fn acp_paths_stay_inside_the_instance_profile() {
    let dirs = resolve_instance_directories(
        Path::new("/state"),
        &instance("work"),
        StorageLayout::AuthOverlay,
    )
    .expect("layout resolves");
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
fn native_primary_layout_reuses_the_host_gemini_home() {
    let dirs = resolve_instance_directories(
        Path::new("/state"),
        &instance("work"),
        StorageLayout::NativePrimary,
    )
    .expect("native primary resolves");
    let home = dirs::home_dir().expect("host home");
    assert_eq!(dirs.profile, home.join(".gemini"));
    assert_eq!(
        dirs.acp_directory(),
        home.join(".gemini").join("antigravity-acp")
    );
    assert!(
        dirs.runtime_temp.starts_with(Path::new("/state")),
        "only the runtime temp directory stays inside app state"
    );
}

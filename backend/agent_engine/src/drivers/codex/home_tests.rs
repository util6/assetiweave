use std::fs;

use agent_contracts::{DriverKind, PortablePath, ProviderInstanceConfig, ProviderInstanceId};
use tempfile::tempdir;

use super::*;

fn config(shared: &std::path::Path, shadow: Option<&std::path::Path>) -> ProviderInstanceConfig {
    let mut config = ProviderInstanceConfig::new(
        ProviderInstanceId::parse("codex-work").expect("id"),
        DriverKind::Codex,
    );
    config.shared_home_dir =
        Some(PortablePath::parse(shared.to_string_lossy()).expect("shared path"));
    if let Some(shadow) = shadow {
        config.isolated_dir =
            Some(PortablePath::parse(shadow.to_string_lossy()).expect("shadow path"));
    }
    config
}

#[test]
fn overlay_projects_shared_entries_and_isolates_auth() {
    let temp = tempdir().expect("temp");
    let shared = temp.path().join("shared");
    let shadow = temp.path().join("shadow");
    fs::create_dir_all(shared.join("sessions")).expect("shared sessions");
    fs::create_dir_all(&shadow).expect("shadow");
    fs::write(shared.join("config.toml"), "model = \"gpt\"").expect("config");
    fs::write(shared.join("auth.json"), "shared-token").expect("shared auth");
    fs::write(shadow.join("auth.json"), "shadow-token").expect("shadow auth");

    let layout = resolve_codex_home_layout(&config(&shared, Some(&shadow)), temp.path());
    assert_eq!(layout.mode, CodexHomeMode::AuthOverlay);
    assert_eq!(layout.process_home(), shadow.as_path());
    materialize_codex_shadow_home(&layout).expect("materialize");

    let sessions = shadow.join("sessions");
    assert!(fs::symlink_metadata(&sessions)
        .expect("sessions link")
        .file_type()
        .is_symlink());
    assert!(fs::symlink_metadata(shadow.join("config.toml"))
        .expect("config link")
        .file_type()
        .is_symlink());
    assert!(!fs::symlink_metadata(shadow.join("auth.json"))
        .expect("auth")
        .file_type()
        .is_symlink());
    assert_eq!(
        fs::read_to_string(shadow.join("auth.json")).expect("auth"),
        "shadow-token"
    );
    assert!(fs::symlink_metadata(shadow.join("logs"))
        .expect("logs link")
        .file_type()
        .is_symlink());
}

#[test]
fn copied_shadow_directory_is_rejected() {
    let temp = tempdir().expect("temp");
    let shared = temp.path().join("shared");
    let shadow = temp.path().join("shadow");
    fs::create_dir_all(shared.join("sessions")).expect("shared");
    fs::create_dir_all(shadow.join("sessions")).expect("copied sessions");

    let layout = resolve_codex_home_layout(&config(&shared, Some(&shadow)), temp.path());
    let error = materialize_codex_shadow_home(&layout).expect_err("copied shadow must fail");
    let message = error.to_string();
    assert!(message.contains("copied CODEX_HOME"), "{message}");
    assert!(message.contains("sessions"), "{message}");
}

#[test]
fn symlinked_auth_is_rejected() {
    let temp = tempdir().expect("temp");
    let shared = temp.path().join("shared");
    let shadow = temp.path().join("shadow");
    fs::create_dir_all(&shared).expect("shared");
    fs::create_dir_all(&shadow).expect("shadow");
    fs::write(shared.join("auth.json"), "shared").expect("auth");
    create_symlink(&shared.join("auth.json"), &shadow.join("auth.json")).expect("symlink");

    let layout = resolve_codex_home_layout(&config(&shared, Some(&shadow)), temp.path());
    let error = materialize_codex_shadow_home(&layout).expect_err("auth symlink must fail");
    assert!(matches!(
        error,
        CodexHomeError::PrivateEntrySymlink { entry, .. } if entry == "auth.json"
    ));
}

#[test]
fn direct_layout_is_fully_isolated() {
    let temp = tempdir().expect("temp");
    let isolated = temp.path().join("isolated");
    let mut instance = config(&temp.path().join("ignored"), None);
    instance.shared_home_dir = None;
    instance.isolated_dir = Some(PortablePath::parse(isolated.to_string_lossy()).expect("path"));

    let layout = resolve_codex_home_layout(&instance, temp.path());
    assert_eq!(layout.mode, CodexHomeMode::Direct);
    assert_eq!(layout.process_home(), isolated.as_path());
    assert_eq!(layout.effective_home, None);
}

#[test]
fn overlay_launch_args_override_bundled_marketplace() {
    let temp = tempdir().expect("temp");
    let layout = resolve_codex_home_layout(
        &config(
            &temp.path().join("shared"),
            Some(&temp.path().join("shadow")),
        ),
        temp.path(),
    );
    let args = codex_home_launch_args(&layout);
    assert_eq!(args[0], "-c");
    assert!(args[1].contains("marketplaces.openai-bundled.source"));
    assert!(args[1].contains(".tmp/bundled-marketplaces/openai-bundled"));
    assert!(codex_home_launch_args(&CodexHomeLayout {
        mode: CodexHomeMode::Direct,
        shared_home: temp.path().join("direct"),
        effective_home: None,
        continuation_key: "codex:home:direct".to_string(),
    })
    .is_empty());
}

#[test]
fn shared_home_instances_can_switch_accounts_in_place() {
    let temp = tempdir().expect("temp");
    let shared = temp.path().join("shared");
    let work = temp.path().join("work");
    let personal = temp.path().join("personal");
    let work_layout = resolve_codex_home_layout(&config(&shared, Some(&work)), temp.path());
    let personal_layout = resolve_codex_home_layout(&config(&shared, Some(&personal)), temp.path());
    assert!(work_layout.is_in_place_compatible_with(&personal_layout));

    let other_shared = temp.path().join("other");
    let other = resolve_codex_home_layout(&config(&other_shared, Some(&personal)), temp.path());
    assert!(!work_layout.is_in_place_compatible_with(&other));
}

#[test]
fn portable_anchors_expand_under_host_home() {
    let home = std::path::Path::new("/Users/example");
    assert_eq!(
        expand_portable_path("~/.codex", home),
        std::path::PathBuf::from("/Users/example/.codex")
    );
    assert_eq!(
        expand_portable_path("@local-data/codex/work", home),
        std::path::PathBuf::from("/Users/example/.assetiweave/local-data/codex/work")
    );
}

#[cfg(unix)]
#[test]
fn the_shadow_home_is_private_and_the_shared_home_is_left_alone() {
    use std::os::unix::fs::PermissionsExt as _;

    let temp = tempdir().expect("temp");
    let shared = temp.path().join("shared");
    let shadow = temp.path().join("shadow");
    // A pre-existing vendor home with the user's own mode must never be chmod-ed.
    fs::create_dir_all(&shared).expect("shared");
    fs::set_permissions(&shared, fs::Permissions::from_mode(0o755)).expect("shared mode");

    let layout = resolve_codex_home_layout(&config(&shared, Some(&shadow)), temp.path());
    materialize_codex_shadow_home(&layout).expect("materialize");

    let shadow_mode = fs::metadata(&shadow)
        .expect("shadow meta")
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(
        shadow_mode, 0o700,
        "the managed shadow home must be private"
    );

    let shared_mode = fs::metadata(&shared)
        .expect("shared meta")
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(
        shared_mode, 0o755,
        "the vendor's own home must not be chmod-ed by us"
    );
}

#[cfg(unix)]
#[test]
fn a_shadow_home_replaced_by_a_link_is_refused() {
    let temp = tempdir().expect("temp");
    let shared = temp.path().join("shared");
    let elsewhere = temp.path().join("elsewhere");
    let shadow = temp.path().join("shadow");
    fs::create_dir_all(&shared).expect("shared");
    fs::create_dir_all(&elsewhere).expect("elsewhere");
    std::os::unix::fs::symlink(&elsewhere, &shadow).expect("plant link");

    let layout = resolve_codex_home_layout(&config(&shared, Some(&shadow)), temp.path());
    let error = materialize_codex_shadow_home(&layout)
        .expect_err("a linked managed directory must be refused");
    assert!(
        matches!(error, CodexHomeError::ManagedDirectoryNotPrivate { .. }),
        "unexpected error: {error:?}"
    );
}

#[test]
fn an_instance_owned_config_toml_survives_the_projection() {
    let temp = tempdir().expect("temp");
    let shared = temp.path().join("shared");
    let shadow = temp.path().join("shadow");
    fs::create_dir_all(&shared).expect("shared");
    fs::write(shared.join("config.toml"), "model = \"gpt-5\"\n").expect("native config");
    fs::create_dir_all(&shadow).expect("shadow");
    // A gateway instance owns its own `config.toml` so it can declare a dedicated
    // `model_providers` entry without touching the user's `~/.codex/config.toml`.
    fs::write(
        shadow.join("config.toml"),
        "[model_providers.\"custom:gw\"]\nwire_api = \"responses\"\n",
    )
    .expect("instance config");

    let layout = resolve_codex_home_layout(&config(&shared, Some(&shadow)), temp.path());
    materialize_codex_shadow_home(&layout).expect("materialize");

    let instance_config = fs::read_to_string(shadow.join("config.toml")).expect("read");
    assert!(
        instance_config.contains("custom:gw"),
        "the instance's own gateway config must never be replaced by a symlink"
    );
    assert!(
        fs::symlink_metadata(shadow.join("config.toml"))
            .expect("meta")
            .file_type()
            .is_file(),
        "it must stay a real file"
    );
}

#[test]
fn a_missing_config_toml_is_still_projected_from_the_shared_home() {
    let temp = tempdir().expect("temp");
    let shared = temp.path().join("shared");
    let shadow = temp.path().join("shadow");
    fs::create_dir_all(&shared).expect("shared");
    fs::write(shared.join("config.toml"), "model = \"gpt-5\"\n").expect("native config");

    let layout = resolve_codex_home_layout(&config(&shared, Some(&shadow)), temp.path());
    materialize_codex_shadow_home(&layout).expect("materialize");

    #[cfg(unix)]
    assert!(fs::symlink_metadata(shadow.join("config.toml"))
        .expect("meta")
        .file_type()
        .is_symlink());
}

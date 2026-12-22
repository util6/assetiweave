use std::path::Path;

use agent_contracts::{DriverKind, PortablePath, ProviderInstanceConfig, ProviderInstanceId};

use super::*;

fn config(instance: &str) -> ProviderInstanceConfig {
    ProviderInstanceConfig::new(
        ProviderInstanceId::parse(instance).expect("instance"),
        DriverKind::CodeBuddy,
    )
}

fn host_home() -> tempfile::TempDir {
    tempfile::tempdir().expect("home")
}

#[test]
fn anchors_expand_under_dot_assetiweave() {
    let home = Path::new("/Users/host");
    assert_eq!(
        expand_portable_path("@local-data/x", home),
        Path::new("/Users/host/.assetiweave/local-data/x")
    );
    assert_eq!(
        expand_portable_path("@config", home),
        Path::new("/Users/host/.assetiweave/config")
    );
    assert_eq!(
        expand_portable_path("~/a", home),
        Path::new("/Users/host/a")
    );
    assert_eq!(
        expand_portable_path("/abs/path", home),
        Path::new("/abs/path")
    );
}

#[test]
fn default_layout_keeps_native_sign_in_and_managed_overlay() {
    let home = host_home();
    let layout = resolve_codebuddy_home_layout(&config("alpha"), home.path());
    assert_eq!(layout.native_config_dir, home.path().join(".codebuddy"));
    assert_eq!(
        layout.overlay_dir,
        home.path()
            .join(".assetiweave/local-data/provider-accounts/codebuddy/alpha")
    );
    assert_ne!(layout.overlay_dir, layout.native_config_dir);
}

#[test]
fn explicit_directories_are_honored() {
    let home = host_home();
    let mut cfg = config("alpha");
    cfg.shared_home_dir = Some(PortablePath::parse("~/.codebuddy-cn").expect("path"));
    cfg.isolated_dir = Some(PortablePath::parse("@local-data/overlay-alpha").expect("path"));
    let layout = resolve_codebuddy_home_layout(&cfg, home.path());
    assert_eq!(layout.native_config_dir, home.path().join(".codebuddy-cn"));
    assert_eq!(
        layout.overlay_dir,
        home.path().join(".assetiweave/local-data/overlay-alpha")
    );
}

#[test]
fn two_instances_share_native_but_never_the_overlay() {
    let home = host_home();
    let alpha = resolve_codebuddy_home_layout(&config("alpha"), home.path());
    let beta = resolve_codebuddy_home_layout(&config("beta"), home.path());
    assert_eq!(alpha.native_config_dir, beta.native_config_dir);
    assert_ne!(alpha.overlay_dir, beta.overlay_dir);
    assert!(alpha.is_in_place_compatible_with(&beta));
}

#[test]
fn overlay_symlinks_native_projects_and_skills() {
    let home = host_home();
    let layout = resolve_codebuddy_home_layout(&config("alpha"), home.path());
    materialize_codebuddy_overlay(&layout).expect("materialize");

    for entry in PROJECTED_NATIVE_ENTRIES {
        let link = layout.overlay_dir.join(entry);
        let metadata = std::fs::symlink_metadata(&link).expect("stat");
        assert!(
            metadata.file_type().is_symlink(),
            "{entry} must be a symlink"
        );
        assert_eq!(
            std::fs::read_link(&link).expect("read link"),
            layout.native_config_dir.join(entry)
        );
    }
    // The machine's default sign-in directory is untouched: no credential file was written.
    assert!(!layout.native_config_dir.join("auth.json").exists());
}

#[test]
fn materialize_is_idempotent() {
    let home = host_home();
    let layout = resolve_codebuddy_home_layout(&config("alpha"), home.path());
    materialize_codebuddy_overlay(&layout).expect("first");
    materialize_codebuddy_overlay(&layout).expect("second");
}

#[test]
fn copied_overlay_entry_is_a_structured_conflict() {
    let home = host_home();
    let layout = resolve_codebuddy_home_layout(&config("alpha"), home.path());
    std::fs::create_dir_all(&layout.overlay_dir).expect("overlay");
    std::fs::create_dir_all(layout.overlay_dir.join("projects")).expect("copied dir");

    let error = materialize_codebuddy_overlay(&layout).expect_err("must refuse");
    assert!(
        matches!(error, CodeBuddyHomeError::EntryConflict { ref entry, .. } if entry == "projects"),
        "unexpected error: {error}"
    );
}

#[cfg(unix)]
#[test]
fn symlinked_private_credential_is_rejected() {
    let home = host_home();
    let layout = resolve_codebuddy_home_layout(&config("alpha"), home.path());
    materialize_codebuddy_overlay(&layout).expect("materialize");
    let elsewhere = home.path().join("stolen-auth.json");
    std::fs::write(&elsewhere, "{}").expect("write");
    std::os::unix::fs::symlink(&elsewhere, layout.overlay_dir.join("auth.json")).expect("link");

    let error = materialize_codebuddy_overlay(&layout).expect_err("must refuse");
    assert!(
        matches!(error, CodeBuddyHomeError::PrivateEntrySymlink { .. }),
        "unexpected error: {error}"
    );
}

#[test]
fn overlay_must_differ_from_native() {
    let home = host_home();
    let mut cfg = config("alpha");
    cfg.isolated_dir = Some(PortablePath::parse("~/.codebuddy").expect("path"));
    let layout = resolve_codebuddy_home_layout(&cfg, home.path());
    let error = materialize_codebuddy_overlay(&layout).expect_err("must refuse");
    assert!(matches!(error, CodeBuddyHomeError::PathConflict { .. }));
}

#[cfg(unix)]
#[test]
fn the_overlay_is_private_and_the_native_config_dir_is_left_alone() {
    use std::os::unix::fs::PermissionsExt as _;

    let temp = tempfile::tempdir().expect("temp");
    let native = temp.path().join("native");
    let overlay = temp.path().join("overlay");
    std::fs::create_dir_all(&native).expect("native");
    std::fs::set_permissions(&native, std::fs::Permissions::from_mode(0o755)).expect("native mode");

    let layout = CodeBuddyHomeLayout {
        mode: CodeBuddyHomeMode::AuthOverlay,
        native_config_dir: native.clone(),
        overlay_dir: overlay.clone(),
        continuation_key: "codebuddy:home:test".to_string(),
    };
    materialize_codebuddy_overlay(&layout).expect("materialize");

    let overlay_mode = std::fs::metadata(&overlay)
        .expect("overlay meta")
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(overlay_mode, 0o700, "the managed overlay must be private");

    let native_mode = std::fs::metadata(&native)
        .expect("native meta")
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(
        native_mode, 0o755,
        "the vendor's own config dir must not be chmod-ed by us"
    );
}

#[cfg(unix)]
#[test]
fn an_overlay_replaced_by_a_link_is_refused() {
    let temp = tempfile::tempdir().expect("temp");
    let native = temp.path().join("native");
    let elsewhere = temp.path().join("elsewhere");
    let overlay = temp.path().join("overlay");
    std::fs::create_dir_all(&native).expect("native");
    std::fs::create_dir_all(&elsewhere).expect("elsewhere");
    std::os::unix::fs::symlink(&elsewhere, &overlay).expect("plant link");

    let layout = CodeBuddyHomeLayout {
        mode: CodeBuddyHomeMode::AuthOverlay,
        native_config_dir: native,
        overlay_dir: overlay,
        continuation_key: "codebuddy:home:test".to_string(),
    };
    let error = materialize_codebuddy_overlay(&layout)
        .expect_err("a linked managed overlay must be refused");
    assert!(
        matches!(error, CodeBuddyHomeError::ManagedDirectoryNotPrivate { .. }),
        "unexpected error: {error:?}"
    );
}

#[test]
fn native_primary_uses_direct_mode_and_skips_overlay_materialization() {
    let home = host_home();
    let mut cfg = config("codebuddy");
    cfg.storage_layout = StorageLayout::NativePrimary;
    let layout = resolve_codebuddy_home_layout(&cfg, home.path());
    assert_eq!(layout.mode, CodeBuddyHomeMode::Direct);
    assert_eq!(layout.overlay_dir, layout.native_config_dir);
    materialize_codebuddy_overlay(&layout).expect("direct mode is a no-op");
    assert!(!layout.native_config_dir.exists());
}

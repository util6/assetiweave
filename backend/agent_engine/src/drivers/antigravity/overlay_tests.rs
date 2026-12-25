use std::fs;

use super::*;

fn temp() -> tempfile::TempDir {
    tempfile::tempdir().expect("temp")
}

fn is_symlink(path: &Path) -> bool {
    fs::symlink_metadata(path)
        .expect("metadata")
        .file_type()
        .is_symlink()
}

/// A private entry is never projected: it is absent until this instance signs in, and a symlink
/// there is refused outright.
fn is_never_a_symlink(path: &Path) -> bool {
    !fs::symlink_metadata(path)
        .map(|metadata| metadata.file_type().is_symlink())
        .unwrap_or(false)
}

#[test]
fn the_overlay_projects_shared_entries_and_keeps_credentials_local() {
    let dir = temp();
    let native = dir.path().join("native");
    let overlay = dir.path().join("overlay");
    fs::create_dir_all(native.join("antigravity/brain")).expect("native brain");
    fs::create_dir_all(native.join("antigravity-acp/brain")).expect("native acp brain");
    fs::create_dir_all(native.join("antigravity-acp/conversations")).expect("native acp convs");
    fs::write(native.join("oauth_creds.json"), "native-creds").expect("native creds");
    fs::write(native.join("google_accounts.json"), "native-accounts").expect("native accounts");
    fs::write(native.join("settings.json"), "{}").expect("native settings");
    fs::write(
        native.join("antigravity-acp/acp_token.json"),
        "native-token",
    )
    .expect("native token");

    materialize_antigravity_overlay(&native, &overlay).expect("materialize");

    // Root shared entries are single-layer direct symlinks.
    for entry in [
        "skills",
        "antigravity",
        "antigravity-cli",
        "antigravity-ide",
        "settings.json",
    ] {
        assert!(
            is_symlink(&overlay.join(entry)),
            "{entry} must be a symlink"
        );
    }
    // Root credentials are never projected: they are absent until this instance signs in, and a
    // symlink there is refused outright.
    for entry in ["oauth_creds.json", "google_accounts.json"] {
        assert!(
            is_never_a_symlink(&overlay.join(entry)),
            "{entry} must never be a symlink into the native home"
        );
    }
    // `antigravity-acp` is a real directory, with only its shared children projected.
    assert!(!is_symlink(&overlay.join("antigravity-acp")));
    assert!(is_symlink(&overlay.join("antigravity-acp/brain")));
    assert!(is_symlink(&overlay.join("antigravity-acp/conversations")));
    assert!(is_never_a_symlink(
        &overlay.join("antigravity-acp/acp_token.json")
    ));
}

#[test]
fn the_overlay_must_differ_from_the_native_home() {
    let dir = temp();
    let native = dir.path().join("native");
    fs::create_dir_all(&native).expect("native");
    let error = materialize_antigravity_overlay(&native, &native)
        .expect_err("an overlay equal to the native home must be refused");
    assert!(
        matches!(error, AntigravityOverlayError::PathConflict { .. }),
        "unexpected error: {error:?}"
    );
}

#[test]
fn a_copied_overlay_directory_is_a_structured_conflict() {
    let dir = temp();
    let native = dir.path().join("native");
    let overlay = dir.path().join("overlay");
    fs::create_dir_all(native.join("skills")).expect("native skills");
    // A previous run (or the user) copied the native home into the overlay.
    fs::create_dir_all(overlay.join("skills")).expect("copied skills");

    let error = materialize_antigravity_overlay(&native, &overlay)
        .expect_err("a copied home must be refused");
    assert!(
        matches!(error, AntigravityOverlayError::EntryConflict { .. }),
        "unexpected error: {error:?}"
    );
}

#[test]
fn a_copied_acp_directory_is_a_structured_conflict() {
    let dir = temp();
    let native = dir.path().join("native");
    let overlay = dir.path().join("overlay");
    fs::create_dir_all(native.join("antigravity-acp/brain")).expect("native acp");
    fs::create_dir_all(overlay.join("antigravity-acp/brain")).expect("copied acp brain");

    let error = materialize_antigravity_overlay(&native, &overlay)
        .expect_err("a copied acp entry must be refused");
    assert!(
        matches!(error, AntigravityOverlayError::EntryConflict { .. }),
        "unexpected error: {error:?}"
    );
}

#[cfg(unix)]
#[test]
fn a_symlinked_root_credential_is_refused() {
    let dir = temp();
    let native = dir.path().join("native");
    let overlay = dir.path().join("overlay");
    fs::create_dir_all(&native).expect("native");
    fs::create_dir_all(&overlay).expect("overlay");
    fs::write(native.join("oauth_creds.json"), "native-creds").expect("native creds");
    std::os::unix::fs::symlink(
        native.join("oauth_creds.json"),
        overlay.join("oauth_creds.json"),
    )
    .expect("plant link");

    let error = materialize_antigravity_overlay(&native, &overlay)
        .expect_err("a linked credential must be refused");
    assert!(
        matches!(error, AntigravityOverlayError::PrivateEntrySymlink { .. }),
        "unexpected error: {error:?}"
    );
}

#[cfg(unix)]
#[test]
fn a_symlinked_acp_token_is_refused() {
    let dir = temp();
    let native = dir.path().join("native");
    let overlay = dir.path().join("overlay");
    fs::create_dir_all(native.join("antigravity-acp")).expect("native acp");
    fs::create_dir_all(overlay.join("antigravity-acp")).expect("overlay acp");
    fs::write(native.join("antigravity-acp/acp_token.json"), "native").expect("native token");
    std::os::unix::fs::symlink(
        native.join("antigravity-acp/acp_token.json"),
        overlay.join("antigravity-acp/acp_token.json"),
    )
    .expect("plant link");

    let error = materialize_antigravity_overlay(&native, &overlay)
        .expect_err("a linked token must be refused");
    assert!(
        matches!(error, AntigravityOverlayError::PrivateEntrySymlink { .. }),
        "unexpected error: {error:?}"
    );
}

#[cfg(unix)]
#[test]
fn the_overlay_is_private_and_the_native_home_is_left_alone() {
    use std::os::unix::fs::PermissionsExt as _;

    let dir = temp();
    let native = dir.path().join("native");
    let overlay = dir.path().join("overlay");
    fs::create_dir_all(&native).expect("native");
    fs::set_permissions(&native, fs::Permissions::from_mode(0o755)).expect("native mode");

    materialize_antigravity_overlay(&native, &overlay).expect("materialize");

    let overlay_mode = fs::metadata(&overlay)
        .expect("overlay")
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(overlay_mode, 0o700, "the managed overlay must be private");
    let acp_mode = fs::metadata(overlay.join("antigravity-acp"))
        .expect("acp")
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(acp_mode, 0o700, "the acp directory holds the tokens");
    let native_mode = fs::metadata(&native).expect("native").permissions().mode() & 0o777;
    assert_eq!(
        native_mode, 0o755,
        "the vendor's own home must not be chmod-ed by us"
    );
}

#[cfg(unix)]
#[test]
fn an_overlay_replaced_by_a_link_is_refused() {
    let dir = temp();
    let native = dir.path().join("native");
    let elsewhere = dir.path().join("elsewhere");
    let overlay = dir.path().join("overlay");
    fs::create_dir_all(&native).expect("native");
    fs::create_dir_all(&elsewhere).expect("elsewhere");
    std::os::unix::fs::symlink(&elsewhere, &overlay).expect("plant link");

    let error = materialize_antigravity_overlay(&native, &overlay)
        .expect_err("a linked overlay must be refused");
    assert!(
        matches!(
            error,
            AntigravityOverlayError::ManagedDirectoryNotPrivate { .. }
        ),
        "unexpected error: {error:?}"
    );
}

#[test]
fn materializing_twice_is_idempotent() {
    let dir = temp();
    let native = dir.path().join("native");
    let overlay = dir.path().join("overlay");
    fs::create_dir_all(native.join("antigravity")).expect("native");

    materialize_antigravity_overlay(&native, &overlay).expect("first");
    materialize_antigravity_overlay(&native, &overlay).expect("second must be a no-op");
    assert!(is_symlink(&overlay.join("antigravity")));
}

#[cfg(unix)]
#[test]
fn newly_privatized_root_symlinks_to_native_home_are_healed() {
    let dir = temp();
    let native = dir.path().join("native");
    let overlay = dir.path().join("overlay");
    fs::create_dir_all(&native).expect("native");
    fs::create_dir_all(&overlay).expect("overlay");
    for name in [
        "jetski-standalone-oauth-token",
        "antigravity-unified-session",
        "oauth_creds.json.bak",
        "google_accounts.json.bak",
    ] {
        fs::write(native.join(name), "native-secret").expect("native secret");
        std::os::unix::fs::symlink(native.join(name), overlay.join(name)).expect("legacy link");
    }

    materialize_antigravity_overlay(&native, &overlay).expect("heals legacy symlinks");
    for name in [
        "jetski-standalone-oauth-token",
        "antigravity-unified-session",
        "oauth_creds.json.bak",
        "google_accounts.json.bak",
    ] {
        assert!(
            !overlay.join(name).exists(),
            "{name} symlink must be removed"
        );
    }
}

#[cfg(unix)]
#[test]
fn acp_runtime_directories_are_not_projected_and_legacy_symlinks_are_healed() {
    let dir = temp();
    let native = dir.path().join("native");
    let overlay = dir.path().join("overlay");
    let native_acp = native.join("antigravity-acp");
    let overlay_acp = overlay.join("antigravity-acp");
    fs::create_dir_all(&native_acp).expect("native acp");
    fs::create_dir_all(&overlay_acp).expect("overlay acp");
    for name in ["daemon", "log", "cache", "crashes"] {
        fs::create_dir_all(native_acp.join(name)).expect("native runtime dir");
        std::os::unix::fs::symlink(native_acp.join(name), overlay_acp.join(name))
            .expect("legacy runtime link");
    }

    materialize_antigravity_overlay(&native, &overlay).expect("heals runtime symlinks");
    for name in ["daemon", "log", "cache", "crashes"] {
        assert!(
            fs::symlink_metadata(overlay_acp.join(name)).is_err(),
            "{name} legacy symlink must be removed and never re-projected"
        );
    }
}

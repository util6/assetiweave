use super::*;

fn write_exec(path: &Path, content: &[u8]) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).expect("create parent dir");
    }
    fs::write(path, content).expect("write binary");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).expect("chmod 755");
    }
}

#[test]
fn atomic_install_is_idempotent_and_overwrites_on_sha_drift() {
    let root = tempfile::tempdir().expect("tempdir");
    let source = root.path().join("bundled").join(executable_name(CLI_ALIAS));
    let install_dir = root.path().join("bin");

    write_exec(&source, b"aiwc-v1");
    let (target, sha1, updated1) =
        install_binary_atomic(&source, &install_dir).expect("first install");
    assert!(updated1);
    assert!(platform::is_executable(&target));
    assert_eq!(fs::read(&target).expect("read installed"), b"aiwc-v1");

    let (_target2, sha2, updated2) =
        install_binary_atomic(&source, &install_dir).expect("idempotent install");
    assert!(!updated2);
    assert_eq!(sha1, sha2);

    // Overwrite when bundled SHA changes (including overwriting prior standalone binary).
    write_exec(&source, b"aiwc-v2");
    let (_target3, sha3, updated3) =
        install_binary_atomic(&source, &install_dir).expect("upgrade install");
    assert!(updated3);
    assert_ne!(sha1, sha3);
    assert_eq!(fs::read(&target).expect("read upgraded"), b"aiwc-v2");

    // Removing source (like unmounting a Linux AppImage) keeps installed copy working.
    fs::remove_file(&source).expect("remove ephemeral source");
    assert!(platform::is_executable(&target));
    assert_eq!(fs::read(&target).expect("read surviving copy"), b"aiwc-v2");

    #[cfg(unix)]
    {
        let legacy = install_dir.join(LEGACY_CLI_NAME);
        assert!(fs::symlink_metadata(&legacy)
            .expect("legacy symlink")
            .file_type()
            .is_symlink());
        assert_eq!(
            fs::read_link(&legacy).expect("readlink"),
            PathBuf::from(CLI_ALIAS)
        );
    }
}

#[test]
fn sync_on_startup_configures_path_once_and_preserves_flag_across_updates() {
    let root = tempfile::tempdir().expect("tempdir");
    let resource_dir = root.path().join("resources");
    let bundled = resource_dir.join(TOOL_DIR).join(executable_name(CLI_ALIAS));
    let install_dir = root.path().join("bin");
    let home_dir = root.path().join("home");
    write_exec(&bundled, b"desktop-v1");

    #[cfg(not(windows))]
    let empty_shell = platform::ShellPath::from_path("/usr/bin:/bin");
    #[cfg(windows)]
    let empty_shell = platform::ShellPath::default();

    let mut path_writes = 0usize;
    let first = sync_on_startup_at(
        &resource_dir,
        &install_dir,
        Some(&home_dir),
        &empty_shell,
        |_dir, _shell| {
            path_writes += 1;
            Ok(())
        },
    )
    .expect("first startup sync");
    assert!(first.bundled_found);
    assert!(first.binary_updated);
    assert!(first.path_configured_now);
    assert_eq!(path_writes, 1);

    let meta = read_metadata(&home_dir).expect("metadata written");
    assert_eq!(meta.managed_by, CliManagedBy::Desktop);
    assert!(meta.path_auto_configured_once);
    assert_eq!(meta.installed_version, env!("CARGO_PKG_VERSION"));

    // Subsequent startup with updated binary overwrites binary without re-writing PATH.
    write_exec(&bundled, b"desktop-v2");
    let second = sync_on_startup_at(
        &resource_dir,
        &install_dir,
        Some(&home_dir),
        &empty_shell,
        |_dir, _shell| {
            path_writes += 1;
            Ok(())
        },
    )
    .expect("second startup sync");
    assert!(second.binary_updated);
    assert!(!second.path_configured_now);
    assert_eq!(path_writes, 1);
    assert_eq!(
        fs::read(install_dir.join(executable_name(CLI_ALIAS))).expect("updated binary"),
        b"desktop-v2"
    );
    assert!(
        read_metadata(&home_dir)
            .expect("updated metadata")
            .path_auto_configured_once
    );
}

#[cfg(not(windows))]
#[test]
fn status_reports_shadowed_by_and_update_available() {
    let root = tempfile::tempdir().expect("tempdir");
    let resource_dir = root.path().join("resources");
    let install_dir = root.path().join("install-bin");
    let shadow_dir = root.path().join("shadow-bin");
    let home_dir = root.path().join("home");

    write_exec(&resource_dir.join(TOOL_DIR).join(CLI_ALIAS), b"bundled-v2");
    write_exec(&install_dir.join(CLI_ALIAS), b"installed-v1");
    write_exec(&shadow_dir.join(CLI_ALIAS), b"other-aiwc");

    let path_str = format!("{}:{}", shadow_dir.display(), install_dir.display());
    let shell = platform::ShellPath::from_path(path_str);
    let status = build_status_at(&resource_dir, &install_dir, Some(&home_dir), &shell);
    assert!(status.bundled);
    assert!(status.installed);
    assert!(status.update_available);
    assert!(!status.path_configured);
    assert_eq!(
        status.shadowed_by.as_deref(),
        Some(shadow_dir.join(CLI_ALIAS).to_string_lossy().as_ref())
    );
    assert!(status.bundled_engine_path.is_none());
    assert_eq!(
        status.bundled_version.as_deref(),
        Some(env!("CARGO_PKG_VERSION"))
    );
}

#[cfg(not(windows))]
#[test]
fn unix_shell_profile_updates_are_idempotent_for_zsh_bash_and_fish() {
    let root = tempfile::tempdir().expect("tempdir");
    let home = root.path();
    let local_bin = home.join(".local").join("bin");

    // zsh: writes .zprofile and existing .zshrc once.
    fs::write(home.join(".zshrc"), "# user zshrc\n").expect("seed zshrc");
    platform::add_to_path_at(home, "zsh", None, &local_bin).expect("zsh first");
    platform::add_to_path_at(home, "zsh", None, &local_bin).expect("zsh second");
    let zprofile = fs::read_to_string(home.join(".zprofile")).expect("read zprofile");
    let zshrc = fs::read_to_string(home.join(".zshrc")).expect("read zshrc");
    assert_eq!(zprofile.matches("# Added by AssetIWeave").count(), 1);
    assert_eq!(zshrc.matches("# Added by AssetIWeave").count(), 1);

    // bash: writes .bash_profile once.
    platform::add_to_path_at(home, "bash", None, &local_bin).expect("bash first");
    platform::add_to_path_at(home, "bash", None, &local_bin).expect("bash second");
    let bash_profile = fs::read_to_string(home.join(".bash_profile")).expect("read bash_profile");
    assert_eq!(bash_profile.matches("# Added by AssetIWeave").count(), 1);

    // fish: writes XDG config.fish once.
    let xdg = home.join("custom-xdg");
    platform::add_to_path_at(home, "fish", Some(&xdg), &local_bin).expect("fish first");
    platform::add_to_path_at(home, "fish", Some(&xdg), &local_bin).expect("fish second");
    let fish_cfg = fs::read_to_string(xdg.join("fish/config.fish")).expect("read config.fish");
    assert_eq!(fish_cfg.matches("# Added by AssetIWeave").count(), 1);
    assert!(fish_cfg.contains("fish_add_path --path --prepend -- $HOME/.local/bin"));
}

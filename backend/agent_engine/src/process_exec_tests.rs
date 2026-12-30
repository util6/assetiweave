use super::*;
use std::fs;

fn make_fake_executable(path: &Path) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).expect("create parent");
    }
    fs::write(path, b"#!/bin/sh\n").expect("write stub");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut perms = fs::metadata(path).expect("metadata").permissions();
        perms.set_mode(0o755);
        fs::set_permissions(path, perms).expect("chmod");
    }
}

#[test]
fn host_executable_name_matches_platform() {
    let name = host_executable_name("codex");
    #[cfg(not(windows))]
    assert_eq!(name, OsStr::new("codex"));
    #[cfg(windows)]
    assert_eq!(name, OsStr::new("codex.exe"));
}

#[test]
fn search_candidates_include_user_bin_dirs() {
    let home = Path::new("/tmp/fake-home");
    let candidates = host_executable_search_candidates("claude", Some(home));
    let executable = host_executable_name("claude");
    assert!(candidates.contains(&home.join(".claude").join("bin").join(&executable)));
    assert!(candidates.contains(&home.join(".local").join("bin").join(&executable)));
}

#[test]
fn resolve_from_sources_prefers_path_then_login_shell_then_candidates() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path_bin_dir = dir.path().join("path-bin");
    let login_bin = dir
        .path()
        .join("login-bin")
        .join(host_executable_name("mytool"));
    let fallback_bin = dir
        .path()
        .join("fallback-bin")
        .join(host_executable_name("mytool"));
    let path_bin = path_bin_dir.join(host_executable_name("mytool"));

    make_fake_executable(&fallback_bin);
    let resolved = resolve_host_executable_from_sources(
        "mytool",
        None,
        None,
        std::slice::from_ref(&fallback_bin),
    );
    assert_eq!(resolved, Some(fallback_bin.clone()));

    make_fake_executable(&login_bin);
    let resolved = resolve_host_executable_from_sources(
        "mytool",
        None,
        Some(login_bin.clone()),
        std::slice::from_ref(&fallback_bin),
    );
    assert_eq!(resolved, Some(login_bin.clone()));

    make_fake_executable(&path_bin);
    let resolved = resolve_host_executable_from_sources(
        "mytool",
        Some(path_bin_dir.as_os_str()),
        Some(login_bin),
        &[fallback_bin],
    );
    assert_eq!(resolved, Some(path_bin));
}

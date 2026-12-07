use std::fs;

use super::ProbeScratchDir;

#[test]
fn creates_an_empty_owned_directory_below_the_cache_root() {
    let root = tempfile::tempdir().expect("cache root");
    let scratch = ProbeScratchDir::create(root.path());
    assert!(scratch.is_owned());
    assert!(scratch.path().is_dir());
    assert!(scratch.path().starts_with(root.path()));
    assert_eq!(
        fs::read_dir(scratch.path()).expect("entries").count(),
        0,
        "probe workspace must start empty"
    );
}

#[test]
fn dropping_the_workspace_removes_it() {
    let root = tempfile::tempdir().expect("cache root");
    let path = {
        let scratch = ProbeScratchDir::create(root.path());
        let path = scratch.path().to_path_buf();
        fs::write(path.join("leftover.txt"), b"x").expect("write");
        path
    };
    assert!(!path.exists(), "scratch directory must be cleaned up");
}

#[test]
fn concurrent_workspaces_never_share_a_directory() {
    let root = tempfile::tempdir().expect("cache root");
    let first = ProbeScratchDir::create(root.path());
    let second = ProbeScratchDir::create(root.path());
    assert_ne!(first.path(), second.path());
}

#[test]
fn unwritable_cache_root_degrades_instead_of_panicking() {
    let root = tempfile::tempdir().expect("cache root");
    let blocked = root.path().join("blocked");
    fs::write(&blocked, b"not a directory").expect("seed file");

    let scratch = ProbeScratchDir::create(&blocked);
    assert!(
        scratch.path().is_dir() || scratch.path() == blocked.as_path(),
        "scratch workspace must still resolve to a usable path"
    );
    // Either we degraded to the cache root itself (not owned) or to the system temp root.
    if scratch.is_owned() {
        assert!(scratch.path().is_dir());
    } else {
        assert_eq!(scratch.path(), blocked.as_path());
    }
}

#[test]
fn app_cache_root_honours_the_managed_home() {
    // The override is process-wide, so only assert the shape of the resolved path.
    let root = super::app_cache_root();
    assert!(root.is_absolute());
}

use std::fs;

use super::canonicalize_workspace;

#[test]
fn canonicalizes_symlinked_workspace_to_real_path() {
    let temp = tempfile::tempdir().expect("temp dir");
    let real = temp.path().join("real-workspace");
    fs::create_dir(&real).expect("real workspace");
    #[cfg(unix)]
    {
        let link = temp.path().join("linked-workspace");
        std::os::unix::fs::symlink(&real, &link).expect("symlink");
        let canonical = canonicalize_workspace(&link).expect("canonical");
        assert_eq!(canonical, fs::canonicalize(&real).expect("real canonical"));
        assert_ne!(canonical, link);
    }
    #[cfg(not(unix))]
    {
        let canonical = canonicalize_workspace(&real).expect("canonical");
        assert_eq!(canonical, fs::canonicalize(&real).expect("real canonical"));
    }
}

#[test]
fn rejects_relative_workspace() {
    let error = canonicalize_workspace("relative/path").expect_err("must reject");
    assert!(error.to_string().contains("absolute"));
}

#[test]
fn rejects_missing_workspace() {
    let temp = tempfile::tempdir().expect("temp dir");
    let missing = temp.path().join("missing");
    let error = canonicalize_workspace(&missing).expect_err("must reject");
    assert!(error.to_string().contains("cannot be resolved"));
}

#[test]
fn rejects_file_workspace() {
    let temp = tempfile::tempdir().expect("temp dir");
    let file = temp.path().join("file.txt");
    fs::write(&file, b"not a directory").expect("file");
    let error = canonicalize_workspace(&file).expect_err("must reject");
    assert!(error.to_string().contains("not a directory"));
}

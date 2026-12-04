use super::*;

fn accepted(raw: &str) -> String {
    let (path, key) = validate_entry_path(raw)
        .unwrap_or_else(|error| panic!("{raw} should be accepted: {error}"))
        .unwrap_or_else(|| panic!("{raw} should not be a no-op entry"));
    assert_eq!(
        path,
        Path::new(raw.replace('\\', "/").trim_end_matches('/'))
    );
    key
}

fn rejected(raw: &str) -> RegistryError {
    validate_entry_path(raw).expect_err(&format!("{raw} must be rejected"))
}

#[test]
fn portable_relative_paths_are_accepted() {
    assert_eq!(accepted("package/manifest.json"), "package/manifest.json");
    assert_eq!(accepted("bin/demo"), "bin/demo");
    assert_eq!(accepted("a/b/c.txt"), "a/b/c.txt");
}

#[test]
fn comparison_keys_are_case_folded() {
    assert_eq!(accepted("Package/Adapter.JS"), "package/adapter.js");
    assert_eq!(accepted("BIN/Demo"), "bin/demo");
}

#[test]
fn root_markers_are_noops() {
    for raw in [".", "./", "/"] {
        assert!(
            validate_entry_path(raw).expect("no error").is_none(),
            "{raw} names the archive root"
        );
    }
}

#[test]
fn parent_segments_are_rejected() {
    for raw in ["../escape.txt", "package/../../escape.txt", "a/..", ".."] {
        let error = rejected(raw);
        assert_eq!(error.code(), "plugin_artifact_unsafe_entry", "{raw}");
    }
}

#[test]
fn absolute_and_drive_letter_paths_are_rejected() {
    for raw in ["/etc/passwd", "//server/share/x", "C:/Windows/x"] {
        let error = rejected(raw);
        assert_eq!(error.code(), "plugin_artifact_unsafe_entry", "{raw}");
    }
}

#[test]
fn windows_reserved_device_names_are_rejected() {
    for raw in [
        "package/CON.txt",
        "NUL",
        "aux.json",
        "COM1",
        "lpt9.log",
        "CLOCK$",
    ] {
        let error = rejected(raw);
        assert!(
            error.to_string().contains("reserved on Windows"),
            "{raw} should be a reserved name: {error}"
        );
    }
    // Near-misses must still pass.
    accepted("package/CONSOLE.txt");
    accepted("package/COM10.txt");
}

#[test]
fn reserved_characters_and_edge_spaces_are_rejected() {
    for raw in [
        "package/file:stream",
        "package/file?.txt",
        "package/file*.txt",
        "package/file.txt.",
        "package/file.txt ",
        "package/file\u{0}.txt",
    ] {
        let error = rejected(raw);
        assert_eq!(error.code(), "plugin_artifact_unsafe_entry", "{raw}");
    }
}

#[test]
fn backslashes_are_normalised_before_validation() {
    let (path, key) = validate_entry_path(r"package\sub\file.txt")
        .expect("valid")
        .expect("not a root marker");
    assert_eq!(path, Path::new("package/sub/file.txt"), "on every platform");
    assert_eq!(key, "package/sub/file.txt");
    assert!(validate_entry_path(r"package\..\escape.txt").is_err());
}

#[test]
fn every_format_has_a_stable_label() {
    assert_eq!(ArtifactFormat::Zip.label(), "zip");
    assert_eq!(ArtifactFormat::TarGz.label(), "tar.gz");
    assert_eq!(ArtifactFormat::Binary.label(), "binary");
}

#[test]
fn formats_are_inferred_from_suffixed_names_only() {
    assert_eq!(
        ArtifactFormat::from_name("pkg.zip"),
        Some(ArtifactFormat::Zip)
    );
    assert_eq!(
        ArtifactFormat::from_name("PKG.ZIP"),
        Some(ArtifactFormat::Zip)
    );
    assert_eq!(
        ArtifactFormat::from_name("pkg.tar.gz"),
        Some(ArtifactFormat::TarGz)
    );
    assert_eq!(
        ArtifactFormat::from_name("pkg.tgz"),
        Some(ArtifactFormat::TarGz)
    );
    assert_eq!(ArtifactFormat::from_name("pkg.tar"), None);
    assert_eq!(ArtifactFormat::from_name("pkg"), None);
}

#[test]
fn tar_entry_types_are_screened() {
    assert!(screen_tar_entry("bin/tool", tar::EntryType::Regular).is_ok());
    assert!(screen_tar_entry("bin", tar::EntryType::Directory).is_ok());
    for (raw, entry_type) in [
        ("bin/link", tar::EntryType::Symlink),
        ("bin/hard", tar::EntryType::Link),
        ("dev/null", tar::EntryType::Char),
        ("dev/sda", tar::EntryType::Block),
        ("run/fifo", tar::EntryType::Fifo),
    ] {
        let error = screen_tar_entry(raw, entry_type).expect_err("must be rejected");
        assert_eq!(error.code(), "plugin_artifact_unsafe_entry", "{raw}");
    }
}

#[test]
fn zip_unix_modes_are_screened() {
    assert!(screen_unix_mode("tool", Some(0o100755)).is_ok());
    assert!(screen_unix_mode("dir", Some(0o040755)).is_ok());
    assert!(screen_unix_mode("tool", None).is_ok());
    for (raw, mode) in [
        ("link", 0o120777_u32),
        ("fifo", 0o010644),
        ("char", 0o020644),
        ("socket", 0o140644),
    ] {
        let error = screen_unix_mode(raw, Some(mode)).expect_err("must be rejected");
        assert_eq!(error.code(), "plugin_artifact_unsafe_entry", "{raw}");
    }
}

#[test]
fn duplicate_comparison_keys_are_reported_as_collisions() {
    let mut seen = std::collections::HashMap::new();
    record_collision(&mut seen, "package/a.js", "package/a.js").expect("first");
    let error = record_collision(&mut seen, "package/a.js", "Package/A.js")
        .expect_err("second must collide");
    assert_eq!(error.code(), "plugin_artifact_path_collision");
}

#[test]
fn paths_outside_the_staging_root_are_rejected() {
    let root = Path::new("/tmp/staging/payload");
    assert!(ensure_inside(root, &root.join("a/b")).is_ok());
    let error = ensure_inside(root, Path::new("/tmp/staging/other")).expect_err("must be rejected");
    assert_eq!(error.code(), "plugin_artifact_unsafe_entry");
}

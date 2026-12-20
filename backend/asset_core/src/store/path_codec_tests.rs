use super::*;

#[test]
fn test_normalize_empty_and_anchored() {
    assert_eq!(normalize_path_for_storage("").unwrap(), "");
    assert_eq!(
        normalize_path_for_storage("~/foo/bar").unwrap(),
        "~/foo/bar"
    );
    assert_eq!(
        normalize_path_for_storage("@config/app.json").unwrap(),
        "@config/app.json"
    );
}

#[test]
fn test_round_trip_home_path() {
    let home = dirs::home_dir().expect("home dir");
    let target = home.join("some").join("nested").join("file.txt");
    let target_str = target.to_string_lossy();

    let normalized = normalize_path_for_storage(&target_str).unwrap();
    assert!(
        normalized.starts_with("~/"),
        "expected normalized path to start with ~/, got: {normalized}"
    );
    assert_eq!(normalized, "~/some/nested/file.txt");

    let expanded = expand_path(&normalized).unwrap();
    assert_eq!(expanded, target);
}

#[test]
fn test_expand_unfolded_path() {
    let un_folded = "/tmp/custom/legacy/path";
    let expanded = expand_path(un_folded).unwrap();
    assert_eq!(expanded, PathBuf::from(un_folded));
}

fn windows_context() -> PathAnchorContext {
    PathAnchorContext {
        platform: PathPlatform::Windows,
        home: Some(PathBuf::from(r"C:\Users\Alice")),
        config: Some(PathBuf::from(r"C:\Users\Alice\AppData\Roaming")),
        local_data: Some(PathBuf::from(r"C:\Users\Alice\AppData\Local")),
        data: Some(PathBuf::from(r"C:\Users\Alice\Data")),
        cache: Some(PathBuf::from(r"C:\Users\Alice\AppData\Local\Cache")),
    }
}

fn unix_context() -> PathAnchorContext {
    PathAnchorContext {
        platform: PathPlatform::Unix,
        home: Some(PathBuf::from("/home/alice")),
        config: Some(PathBuf::from("/home/alice/.config")),
        local_data: Some(PathBuf::from("/home/alice/.local/share")),
        data: Some(PathBuf::from("/home/alice/data")),
        cache: Some(PathBuf::from("/home/alice/.cache")),
    }
}

fn assert_no_physical_prefix(stored: &str, physical_prefixes: &[&str]) {
    assert!(
        !stored.contains('\\'),
        "stored path must use portable forward slashes: {stored}"
    );
    let lower = stored.to_ascii_lowercase();
    for prefix in physical_prefixes {
        assert!(
            !stored.contains(prefix) && !lower.contains(&prefix.to_ascii_lowercase()),
            "stored path {stored} leaked host physical prefix {prefix}"
        );
    }
}

#[test]
fn windows_paths_fold_and_unfold_equivalently_on_any_host() {
    let context = windows_context();
    let cases: &[(&str, &str, &str)] = &[
        (
            r"C:\Users\Alice\.codex\skills",
            "~/.codex/skills",
            r"C:\Users\Alice\.codex\skills",
        ),
        (
            r"c:\users\alice\.codex\skills",
            "~/.codex/skills",
            r"C:\Users\Alice\.codex\skills",
        ),
        (
            r"\\?\C:\Users\Alice\.codex\skills",
            "~/.codex/skills",
            r"C:\Users\Alice\.codex\skills",
        ),
        (
            r"%USERPROFILE%\.codex\skills",
            "~/.codex/skills",
            r"C:\Users\Alice\.codex\skills",
        ),
        (
            r"%APPDATA%\Cursor\skills",
            "@config/Cursor/skills",
            r"C:\Users\Alice\AppData\Roaming\Cursor\skills",
        ),
        (
            r"%LOCALAPPDATA%\Cursor\skills",
            "@local-data/Cursor/skills",
            r"C:\Users\Alice\AppData\Local\Cursor\skills",
        ),
        (
            r"C:\Users\Alice\AppData\Roaming\Cursor\skills",
            "@config/Cursor/skills",
            r"C:\Users\Alice\AppData\Roaming\Cursor\skills",
        ),
        (
            r"C:\Users\Alice\AppData\Local\Cursor\skills",
            "@local-data/Cursor/skills",
            r"C:\Users\Alice\AppData\Local\Cursor\skills",
        ),
        (
            r"C:\Users\Alice\Data\Store",
            "@data/Store",
            r"C:\Users\Alice\Data\Store",
        ),
        (
            r"C:\Users\Alice\AppData\Local\Cache\Store",
            "@cache/Store",
            r"C:\Users\Alice\AppData\Local\Cache\Store",
        ),
        (
            r"@CONFIG\Cursor\skills",
            "@config/Cursor/skills",
            r"C:\Users\Alice\AppData\Roaming\Cursor\skills",
        ),
        (
            r"@local-data\Cursor\skills",
            "@local-data/Cursor/skills",
            r"C:\Users\Alice\AppData\Local\Cursor\skills",
        ),
        (r"@data\Store", "@data/Store", r"C:\Users\Alice\Data\Store"),
        (
            r"@cache\Store",
            "@cache/Store",
            r"C:\Users\Alice\AppData\Local\Cache\Store",
        ),
    ];
    let physical_prefixes = [
        r"C:\Users\Alice",
        "C:/Users/Alice",
        r"C:\Users\Alice\AppData\Roaming",
        "C:/Users/Alice/AppData/Roaming",
        r"C:\Users\Alice\AppData\Local",
        "C:/Users/Alice/AppData/Local",
        r"C:\Users\Alice\Data",
        "C:/Users/Alice/Data",
    ];

    for (input, expected_stored, expected_expanded) in cases {
        let stored = normalize_path_for_storage_with_context(input, &context)
            .unwrap_or_else(|error| panic!("normalize {input}: {error}"));
        assert_eq!(&stored, expected_stored, "fold {input}");
        assert_no_physical_prefix(&stored, &physical_prefixes);

        let normalized_again = normalize_path_for_storage_with_context(&stored, &context)
            .expect("normalize stored path");
        assert_eq!(
            normalized_again, stored,
            "fold must be idempotent for {input}"
        );

        let expanded = expand_path_with_context(&stored, &context)
            .unwrap_or_else(|error| panic!("expand {stored}: {error}"));
        assert_eq!(
            expanded,
            PathBuf::from(expected_expanded),
            "unfold {stored}"
        );

        let refolded =
            normalize_path_for_storage_with_context(&expanded.to_string_lossy(), &context)
                .expect("fold expanded path");
        assert_eq!(refolded, stored, "fold/unfold round trip for {input}");
    }
}

#[test]
fn unc_paths_fold_and_unfold_deterministically_without_leaking_host_prefix() {
    let windows = windows_context();
    for input in [
        r"\\server\share\skills\demo",
        r"\\?\UNC\server\share\skills\demo",
        r"\\?\unc\server\share\skills\demo",
    ] {
        let stored = normalize_path_for_storage_with_context(input, &windows).expect("fold UNC");
        assert_eq!(stored, "//server/share/skills/demo");
        assert_no_physical_prefix(&stored, &[r"C:\Users\Alice", "C:/Users/Alice"]);
        assert_eq!(
            normalize_path_for_storage_with_context(&stored, &windows).expect("refold UNC"),
            stored
        );
        assert_eq!(
            expand_path_with_context(&stored, &windows).expect("expand UNC"),
            PathBuf::from("//server/share/skills/demo")
        );
    }
}

#[test]
fn windows_userprofile_alias_folds_to_home_and_unfolds_to_the_same_physical_path() {
    let context = windows_context();
    let stored = normalize_path_for_storage_with_context(
        r"%USERPROFILE%\AppData\Roaming\Cursor\skills",
        &context,
    )
    .unwrap();
    assert_eq!(stored, "~/AppData/Roaming/Cursor/skills");
    assert_no_physical_prefix(&stored, &[r"C:\Users\Alice", "C:/Users/Alice"]);
    assert_eq!(
        expand_path_with_context(&stored, &context).unwrap(),
        PathBuf::from(r"C:\Users\Alice\AppData\Roaming\Cursor\skills")
    );
    // Re-folding the physical path uses the most specific directory anchor.
    assert_eq!(
        normalize_path_for_storage_with_context(
            r"C:\Users\Alice\AppData\Roaming\Cursor\skills",
            &context
        )
        .unwrap(),
        "@config/Cursor/skills"
    );
}

#[test]
fn windows_physical_path_outside_anchors_is_portable_but_never_home_leaking() {
    let context = windows_context();
    let stored =
        normalize_path_for_storage_with_context(r"D:\Shared\Skills\Demo", &context).unwrap();
    assert_eq!(stored, "D:/Shared/Skills/Demo");
    assert_eq!(
        normalize_path_for_storage_with_context(&stored, &context).unwrap(),
        stored
    );
    assert_eq!(
        expand_path_with_context(&stored, &context).unwrap(),
        PathBuf::from("D:/Shared/Skills/Demo")
    );
}

#[test]
fn unix_paths_fold_and_unfold_equivalently_and_preserve_case_sensitivity() {
    let context = unix_context();
    let cases: &[(&str, &str, &str)] = &[
        (
            "/home/alice/.codex/skills",
            "~/.codex/skills",
            "/home/alice/.codex/skills",
        ),
        (
            "%USERPROFILE%/.codex/skills",
            "~/.codex/skills",
            "/home/alice/.codex/skills",
        ),
        (
            "/home/alice/.config/Cursor/skills",
            "@config/Cursor/skills",
            "/home/alice/.config/Cursor/skills",
        ),
        (
            "/home/alice/.local/share/Cursor/skills",
            "@local-data/Cursor/skills",
            "/home/alice/.local/share/Cursor/skills",
        ),
        (
            "/home/alice/data/Store",
            "@data/Store",
            "/home/alice/data/Store",
        ),
        (
            "/home/alice/.cache/Store",
            "@cache/Store",
            "/home/alice/.cache/Store",
        ),
        (
            "@config/Assetiweave/skills",
            "@config/Assetiweave/skills",
            "/home/alice/.config/Assetiweave/skills",
        ),
        (
            "@local-data/Assetiweave/skills",
            "@local-data/Assetiweave/skills",
            "/home/alice/.local/share/Assetiweave/skills",
        ),
        (
            "@data/Assetiweave",
            "@data/Assetiweave",
            "/home/alice/data/Assetiweave",
        ),
        (
            "@cache/Assetiweave",
            "@cache/Assetiweave",
            "/home/alice/.cache/Assetiweave",
        ),
    ];
    let physical_prefixes = [
        "/home/alice",
        "/home/alice/.config",
        "/home/alice/.local/share",
        "/home/alice/data",
        "/home/alice/.cache",
    ];

    for (input, expected_stored, expected_expanded) in cases {
        let stored = normalize_path_for_storage_with_context(input, &context)
            .unwrap_or_else(|error| panic!("normalize {input}: {error}"));
        assert_eq!(&stored, expected_stored, "fold {input}");
        assert_no_physical_prefix(&stored, &physical_prefixes);
        assert_eq!(
            normalize_path_for_storage_with_context(&stored, &context).unwrap(),
            stored
        );
        let expanded = expand_path_with_context(&stored, &context).expect("expand unix path");
        assert_eq!(expanded, PathBuf::from(expected_expanded));
        assert_eq!(
            normalize_path_for_storage_with_context(&expanded.to_string_lossy(), &context).unwrap(),
            stored
        );
    }

    // Unix semantics keep case sensitivity: a differently-cased path is not folded.
    let differently_cased =
        normalize_path_for_storage_with_context("/HOME/alice/skills", &context).unwrap();
    assert_eq!(differently_cased, "/HOME/alice/skills");

    // Windows semantics fold case-insensitively while keeping portable separators.
    let windows_stored = normalize_path_for_storage_with_context(
        r"C:\USERS\ALICE\Projects\Demo",
        &windows_context(),
    )
    .unwrap();
    assert_eq!(windows_stored, "~/Projects/Demo");
    assert_no_physical_prefix(
        &windows_stored,
        &[r"C:\Users\Alice", "C:/Users/Alice", "C:/USERS/ALICE"],
    );
}

#[test]
fn normalize_path_for_storage_handles_windows_separators_and_case_in_portable_text() {
    let windows = windows_context();
    assert_eq!(
        normalize_path_for_storage_with_context(r"%USERPROFILE%\Skills\Demo", &windows).unwrap(),
        "~/Skills/Demo"
    );
    assert_eq!(
        normalize_path_for_storage_with_context(r"@CONFIG\Cursor\Skills", &windows).unwrap(),
        "@config/Cursor/Skills"
    );
    assert_eq!(
        normalize_path_for_storage_with_context(r"Folder\Sub\File.md", &windows).unwrap(),
        "Folder/Sub/File.md"
    );
    assert_eq!(
        expand_path_with_context("~/Skills/Demo", &windows).unwrap(),
        PathBuf::from(r"C:\Users\Alice\Skills\Demo")
    );

    let unix = unix_context();
    assert_eq!(
        normalize_path_for_storage_with_context(r"Folder\Sub\File.md", &unix).unwrap(),
        "Folder/Sub/File.md"
    );
    assert_eq!(
        normalize_path_for_storage_with_context(r"@CACHE\Store", &unix).unwrap(),
        "@cache/Store"
    );
}

#[test]
fn portable_text_handles_multibyte_utf8_across_byte_8_without_panicking() {
    let context = unix_context();
    // '子' spans bytes 6..9, which panicked before switching to `.get(..8)`.
    let sample = "prefix子目录/demo";
    assert_eq!(
        normalize_path_for_storage_with_context(sample, &context).unwrap(),
        sample
    );
}

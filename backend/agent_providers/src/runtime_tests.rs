use std::collections::BTreeMap;
use std::path::Path;

use agent_contracts::DriverKind;

use super::*;

#[test]
fn generic_acp_has_no_implicit_system_binary() {
    assert!(SystemRuntimeProbe.locate(&DriverKind::GenericAcp).is_none());
}

#[test]
fn splits_scoped_and_plain_npm_references_on_the_version_separator() {
    assert_eq!(
        split_npm_reference("@google/gemini-cli@0.71.1"),
        ("@google/gemini-cli".to_string(), Some("0.71.1".to_string()))
    );
    assert_eq!(
        split_npm_reference("typescript@5.6.3"),
        ("typescript".to_string(), Some("5.6.3".to_string()))
    );
    assert_eq!(
        split_npm_reference("typescript"),
        ("typescript".to_string(), None)
    );
    assert_eq!(
        split_npm_reference("@scope/name"),
        ("@scope/name".to_string(), None)
    );
}

#[test]
fn normalizes_registry_commands_into_portable_relative_paths() {
    assert_eq!(
        normalize_command("./kirocli/bin/kiro-cli").expect("rel"),
        "kirocli/bin/kiro-cli"
    );
    assert_eq!(normalize_command("opencode").expect("bare"), "opencode");
    for raw in ["", "/abs/agent", "../escape", "bin//agent", "./"] {
        assert!(normalize_command(raw).is_err(), "{raw} must be rejected");
    }
}

#[test]
fn infers_archive_format_from_the_url_path_only() {
    assert_eq!(archive_format("https://x/a.tar.gz"), ArtifactFormat::TarGz);
    assert_eq!(archive_format("https://x/a.zip?sig=1"), ArtifactFormat::Zip);
    assert_eq!(
        archive_format("https://x/download?file=muse-aarch64-macos"),
        ArtifactFormat::Binary
    );
}

#[test]
fn strict_descendant_rejects_traversal_and_the_root_itself() {
    let root = Path::new("/opt/app/runtimes");
    assert!(is_strict_descendant(
        root,
        Path::new("/opt/app/runtimes/kiro/versions/1")
    ));
    assert!(!is_strict_descendant(root, root));
    assert!(!is_strict_descendant(root, Path::new("/opt/app/other")));
    assert!(!is_strict_descendant(
        root,
        Path::new("/opt/app/runtimes/../escape")
    ));
}

#[tokio::test]
async fn custom_preparation_keeps_literal_args_and_marks_the_form() {
    let dir = tempfile::tempdir().expect("dir");
    let executable = dir.path().join("my-agent");
    std::fs::write(&executable, b"#!/bin/sh\n").expect("write");
    let registration = CustomRuntimeRegistration {
        executable: executable.to_string_lossy().into_owned(),
        args: vec!["--acp".to_string(), "--literal $HOME".to_string()],
        env: BTreeMap::from([("MODE".to_string(), "acp".to_string())]),
        version: Some("0.1.0".to_string()),
    };
    let installed = prepare_custom(&registration).await.expect("prepare");
    assert_eq!(installed.form, RuntimeForm::CustomCommand);
    assert_eq!(installed.binary_path, executable);
    assert_eq!(installed.launch_args, vec!["--acp", "--literal $HOME"]);
    assert_eq!(installed.env.get("MODE").map(String::as_str), Some("acp"));
}

#[tokio::test]
async fn custom_preparation_rejects_nul_bytes() {
    let registration = CustomRuntimeRegistration {
        executable: "/bin/agent".to_string(),
        args: vec!["bad\0arg".to_string()],
        env: BTreeMap::new(),
        version: None,
    };
    assert!(prepare_custom(&registration).await.is_err());
}

#[test]
fn the_four_local_engines_each_have_a_path_candidate() {
    assert_eq!(
        runtime_binary_candidates(&DriverKind::Claude),
        vec!["claude".to_string()]
    );
    assert_eq!(
        runtime_binary_candidates(&DriverKind::Codex),
        vec!["codex".to_string()]
    );
    assert_eq!(
        // `agy` is the installed name; `antigravity` stays only as a fallback so a stray
        // same-named binary on PATH cannot shadow the real CLI.
        runtime_binary_candidates(&DriverKind::Antigravity),
        vec!["agy".to_string(), "antigravity".to_string()]
    );
    assert_eq!(
        runtime_binary_candidates(&DriverKind::Custom(OPENCODE_AGENT_ID.to_string())),
        vec!["opencode".to_string()]
    );
}

#[test]
fn opencode_and_codebuddy_are_recorded_with_their_acp_flags() {
    assert_eq!(
        default_launch_args(&DriverKind::Custom(OPENCODE_AGENT_ID.to_string())),
        vec!["acp".to_string()]
    );
    assert_eq!(
        default_launch_args(&DriverKind::CodeBuddy),
        vec!["--acp".to_string()]
    );
    assert_eq!(
        default_launch_args(&DriverKind::Custom("codebuddy-code".to_string())),
        vec!["--acp".to_string()]
    );
    assert_eq!(
        default_launch_args(&DriverKind::Codex),
        Vec::<String>::new()
    );
    assert_eq!(
        default_launch_args(&DriverKind::Antigravity),
        Vec::<String>::new()
    );
}

#[cfg(unix)]
#[test]
fn locate_in_dirs_finds_executable_or_symlinked_homebrew_binary_and_skips_non_executable() {
    use std::os::unix::fs::{symlink, PermissionsExt as _};

    let dir = tempfile::tempdir().expect("tempdir");
    let caskroom = dir.path().join("caskroom");
    let bin = dir.path().join("bin");
    std::fs::create_dir_all(&caskroom).expect("caskroom");
    std::fs::create_dir_all(&bin).expect("bin");

    let non_exec = bin.join("agy");
    std::fs::write(&non_exec, b"not executable").expect("non exec");
    std::fs::set_permissions(&non_exec, std::fs::Permissions::from_mode(0o644)).expect("mode");
    assert_eq!(
        locate_in_dirs(&["agy".to_string()], std::slice::from_ref(&bin)),
        None
    );

    let real = caskroom.join("agy");
    std::fs::write(&real, b"#!/bin/sh\n").expect("real");
    std::fs::set_permissions(&real, std::fs::Permissions::from_mode(0o755)).expect("mode");
    std::fs::remove_file(&non_exec).expect("remove non exec");
    symlink(&real, &non_exec).expect("symlink");

    assert_eq!(
        locate_in_dirs(&["agy".to_string()], std::slice::from_ref(&bin)),
        Some(non_exec)
    );
}

//! T02 tests: managed `npx` / `uvx` runner environment primitives.
//!
//! Everything here exercises the public seam: parse a package reference,
//! prepare an isolated environment under a temporary root, probe a host
//! executable inside a temporary `PATH`, and build a literal launch argument
//! vector. No test depends on the developer machine actually owning tools.

use std::path::{Path, PathBuf};

use tempfile::TempDir;

use super::*;

fn literals(raw: &[&str]) -> Vec<String> {
    raw.iter().map(|value| value.to_string()).collect()
}

fn error_code(err: &PackageRunnerError) -> &'static str {
    err.code()
}

fn temp_root() -> TempDir {
    TempDir::new().expect("temp root")
}

/// Writes an executable-looking file inside `dir` and returns its path.
fn seed_executable(dir: &Path, name: &str) -> PathBuf {
    std::fs::create_dir_all(dir).expect("create bin dir");
    let path = dir.join(name);
    std::fs::write(&path, b"#!/bin/sh\nexit 0\n").expect("write fake executable");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut perms = std::fs::metadata(&path).expect("stat").permissions();
        perms.set_mode(0o755);
        std::fs::set_permissions(&path, perms).expect("chmod");
    }
    path
}

fn name(kind: PackageRunnerKind, raw: &str) -> PackageName {
    PackageName::parse(kind, raw).expect("package name should be valid")
}

#[test]
fn accepts_plain_package_names_for_both_runners() {
    for raw in [
        "typescript",
        "left-pad",
        "some_pkg.name-1",
        "uvicorn",
        "mcp_server_fetch",
    ] {
        assert_eq!(name(PackageRunnerKind::Npx, raw).as_str(), raw);
        assert_eq!(name(PackageRunnerKind::Uvx, raw).as_str(), raw);
    }
}

#[test]
fn accepts_scoped_npm_names_for_npx_only() {
    for raw in ["@scope/name", "@google/gemini-cli", "@a1/b_c.d", "@s/n"] {
        assert_eq!(name(PackageRunnerKind::Npx, raw).as_str(), raw);
    }
    // uvx never uses a scoped npm name.
    let err = PackageName::parse(PackageRunnerKind::Uvx, "@scope/name").expect_err("uvx scoped");
    assert_eq!(error_code(&err), "plugin_runner_invalid_package_name");
    // Still exactly one slash, no traversal, no shell characters.
    for raw in [
        "@scope",
        "@/name",
        "@scope/",
        "@a/b/c",
        "@../x",
        "@sc ope/x",
        "@scope/x@1",
    ] {
        let err = PackageName::parse(PackageRunnerKind::Npx, raw).expect_err("bad scoped");
        assert_eq!(error_code(&err), "plugin_runner_invalid_package_name");
    }
}

#[test]
fn rejects_blank_package_names() {
    for raw in ["", "   ", "\t\n"] {
        let err = PackageName::parse(PackageRunnerKind::Npx, raw).expect_err("blank is invalid");
        assert_eq!(error_code(&err), "plugin_runner_invalid_package_name");
    }
}

#[test]
fn rejects_path_separators_and_traversal_segments() {
    for raw in ["../escape", "a/b", "a\\b", "..", "foo..bar", "./pkg"] {
        let err = PackageName::parse(PackageRunnerKind::Uvx, raw).expect_err("path-ish name");
        assert_eq!(error_code(&err), "plugin_runner_invalid_package_name");
        assert!(format!("{err}").contains(raw.trim()));
    }
}

#[test]
fn rejects_shell_metacharacters_and_option_like_names() {
    for raw in [
        "pkg;rm", "pkg&&x", "pkg|cat", "pkg$HOME", "pkg`id`", "pkg>out", "pkg<x", "pkg*", "pkg?",
        "pkg[1]", "pkg{a}", "pkg!x", "pkg#x", "pkg~x", "pkg'x", "pkg\"x", "pkg x", "pkg\nx", "-rf",
        "--global", ".hidden", "pkg:x",
    ] {
        let err = PackageName::parse(PackageRunnerKind::Npx, raw).expect_err("metachar is invalid");
        assert_eq!(error_code(&err), "plugin_runner_invalid_package_name");
    }
}

#[test]
fn rejects_names_that_are_too_long_or_not_ascii() {
    let long = "a".repeat(215);
    let err = PackageName::parse(PackageRunnerKind::Npx, &long).expect_err("too long");
    assert_eq!(error_code(&err), "plugin_runner_invalid_package_name");

    let err = PackageName::parse(PackageRunnerKind::Npx, "包名").expect_err("non-ascii");
    assert_eq!(error_code(&err), "plugin_runner_invalid_package_name");
}

#[test]
fn accepts_strict_semver_versions_only() {
    let spec = PackageRunnerSpec::new(PackageRunnerKind::Npx, name(PackageRunnerKind::Npx, "ts"))
        .with_version("1.2.3")
        .expect("strict semver");
    assert_eq!(spec.requirement(), "ts@1.2.3");

    for raw in [
        "",
        "latest",
        "1.2",
        "^1.2.3",
        "1.2.3-rc.1/../../x",
        " 1.2.3",
    ] {
        let err = PackageRunnerSpec::new(
            PackageRunnerKind::Uvx,
            name(PackageRunnerKind::Uvx, "uvicorn"),
        )
        .with_version(raw)
        .expect_err("not strict semver");
        assert_eq!(error_code(&err), "plugin_runner_invalid_package_version");
    }
}

#[test]
fn requirement_matches_the_runner_ecosystem_syntax() {
    let npm = PackageRunnerSpec::new(PackageRunnerKind::Npx, name(PackageRunnerKind::Npx, "ts"));
    assert_eq!(npm.requirement(), "ts");

    let uv = PackageRunnerSpec::new(PackageRunnerKind::Uvx, name(PackageRunnerKind::Uvx, "ruff"))
        .with_version("0.5.0")
        .expect("semver");
    assert_eq!(uv.requirement(), "ruff==0.5.0");
}

#[tokio::test]
async fn finds_the_host_command_inside_the_search_path() {
    let root = temp_root();
    let bin = root.path().join("bin");
    let npx = seed_executable(&bin, "npx");
    let host = RunnerHost::new(vec![bin.clone()], HostPlatform::Unix);

    let found = host
        .probe(PackageRunnerKind::Npx)
        .await
        .expect("npx exists");
    assert_eq!(found.program(), npx.as_path());
    assert_eq!(found.kind(), PackageRunnerKind::Npx);
    assert_eq!(found.variant(), ExecutableVariant::Native);
}

#[tokio::test]
async fn missing_host_command_reports_the_search_path_and_install_hint() {
    let root = temp_root();
    let bin = root.path().join("empty-bin");
    std::fs::create_dir_all(&bin).expect("empty bin");
    let host = RunnerHost::new(vec![bin.clone()], HostPlatform::Unix);

    let err = host
        .probe(PackageRunnerKind::Uvx)
        .await
        .expect_err("uvx is absent");
    assert_eq!(error_code(&err), "plugin_runner_host_missing");
    assert!(err.is_missing_prerequisite());
    let message = format!("{err}");
    assert!(message.contains("uvx"));
    assert!(message.contains("uv"));
    let PackageRunnerError::HostCommandMissing { searched, .. } = &err else {
        panic!("expected HostCommandMissing, got {err:?}");
    };
    assert_eq!(searched.as_slice(), &[bin]);
}

#[tokio::test]
async fn windows_resolves_command_shims_before_bare_names() {
    let root = temp_root();
    let bin = root.path().join("windows-bin");
    seed_executable(&bin, "npx.exe");
    let cmd = seed_executable(&bin, "npx.cmd");
    let host = RunnerHost::new(vec![bin], HostPlatform::Windows);

    let found = host.probe(PackageRunnerKind::Npx).await.expect("npx.cmd");
    assert_eq!(found.program(), cmd.as_path());
    assert_eq!(found.variant(), ExecutableVariant::WindowsScript);
    assert!(found.requires_windows_shell());
}

#[tokio::test]
async fn windows_rejects_bare_names_and_npm_style_shims_for_the_wrong_runner() {
    let root = temp_root();
    let bin = root.path().join("windows-bin");
    seed_executable(&bin, "uvx");
    seed_executable(&bin, "npx.cmd");
    let host = RunnerHost::new(vec![bin], HostPlatform::Windows);

    let err = host
        .probe(PackageRunnerKind::Uvx)
        .await
        .expect_err("bare uvx is not executable on windows");
    assert_eq!(error_code(&err), "plugin_runner_host_missing");
}

#[tokio::test]
async fn unix_ignores_non_executable_files() {
    let root = temp_root();
    let bin = root.path().join("bin");
    std::fs::create_dir_all(&bin).expect("bin");
    let path = bin.join("uvx");
    std::fs::write(&path, b"not executable").expect("write");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).expect("chmod");
    }
    let host = RunnerHost::new(vec![bin], HostPlatform::Unix);

    let result = host.probe(PackageRunnerKind::Uvx).await;
    if cfg!(unix) {
        let err = result.expect_err("no exec bit, no probe hit");
        assert!(err.is_missing_prerequisite());
    }
}

#[tokio::test]
async fn prepares_an_isolated_npm_layout_under_the_managed_root() {
    let root = temp_root();
    let managed = root.path().join("runners").join("npm-runner");
    let env = ManagedRunnerEnvironment::prepare(&managed, PackageRunnerKind::Npx)
        .await
        .expect("prepare npm env");

    let prefix = env.dir(ManagedRunnerDir::NpmPrefix).expect("prefix");
    let cache = env.dir(ManagedRunnerDir::NpmCache).expect("cache");
    let userconfig = env
        .dir(ManagedRunnerDir::NpmUserConfig)
        .expect("userconfig");
    assert!(prefix.starts_with(&managed));
    assert!(cache.starts_with(&managed));
    assert!(userconfig.starts_with(&managed));
    assert!(prefix.is_dir());
    assert!(cache.is_dir());
    assert!(userconfig.is_file());

    assert_eq!(
        env.env().get("npm_config_prefix"),
        Some(&prefix.display().to_string())
    );
    assert_eq!(
        env.env().get("npm_config_cache"),
        Some(&cache.display().to_string())
    );
    assert_eq!(
        env.env().get("npm_config_userconfig"),
        Some(&userconfig.display().to_string())
    );
    assert!(env.env().contains_key("npm_config_globalconfig"));
    assert_eq!(env.kind(), PackageRunnerKind::Npx);
    assert_eq!(env.root(), managed.as_path());
}

#[tokio::test]
async fn npx_environment_never_points_at_home_or_global_config() {
    let root = temp_root();
    let managed = root.path().join("managed");
    let env = ManagedRunnerEnvironment::prepare(&managed, PackageRunnerKind::Npx)
        .await
        .expect("prepare");

    for (key, value) in env.env() {
        assert!(
            Path::new(value).starts_with(&managed),
            "{key} escapes the managed root: {value}"
        );
    }
    let home = std::env::var_os("HOME").map(PathBuf::from);
    if let Some(home) = home {
        for value in env.env().values() {
            assert!(
                !Path::new(value).starts_with(&home),
                "{value} touches the home dir"
            );
        }
    }
}

#[tokio::test]
async fn preparing_twice_is_idempotent_and_preserves_local_config() {
    let root = temp_root();
    let managed = root.path().join("managed");
    let first = ManagedRunnerEnvironment::prepare(&managed, PackageRunnerKind::Npx)
        .await
        .expect("first prepare");
    let userconfig = first
        .dir(ManagedRunnerDir::NpmUserConfig)
        .expect("userconfig")
        .to_path_buf();
    std::fs::write(&userconfig, b"registry=https://example.test\n").expect("seed config");

    let second = ManagedRunnerEnvironment::prepare(&managed, PackageRunnerKind::Npx)
        .await
        .expect("second prepare");
    assert_eq!(
        second.dir(ManagedRunnerDir::NpmPrefix),
        first.dir(ManagedRunnerDir::NpmPrefix)
    );
    assert_eq!(second.env(), first.env());
    assert_eq!(
        std::fs::read_to_string(&userconfig).expect("read config"),
        "registry=https://example.test\n"
    );
}

#[tokio::test]
async fn prepares_an_isolated_python_tool_layout_under_the_managed_root() {
    let root = temp_root();
    let managed = root.path().join("managed");
    let env = ManagedRunnerEnvironment::prepare(&managed, PackageRunnerKind::Uvx)
        .await
        .expect("prepare uv env");

    for which in [
        ManagedRunnerDir::UvToolDir,
        ManagedRunnerDir::UvToolBinDir,
        ManagedRunnerDir::UvCacheDir,
        ManagedRunnerDir::UvPythonInstallDir,
    ] {
        let dir = env.dir(which).expect("uv dir");
        assert!(dir.starts_with(&managed));
        assert!(dir.is_dir());
    }
    assert_eq!(
        env.env().get("UV_TOOL_DIR"),
        Some(
            &env.dir(ManagedRunnerDir::UvToolDir)
                .expect("tool dir")
                .display()
                .to_string()
        )
    );
    assert!(env.env().contains_key("UV_TOOL_BIN_DIR"));
    assert!(env.env().contains_key("UV_CACHE_DIR"));
    assert!(env.env().contains_key("UV_PYTHON_INSTALL_DIR"));
    assert!(!env.env().keys().any(|key| key.starts_with("npm_config_")));
    assert!(env.dir(ManagedRunnerDir::NpmPrefix).is_none());
}

#[tokio::test]
async fn rejects_relative_or_traversing_managed_roots() {
    for root in [
        PathBuf::from("relative/root"),
        PathBuf::from("/tmp/../etc/x"),
    ] {
        let err = ManagedRunnerEnvironment::prepare(&root, PackageRunnerKind::Npx)
            .await
            .expect_err("unsafe root");
        assert_eq!(error_code(&err), "plugin_runner_unsafe_root");
    }
}

#[tokio::test]
async fn prepares_an_environment_without_any_host_command_present() {
    let root = temp_root();
    let managed = root.path().join("managed");
    let env = ManagedRunnerEnvironment::prepare(&managed, PackageRunnerKind::Uvx)
        .await
        .expect("preparing is filesystem-only");
    assert_eq!(env.kind(), PackageRunnerKind::Uvx);
}

async fn prepared_launch(
    kind: PackageRunnerKind,
    spec: PackageRunnerSpec,
    extra_args: &[&str],
) -> RunnerLaunch {
    let root = temp_root();
    let managed = root.path().join("managed");
    let env = ManagedRunnerEnvironment::prepare(&managed, kind)
        .await
        .expect("prepare");
    let bin = root.path().join("bin");
    let executable = seed_executable(&bin, kind.command());
    let host = RunnerHost::new(vec![bin], HostPlatform::Unix);
    let host = host.probe(kind).await.expect("host command");
    assert_eq!(host.program(), executable.as_path());
    let args: Vec<String> = extra_args.iter().map(|arg| arg.to_string()).collect();
    spec.launch(&host, &env, &args).expect("launch spec")
}

#[tokio::test]
async fn npx_launch_passes_the_pinned_requirement_and_args_literally() {
    let spec = PackageRunnerSpec::new(
        PackageRunnerKind::Npx,
        PackageName::parse(PackageRunnerKind::Npx, "typescript").expect("name"),
    )
    .with_version("5.6.3")
    .expect("semver");

    let launch = prepared_launch(
        PackageRunnerKind::Npx,
        spec,
        &["--outDir", "dist", "$HOME", "*", "a;b"],
    )
    .await;

    assert_eq!(
        launch.args(),
        literals(&[
            "--yes",
            "--",
            "typescript@5.6.3",
            "--outDir",
            "dist",
            "$HOME",
            "*",
            "a;b",
        ])
    );
    assert!(!launch.args().iter().any(|arg| arg == "-c" || arg == "sh"));
    assert!(launch.program().ends_with("npx"));
    assert!(launch.env().contains_key("npm_config_cache"));
}

#[tokio::test]
async fn uvx_launch_pins_the_requirement_without_a_shell() {
    let spec = PackageRunnerSpec::new(
        PackageRunnerKind::Uvx,
        PackageName::parse(PackageRunnerKind::Uvx, "ruff").expect("name"),
    )
    .with_version("0.5.0")
    .expect("semver");

    let launch = prepared_launch(PackageRunnerKind::Uvx, spec, &["check", "./src"]).await;
    assert_eq!(
        launch.args(),
        literals(&["--from", "ruff==0.5.0", "--", "ruff", "check", "./src"])
    );
    assert!(launch.env().contains_key("UV_TOOL_DIR"));
    assert!(!launch
        .env()
        .keys()
        .any(|key| key.starts_with("npm_config_")));
}

#[tokio::test]
async fn launch_spec_carries_the_isolated_environment_forward() {
    let root = temp_root();
    let managed = root.path().join("managed");
    let env = ManagedRunnerEnvironment::prepare(&managed, PackageRunnerKind::Uvx)
        .await
        .expect("prepare");
    let bin = root.path().join("bin");
    seed_executable(&bin, "uvx");
    let host = RunnerHost::new(vec![bin], HostPlatform::Unix)
        .probe(PackageRunnerKind::Uvx)
        .await
        .expect("uvx");
    let spec = PackageRunnerSpec::new(
        PackageRunnerKind::Uvx,
        PackageName::parse(PackageRunnerKind::Uvx, "uvicorn").expect("name"),
    );

    let launch = spec.launch(&host, &env, &[]).expect("launch");
    assert_eq!(launch.env(), env.env());
    assert_eq!(launch.args(), literals(&["--", "uvicorn"]));
    assert!(launch
        .env()
        .values()
        .all(|value| Path::new(value).starts_with(&managed)));
}

#[tokio::test]
async fn launch_rejects_an_environment_prepared_for_the_other_runner() {
    let root = temp_root();
    let managed = root.path().join("managed");
    let npm_env = ManagedRunnerEnvironment::prepare(&managed, PackageRunnerKind::Npx)
        .await
        .expect("npm env");
    let bin = root.path().join("bin");
    seed_executable(&bin, "uvx");
    let uvx = RunnerHost::new(vec![bin], HostPlatform::Unix)
        .probe(PackageRunnerKind::Uvx)
        .await
        .expect("uvx");
    let spec = PackageRunnerSpec::new(
        PackageRunnerKind::Uvx,
        PackageName::parse(PackageRunnerKind::Uvx, "ruff").expect("name"),
    );

    let err = spec
        .launch(&uvx, &npm_env, &[])
        .expect_err("runner mismatch");
    assert_eq!(error_code(&err), "plugin_runner_environment_mismatch");
}

#[tokio::test]
async fn rejects_the_filesystem_root_as_a_managed_root() {
    let err = ManagedRunnerEnvironment::prepare(Path::new("/"), PackageRunnerKind::Uvx)
        .await
        .expect_err("filesystem root is not a managed root");
    assert_eq!(error_code(&err), "plugin_runner_unsafe_root");
}

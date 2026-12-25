//! Managed ACP runtime installation, ownership and removal primitives.
//!
//! Four install forms share one lifecycle. Every byte that touches the disk is
//! delegated to `plugin_manager`: binary archives go through
//! [`plugin_manager::ArtifactInstaller`] (streamed download, digest policy,
//! traversal-screened extraction, atomic promotion), `npx` / `uvx` environments
//! go through [`plugin_manager::ManagedRunnerEnvironment`] +
//! [`plugin_manager::PackageRunnerSpec`], and removal of a managed version tree
//! goes through [`plugin_manager::ManagedRoot`]. Nothing here re-implements an
//! HTTP stream, an archive decoder, a version comparison or a recursive delete.

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::Arc,
};

use agent_contracts::DriverKind;
use plugin_manager::{
    ArtifactFormat, ArtifactInstaller, ArtifactSource, ArtifactSpec, ManagedRunnerEnvironment,
    PackageName, PackageRunnerKind, PackageRunnerSpec, ProgressReporter, RunnerHost,
    VerificationPolicy, Version,
};

use crate::error::ProviderServiceError;

pub use crate::domain::RuntimeForm;

/// Progress frame emitted by long-running runtime maintenance (S06 maps it to
/// the desktop task center / ADR-0017 pipeline).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProviderProgress {
    pub phase: String,
    pub completed: u64,
    pub total: Option<u64>,
    pub message: Option<String>,
}

pub type ProgressCallback = Arc<dyn Fn(ProviderProgress) + Send + Sync>;

/// Locates a driver runtime on the host without spawning provider sessions.
pub trait RuntimeProbe: Send + Sync {
    fn locate(&self, driver: &DriverKind) -> Option<PathBuf>;
}

/// Default `PATH`-based runtime probe.
#[derive(Clone, Copy, Debug, Default)]
pub struct SystemRuntimeProbe;

impl RuntimeProbe for SystemRuntimeProbe {
    fn locate(&self, driver: &DriverKind) -> Option<PathBuf> {
        let candidates = runtime_binary_candidates(driver);
        candidates
            .iter()
            .find_map(|candidate| which::which(candidate).ok())
            .or_else(|| locate_in_dirs(&candidates, &standard_host_bin_dirs()))
    }
}

/// Standard host binary directories checked after `PATH` so GUI launches without login-shell
/// `PATH` (for example macOS Finder launches missing `/opt/homebrew/bin`) still discover local
/// CLIs.
fn standard_host_bin_dirs() -> Vec<PathBuf> {
    if cfg!(windows) {
        return Vec::new();
    }
    let mut dirs = vec![
        PathBuf::from("/opt/homebrew/bin"),
        PathBuf::from("/usr/local/bin"),
        PathBuf::from("/opt/local/bin"),
    ];
    if let Some(home) = dirs::home_dir() {
        dirs.extend([
            home.join(".local").join("bin"),
            home.join(".npm-global").join("bin"),
            home.join(".pnpm-global").join("bin"),
            home.join(".bun").join("bin"),
            home.join(".cargo").join("bin"),
        ]);
    }
    dirs
}

fn is_executable_file(path: &Path) -> bool {
    let Ok(metadata) = std::fs::metadata(path) else {
        return false;
    };
    if !metadata.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        metadata.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        true
    }
}

fn locate_in_dirs(candidates: &[String], dirs: &[PathBuf]) -> Option<PathBuf> {
    for candidate in candidates {
        for dir in dirs {
            if dir.as_os_str().is_empty() {
                continue;
            }
            let path = dir.join(candidate);
            if is_executable_file(&path) {
                return Some(path);
            }
        }
    }
    None
}

/// Local engines AssetIWeave provisions from the host `PATH` without any marketplace
/// install: Claude, Codex, Antigravity (Homebrew's `agy`) and OpenCode (`opencode acp`).
///
/// Candidates are tried innermost first; the first hit wins.
pub fn runtime_binary_candidates(driver: &DriverKind) -> Vec<String> {
    match driver {
        // Homebrew (and the vendor installer) ship the Antigravity CLI as `agy`. Prefer the
        // canonical short name: an unrelated `antigravity` earlier on PATH would otherwise
        // shadow the real CLI and the probe would hand back a stranger's version banner.
        DriverKind::Antigravity => vec!["agy".to_string(), "antigravity".to_string()],
        DriverKind::Codex => vec!["codex".to_string()],
        DriverKind::Claude => vec!["claude".to_string()],
        // OpenCode and CodeBuddy have first-class drivers; their executables are still
        // discovered on `PATH` exactly like any other local engine.
        DriverKind::OpenCode => vec![OPENCODE_AGENT_ID.to_string()],
        DriverKind::CodeBuddy => vec!["codebuddy".to_string(), "codebuddy-code".to_string()],
        // Direct HTTP API needs no local CLI executable.
        DriverKind::DirectHttp => Vec::new(),
        // A generic ACP instance resolves its executable through the registry or the
        // runtime ledger, so probing `PATH` here would guess the wrong agent.
        DriverKind::GenericAcp => Vec::new(),
        DriverKind::Custom(slug) => vec![slug.clone()],
    }
}

/// Base launch arguments recorded for a runtime discovered on the host `PATH`.
///
/// OpenCode only speaks ACP through its `acp` sub-command, so the ledger stores that
/// sub-command instead of teaching every caller about one vendor.
pub fn default_launch_args(driver: &DriverKind) -> Vec<String> {
    match driver {
        DriverKind::OpenCode => vec!["acp".to_string()],
        DriverKind::Custom(slug) if slug == OPENCODE_AGENT_ID => vec!["acp".to_string()],
        DriverKind::CodeBuddy => vec!["--acp".to_string()],
        DriverKind::Custom(slug) if matches!(slug.as_str(), "codebuddy" | "codebuddy-code") => {
            vec!["--acp".to_string()]
        }
        _ => Vec::new(),
    }
}

/// Ledger/registry identifier of the locally installed OpenCode ACP agent.
pub const OPENCODE_AGENT_ID: &str = "opencode";

/// A prebuilt binary / binary archive build for the current host.
#[derive(Clone, Debug)]
pub struct BinaryArchiveInstall {
    /// HTTPS URL of the archive (or of a single executable).
    pub archive_url: String,
    /// Upstream SHA-256. When absent the install uses
    /// [`VerificationPolicy::AllowUnsigned`], which only a trusted remote source
    /// (HTTPS, or loopback HTTP) may use.
    pub sha256: Option<String>,
    /// Size hint for progress reporting only.
    pub size: Option<u64>,
    /// Executable path inside the archive (`./bin/agent`), or a bare file name
    /// when the artifact is a single executable.
    pub command: String,
    /// Strict SemVer version to record and place the version directory under.
    pub version: String,
    /// Literal launch arguments declared by the registry entry.
    pub args: Vec<String>,
    /// Launch environment the registry entry declares.
    pub env: BTreeMap<String, String>,
}

/// An isolated `npx` / `uvx` runtime pinned to a declared version.
#[derive(Clone, Debug)]
pub struct PackageRuntimeInstall {
    pub kind: PackageRunnerKind,
    /// Raw registry reference, e.g. `@scope/name@1.2.3` or `tool==1.2.3`.
    pub package: String,
    /// Version to pin when the reference itself is unpinned.
    pub version: Option<String>,
    pub args: Vec<String>,
    pub env: BTreeMap<String, String>,
}

/// A locally registered command, always stored in manually-maintained mode.
#[derive(Clone, Debug)]
pub struct CustomRuntimeRegistration {
    /// Absolute executable path, or a bare command resolved on `PATH`.
    pub executable: String,
    /// Literal arguments (never shell-expanded).
    pub args: Vec<String>,
    pub env: BTreeMap<String, String>,
    pub version: Option<String>,
}

/// What a managed upgrade installs. Custom commands are never upgradeable.
#[derive(Clone, Debug)]
pub enum ManagedRuntimeRequest {
    Binary(BinaryArchiveInstall),
    Package(PackageRuntimeInstall),
}

/// Result of preparing one install form, before it is written to the ledger.
#[derive(Clone, Debug)]
pub struct InstalledRuntime {
    pub form: RuntimeForm,
    pub binary_path: PathBuf,
    pub managed_dir: Option<PathBuf>,
    pub version: Option<String>,
    pub launch_args: Vec<String>,
    pub env: BTreeMap<String, String>,
}

/// Orchestrates the managed install forms over the shared package toolbox.
#[derive(Clone)]
pub struct RuntimeInstaller {
    artifact_installer: Arc<ArtifactInstaller>,
    runner_host: RunnerHost,
}

impl std::fmt::Debug for RuntimeInstaller {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("RuntimeInstaller")
            .field("runner_host", &self.runner_host)
            .finish_non_exhaustive()
    }
}

impl RuntimeInstaller {
    pub fn new(artifact_installer: Arc<ArtifactInstaller>, runner_host: RunnerHost) -> Self {
        Self {
            artifact_installer,
            runner_host,
        }
    }

    /// Installs a prebuilt binary archive into `managed_root/<driver>/versions/<ver>`.
    pub async fn install_binary(
        &self,
        driver: &DriverKind,
        request: &BinaryArchiveInstall,
        managed_root: &Path,
        progress: Option<&ProgressCallback>,
    ) -> Result<InstalledRuntime, ProviderServiceError> {
        let version = parse_runtime_version(&request.version)?;
        let version_dir = managed_root
            .join(driver.as_str())
            .join("versions")
            .join(version.to_string());

        let format = archive_format(&request.archive_url);
        let command = normalize_command(&request.command)?;
        let sha = request.sha256.as_deref().unwrap_or("").trim();
        let mut spec = ArtifactSpec::new(
            ArtifactSource::remote(request.archive_url.clone()),
            format,
            sha,
        );
        if sha.is_empty() {
            spec = spec.with_verification(VerificationPolicy::AllowUnsigned);
        }
        if let Some(size) = request.size {
            spec = spec.with_size(size);
        }
        if format == ArtifactFormat::Binary {
            // A single-executable artifact may target a relative file path inside
            // the staged version directory; stage it under that exact relative path.
            spec = spec.with_binary_name(command.clone());
        }
        let expected_command = command.clone();
        spec = spec.with_verifier(move |staged_dir| {
            let candidate = staged_dir.join(&expected_command);
            if candidate.is_file() {
                Ok(())
            } else {
                Err(format!(
                    "installed archive did not provide an executable at '{expected_command}'"
                ))
            }
        });

        self.artifact_installer
            .install(&spec, &version_dir, bridge_progress(progress))
            .await?;

        let binary_path = version_dir.join(&command);
        ensure_file(&binary_path).await?;
        make_executable(&binary_path).await?;

        Ok(InstalledRuntime {
            form: RuntimeForm::BinaryArchive,
            binary_path,
            managed_dir: Some(version_dir),
            version: Some(version.to_string()),
            launch_args: request.args.clone(),
            env: request.env.clone(),
        })
    }

    /// Prepares an isolated `npx` / `uvx` environment and its controlled launch vector.
    pub async fn install_package(
        &self,
        driver: &DriverKind,
        request: &PackageRuntimeInstall,
        managed_root: &Path,
    ) -> Result<InstalledRuntime, ProviderServiceError> {
        let (name, reference_version) = parse_package_reference(request.kind, &request.package)?;
        let pinned = reference_version.or_else(|| request.version.clone());
        let mut spec = PackageRunnerSpec::new(request.kind, name);
        if let Some(version) = pinned.as_deref() {
            spec = spec.with_version(version).map_err(map_runner_error)?;
        }
        let executable = self
            .runner_host
            .probe(request.kind)
            .await
            .map_err(map_runner_error)?;

        let version_dir = managed_root
            .join(driver.as_str())
            .join("versions")
            .join(pinned.as_deref().unwrap_or("unversioned"));
        let env_root = version_dir.join("runner");

        let environment = ManagedRunnerEnvironment::prepare(&env_root, request.kind)
            .await
            .map_err(map_runner_error)?;
        let launch = spec
            .launch(&executable, &environment, &request.args)
            .map_err(map_runner_error)?;

        // Registry-provided environment variables cannot override the runner's
        // isolated prefix/cache/tool configuration variables.
        let mut env: BTreeMap<String, String> = request.env.clone();
        env.extend(launch.env().clone());

        let form = match request.kind {
            PackageRunnerKind::Npx => RuntimeForm::Npx,
            PackageRunnerKind::Uvx => RuntimeForm::Uvx,
        };
        Ok(InstalledRuntime {
            form,
            binary_path: launch.program().to_path_buf(),
            managed_dir: Some(version_dir),
            version: pinned,
            launch_args: launch.args().to_vec(),
            env,
        })
    }
}

/// Validates and normalizes a locally registered custom command.
///
/// The executable is resolved to an absolute path when it names a real file or
/// a `PATH` command; a bare, unresolvable name is kept verbatim so the OS can
/// resolve it at launch. Arguments are stored literally and never expanded.
pub async fn prepare_custom(
    request: &CustomRuntimeRegistration,
) -> Result<InstalledRuntime, ProviderServiceError> {
    let raw = request.executable.trim();
    if raw.is_empty() || raw.contains('\0') {
        return Err(ProviderServiceError::invalid(
            "custom runtime executable must be a non-empty path",
        ));
    }
    for argument in &request.args {
        if argument.contains('\0') {
            return Err(ProviderServiceError::invalid(
                "custom runtime arguments must not contain NUL bytes",
            ));
        }
    }
    let resolved = if Path::new(raw).is_absolute() {
        PathBuf::from(raw)
    } else {
        let raw_owned = raw.to_string();
        tokio::task::spawn_blocking(move || which::which(&raw_owned))
            .await
            .ok()
            .and_then(Result::ok)
            .unwrap_or_else(|| PathBuf::from(raw))
    };
    Ok(InstalledRuntime {
        form: RuntimeForm::CustomCommand,
        binary_path: resolved,
        managed_dir: None,
        version: request.version.clone(),
        launch_args: request.args.clone(),
        env: request.env.clone(),
    })
}

/// Removes a managed version tree strictly inside `managed_root`.
///
/// The caller must have already resolved the record's managed directory; this
/// function only enforces the boundary through [`plugin_manager::ManagedRoot`].
pub async fn remove_managed(
    managed_dir: &Path,
    managed_root: &Path,
) -> Result<bool, ProviderServiceError> {
    let root = plugin_manager::ManagedRoot::new(managed_root.to_path_buf())?;
    Ok(root.remove_version_dir(managed_dir).await?)
}

/// Classifies whether a runtime record is app-owned and physically removable.
///
/// Managed ownership requires `source == managed` *and* a managed directory that
/// resolves — lexically and, when it exists, after canonicalization — to a strict
/// descendant of `managed_root`. Anything else (PATH discovery, read-only package
/// manager, user-supplied custom command) is manually maintained.
pub async fn managed_dir_if_owned(
    record: &crate::domain::ProviderRuntimeRecord,
    managed_root: &Path,
    anchors: &crate::paths::PathAnchors,
) -> Option<PathBuf> {
    if record.source != crate::domain::RuntimeSource::Managed {
        return None;
    }
    if record.form.is_some_and(|form| !form.is_managed()) {
        return None;
    }
    let managed_dir = record.managed_dir.as_deref()?;
    let expanded = anchors.expand(managed_dir);
    if !is_strict_descendant(managed_root, &expanded) {
        return None;
    }
    if tokio::fs::symlink_metadata(&expanded).await.is_ok() {
        let root_real = tokio::fs::canonicalize(managed_root).await.ok()?;
        let dir_real = tokio::fs::canonicalize(&expanded).await.ok()?;
        if !is_strict_descendant(&root_real, &dir_real) {
            return None;
        }
    }
    // A binary archive's executable must also resolve inside its version dir.
    if record.form == Some(RuntimeForm::BinaryArchive) {
        let binary = anchors.expand(record.binary_path.as_deref()?);
        if !is_strict_descendant(&expanded, &binary) {
            return None;
        }
        if tokio::fs::symlink_metadata(&binary).await.is_ok() {
            let dir_real = tokio::fs::canonicalize(&expanded).await.ok()?;
            let bin_real = tokio::fs::canonicalize(&binary).await.ok()?;
            if !is_strict_descendant(&dir_real, &bin_real) {
                return None;
            }
        }
    }
    Some(expanded)
}

/// Whether `candidate` is a strict, normalized descendant of `root`.
///
/// This is a thin wrapper over [`plugin_manager::ManagedRoot`]'s containment
/// primitive so the ownership check and the removal primitive can never drift:
/// both reject `..`/`.`, the root itself, and anything outside it.
fn is_strict_descendant(root: &Path, candidate: &Path) -> bool {
    match plugin_manager::ManagedRoot::new(root) {
        Ok(root) => root.resolve_strict(candidate).is_ok(),
        Err(_) => false,
    }
}

fn parse_runtime_version(raw: &str) -> Result<Version, ProviderServiceError> {
    Version::parse(raw).map_err(|error| {
        ProviderServiceError::invalid(format!(
            "runtime version '{raw}' is not strict semver: {error}"
        ))
    })
}

/// Strips a query string and infers the artifact format from the URL path.
fn archive_format(url: &str) -> ArtifactFormat {
    let path = url.split(['?', '#']).next().unwrap_or(url);
    ArtifactFormat::from_name(path).unwrap_or(ArtifactFormat::Binary)
}

/// Normalizes the registry's `cmd` into a portable relative path.
fn normalize_command(raw: &str) -> Result<String, ProviderServiceError> {
    let trimmed = raw.trim().replace('\\', "/");
    let trimmed = trimmed.trim_start_matches("./");
    if trimmed.is_empty() {
        return Err(ProviderServiceError::invalid(
            "archive command must be a relative executable path",
        ));
    }
    if trimmed.starts_with('/')
        || trimmed
            .split('/')
            .any(|segment| segment == ".." || segment.is_empty())
    {
        return Err(ProviderServiceError::invalid(
            "archive command must be a portable relative path",
        ));
    }
    Ok(trimmed.to_string())
}

/// Splits a registry package reference into a validated name and optional pinned version.
fn parse_package_reference(
    kind: PackageRunnerKind,
    raw: &str,
) -> Result<(PackageName, Option<String>), ProviderServiceError> {
    let (name, version) = match kind {
        PackageRunnerKind::Npx => split_npm_reference(raw.trim()),
        PackageRunnerKind::Uvx => match raw.trim().split_once("==") {
            Some((name, version)) if !version.is_empty() => {
                (name.to_string(), Some(version.to_string()))
            }
            Some((name, _)) => (name.to_string(), None),
            None => (raw.trim().to_string(), None),
        },
    };
    let name = PackageName::parse(kind, &name).map_err(map_runner_error)?;
    Ok((name, version))
}

/// Splits `name@version` / `@scope/name@version` on the last `@` that is not the scope marker.
fn split_npm_reference(raw: &str) -> (String, Option<String>) {
    let search_from = usize::from(raw.starts_with('@'));
    match raw[search_from..].rfind('@') {
        Some(offset) if !raw[search_from + offset + 1..].is_empty() => {
            let split = search_from + offset;
            (raw[..split].to_string(), Some(raw[split + 1..].to_string()))
        }
        _ => (raw.to_string(), None),
    }
}

async fn ensure_file(path: &Path) -> Result<(), ProviderServiceError> {
    match tokio::fs::metadata(path).await {
        Ok(metadata) if metadata.is_file() => Ok(()),
        Ok(_) => Err(ProviderServiceError::invalid(format!(
            "installed archive did not provide an executable at '{}'",
            path.display()
        ))),
        Err(_) => Err(ProviderServiceError::invalid(format!(
            "installed archive is missing the declared executable '{}'",
            path.display()
        ))),
    }
}

#[cfg(unix)]
async fn make_executable(path: &Path) -> Result<(), ProviderServiceError> {
    use std::os::unix::fs::PermissionsExt;
    tokio::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).await?;
    Ok(())
}

#[cfg(not(unix))]
async fn make_executable(_path: &Path) -> Result<(), ProviderServiceError> {
    Ok(())
}

fn bridge_progress(progress: Option<&ProgressCallback>) -> ProgressReporter {
    match progress {
        Some(callback) => {
            let callback = Arc::clone(callback);
            ProgressReporter::from_fn(move |tick: plugin_manager::ArtifactProgress| {
                callback(ProviderProgress {
                    phase: tick.phase.label().to_string(),
                    completed: tick.done,
                    total: (tick.total > 0).then_some(tick.total),
                    message: None,
                });
            })
        }
        None => ProgressReporter::none(),
    }
}

fn map_runner_error(error: plugin_manager::PackageRunnerError) -> ProviderServiceError {
    match error {
        plugin_manager::PackageRunnerError::HostCommandMissing { runner, hint, .. } => {
            ProviderServiceError::RuntimeHostMissing {
                runner: runner.command().to_string(),
                hint,
            }
        }
        other => ProviderServiceError::PackageRunner(other),
    }
}

#[cfg(test)]
#[path = "runtime_tests.rs"]
mod tests;

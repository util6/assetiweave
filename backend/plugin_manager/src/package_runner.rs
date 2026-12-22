//! Managed package-runner environment primitives.
//!
//! Some package sources are not archives at all: they are references to a
//! registry package that a host tool (`npx`, `uvx`) resolves at launch time.
//! This module owns the *host-agnostic mechanics* of that shape and nothing
//! else:
//!
//! 1. **Package reference validation** — [`PackageName`] and
//!    [`PackageRunnerSpec`] reject anything that could be read as a path
//!    segment, a command-line option or a shell token.
//! 2. **Host discovery** — [`RunnerHost::probe`] resolves the real executable
//!    once, per platform, and reports a structured prerequisite error instead
//!    of silently falling back to a globally installed copy.
//! 3. **Isolated environment** — [`ManagedRunnerEnvironment::prepare`] creates
//!    an npm prefix/cache/config set or a Python tool/cache set under a caller
//!    supplied root and returns the environment variables that pin the host
//!    tool inside it.
//! 4. **Literal launch vector** — [`PackageRunnerSpec::launch`] returns a
//!    program plus an argument vector. There is no shell, no `-c`, no glob and
//!    no variable expansion anywhere on this path.
//!
//! Nothing here downloads, installs or spawns. Preparing the environment is a
//! filesystem-only operation, so callers stay in control of when a process is
//! started.
//!
//! ```no_run
//! use std::path::Path;
//! use plugin_manager::{PackageName, PackageRunnerKind, PackageRunnerSpec};
//!
//! # async fn run() -> Result<(), plugin_manager::PackageRunnerError> {
//! let spec = PackageRunnerSpec::new(
//!     PackageRunnerKind::Npx,
//!     PackageName::parse(PackageRunnerKind::Npx, "typescript")?,
//! )
//! .with_version("5.6.3")?;
//! let root = Path::new("/tmp/demo/runners");
//! let environment = plugin_manager::ManagedRunnerEnvironment::prepare(
//!     root,
//!     PackageRunnerKind::Npx,
//! )
//! .await?;
//! let executable = plugin_manager::RunnerHost::from_env().probe(spec.kind()).await?;
//! // `--outDir dist` is passed to the package binary, never to a shell.
//! let args = vec!["--outDir".to_string(), "dist".to_string()];
//! let launch = spec.launch(&executable, &environment, &args)?;
//! assert_eq!(launch.args()[0], "--yes");
//! assert_eq!(launch.env().len(), 4);
//! # Ok(())
//! # }
//! ```

use std::collections::BTreeMap;
use std::fmt;
use std::path::{Component, Path, PathBuf};

use semver::Version;
use serde::{Deserialize, Serialize};

use crate::error::PackageRunnerError;

/// Longest accepted package name, in bytes (npm's own ceiling).
const MAX_PACKAGE_NAME_LEN: usize = 214;

/// Which host package runner a spec targets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PackageRunnerKind {
    /// Node.js `npx`, shipped with npm.
    Npx,
    /// Python `uvx` (`uv tool run`), shipped with uv.
    Uvx,
}

impl PackageRunnerKind {
    /// The bare host command this runner needs.
    pub const fn command(self) -> &'static str {
        match self {
            Self::Npx => "npx",
            Self::Uvx => "uvx",
        }
    }

    /// Readable, actionable advice shown when the host command is missing.
    pub const fn install_hint(self) -> &'static str {
        match self {
            Self::Npx => {
                "install Node.js 18 or newer (npm and npx ship with it) \
                 and make sure it is on PATH"
            }
            Self::Uvx => {
                "install uv, which provides uvx \
                 (https://docs.astral.sh/uv/getting-started/installation/) \
                 and make sure it is on PATH"
            }
        }
    }
}

impl fmt::Display for PackageRunnerKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.command())
    }
}

/// A package reference that passed the literal-only whitelist.
///
/// The accepted grammar is deliberately narrow: ASCII letters, digits, `-`,
/// `_` and `.`, starting with a letter or digit, no `..`. A scoped npm name
/// (`@scope/name`) is additionally accepted **for `npx` only**, with exactly one
/// `/` and each segment obeying the same charset — this is a literal argv token,
/// never a path, so the scope slash is safe. Every other slash remains rejected.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct PackageName(String);

impl PackageName {
    /// Validate `raw` for the given runner and return the normalized name.
    pub fn parse(kind: PackageRunnerKind, raw: &str) -> Result<Self, PackageRunnerError> {
        let reject = |reason: &str| {
            Err(PackageRunnerError::InvalidPackageName {
                runner: kind,
                package: raw.to_string(),
                reason: reason.to_string(),
            })
        };

        if raw.trim().is_empty() {
            return reject("package name must not be empty");
        }
        if raw.len() > MAX_PACKAGE_NAME_LEN {
            return reject("package name must be at most 214 bytes");
        }
        if !raw.is_ascii() {
            return reject("package name must be ASCII");
        }
        if raw.contains("..") {
            return reject("package name must not contain `..`");
        }
        if let Some(scoped) = raw.strip_prefix('@') {
            if kind != PackageRunnerKind::Npx {
                return reject("scoped package names are only valid for npx");
            }
            let Some((scope, name)) = scoped.split_once('/') else {
                return reject("scoped npm package names must be written `@scope/name`");
            };
            if scope.is_empty() || name.is_empty() || name.contains('/') {
                return reject("scoped npm package name must have exactly one `/`");
            }
            if validate_segment(scope).is_none() || validate_segment(name).is_none() {
                return reject(
                    "scoped npm package segments must start with a letter or digit and use only [A-Za-z0-9._-]",
                );
            }
            return Ok(Self(raw.to_string()));
        }
        if let Some(bad) = raw
            .chars()
            .find(|c| !(c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.')))
        {
            return reject(&format!(
                "package name must not contain `{bad}` (path separator, shell metacharacter or unsupported character)"
            ));
        }
        match raw.chars().next() {
            Some(first) if first.is_ascii_alphanumeric() => {}
            Some(_) => return reject("package name must start with a letter or digit"),
            None => return reject("package name must not be empty"),
        }
        Ok(Self(raw.to_string()))
    }

    /// The validated literal name.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Validates one unscoped segment of a scoped npm name.
fn validate_segment(segment: &str) -> Option<()> {
    let first = segment.chars().next()?;
    if !first.is_ascii_alphanumeric() {
        return None;
    }
    if segment
        .chars()
        .any(|c| !(c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.')))
    {
        return None;
    }
    Some(())
}

impl fmt::Display for PackageName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// A runner plus a validated package reference and optional pinned version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackageRunnerSpec {
    kind: PackageRunnerKind,
    package: PackageName,
    version: Option<Version>,
}

impl PackageRunnerSpec {
    /// Build a spec for an unpinned package reference.
    pub fn new(kind: PackageRunnerKind, package: PackageName) -> Self {
        Self {
            kind,
            package,
            version: None,
        }
    }

    /// Pin the package to a strict SemVer version.
    ///
    /// Tags and ranges (`latest`, `^1.2.3`) are rejected: they resolve to
    /// different bytes on different days, so a managed environment could never
    /// report a stable identity for them.
    pub fn with_version(mut self, version: &str) -> Result<Self, PackageRunnerError> {
        let parsed =
            Version::parse(version).map_err(|err| PackageRunnerError::InvalidPackageVersion {
                package: self.package.as_str().to_string(),
                version: version.to_string(),
                reason: err.to_string(),
            })?;
        self.version = Some(parsed);
        Ok(self)
    }

    /// Which host runner this spec targets.
    pub fn kind(&self) -> PackageRunnerKind {
        self.kind
    }

    /// The validated package name.
    pub fn package(&self) -> &PackageName {
        &self.package
    }

    /// The pinned version, when the caller declared one.
    pub fn version(&self) -> Option<&Version> {
        self.version.as_ref()
    }

    /// The literal requirement string for the runner's ecosystem.
    pub fn requirement(&self) -> String {
        match (self.kind, self.version.as_ref()) {
            (PackageRunnerKind::Npx, Some(version)) => {
                format!("{}@{}", self.package.as_str(), version)
            }
            (PackageRunnerKind::Uvx, Some(version)) => {
                format!("{}=={}", self.package.as_str(), version)
            }
            (_, None) => self.package.as_str().to_string(),
        }
    }

    /// Build a literal launch vector for an already prepared environment.
    ///
    /// The returned program is the resolved host executable and every argument
    /// is one exact string: no `sh -c`, no globbing, no variable expansion, no
    /// re-quoting. `--` terminates the host runner's own flags before the
    /// package target and literal `args`, so runner options and target
    /// arguments cannot collide without injecting a stray `"--"` into target `argv`.
    ///
    /// The caller starts a process; this function never does. Start it in a
    /// neutral working directory (the managed root is a good choice) so a
    /// project-level config file cannot leak into the run.
    pub fn launch(
        &self,
        executable: &RunnerExecutable,
        environment: &ManagedRunnerEnvironment,
        args: &[String],
    ) -> Result<RunnerLaunch, PackageRunnerError> {
        let mismatch = |actual: PackageRunnerKind| PackageRunnerError::EnvironmentMismatch {
            expected: self.kind,
            actual,
        };
        if environment.kind() != self.kind {
            return Err(mismatch(environment.kind()));
        }
        if executable.kind() != self.kind {
            return Err(mismatch(executable.kind()));
        }

        let mut argv = Vec::with_capacity(args.len() + 4);
        match self.kind {
            PackageRunnerKind::Npx => {
                // Non-interactive: a missing package must fail, never block on a
                // `Need to install the following packages` prompt. Terminate `npx`
                // options before the positional package spec.
                argv.push("--yes".to_string());
                argv.push("--".to_string());
                argv.push(self.requirement());
            }
            PackageRunnerKind::Uvx => {
                // Pin exact versions via `--from <pkg>==<ver>` so the command
                // name stays clean, and terminate `uvx` options before `[COMMAND]`.
                if self.version.is_some() {
                    argv.push("--from".to_string());
                    argv.push(self.requirement());
                }
                argv.push("--".to_string());
                argv.push(self.package.as_str().to_string());
            }
        }
        argv.extend(args.iter().cloned());

        Ok(RunnerLaunch {
            program: executable.program().to_path_buf(),
            args: argv,
            env: environment.env().clone(),
        })
    }
}

/// Directory roles inside a managed runner environment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ManagedRunnerDir {
    /// npm install prefix (`npm_config_prefix`).
    NpmPrefix,
    /// npm cache, which also holds the `_npx` installs (`npm_config_cache`).
    NpmCache,
    /// Per-environment user config file (`npm_config_userconfig`).
    NpmUserConfig,
    /// Python tool environment root (`UV_TOOL_DIR`).
    UvToolDir,
    /// Python tool executables (`UV_TOOL_BIN_DIR`).
    UvToolBinDir,
    /// Python package cache (`UV_CACHE_DIR`).
    UvCacheDir,
    /// Python interpreter cache (`UV_PYTHON_INSTALL_DIR`).
    UvPythonInstallDir,
}

/// A resolved, shell-free process launch vector.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunnerLaunch {
    program: PathBuf,
    args: Vec<String>,
    env: BTreeMap<String, String>,
}

impl RunnerLaunch {
    /// The resolved host executable to start.
    pub fn program(&self) -> &Path {
        &self.program
    }

    /// The literal argument vector, in order.
    pub fn args(&self) -> &[String] {
        &self.args
    }

    /// The environment overrides the host tool must be started with.
    pub fn env(&self) -> &BTreeMap<String, String> {
        &self.env
    }
}

/// The directories and environment overrides that pin a runner to one root.
#[derive(Debug, Clone)]
pub struct ManagedRunnerEnvironment {
    root: PathBuf,
    kind: PackageRunnerKind,
    dirs: BTreeMap<ManagedRunnerDir, PathBuf>,
    env: BTreeMap<String, String>,
}

impl ManagedRunnerEnvironment {
    /// Idempotently create the isolated layout for `kind` under `root`.
    ///
    /// Repeated calls with the same root and kind are safe: directories are
    /// created only when missing and config files are never overwritten.
    pub async fn prepare(root: &Path, kind: PackageRunnerKind) -> Result<Self, PackageRunnerError> {
        Self::validate_root(root)?;
        let mut dirs = BTreeMap::new();
        let mut env = BTreeMap::new();
        match kind {
            PackageRunnerKind::Npx => {
                let base = root.join("npm");
                let prefix = base.join("prefix");
                let cache = base.join("cache");
                let config = base.join("config");
                let userconfig = config.join("npmrc");
                let globalconfig = config.join("global-npmrc");
                for dir in [&prefix, &cache, &config] {
                    create_dir(dir).await?;
                }
                ensure_file(&userconfig).await?;
                ensure_file(&globalconfig).await?;

                dirs.insert(ManagedRunnerDir::NpmPrefix, prefix.clone());
                dirs.insert(ManagedRunnerDir::NpmCache, cache.clone());
                dirs.insert(ManagedRunnerDir::NpmUserConfig, userconfig.clone());

                // npm reads every one of these from the environment, so the
                // managed copy never consults `~/.npmrc` or `/etc/npmrc`.
                env.insert("npm_config_prefix".to_string(), path_string(&prefix));
                env.insert("npm_config_cache".to_string(), path_string(&cache));
                env.insert(
                    "npm_config_userconfig".to_string(),
                    path_string(&userconfig),
                );
                env.insert(
                    "npm_config_globalconfig".to_string(),
                    path_string(&globalconfig),
                );
            }
            PackageRunnerKind::Uvx => {
                let base = root.join("uv");
                let tools = base.join("tools");
                let bin = base.join("bin");
                let cache = base.join("cache");
                let python = base.join("python");
                for dir in [&tools, &bin, &cache, &python] {
                    create_dir(dir).await?;
                }

                dirs.insert(ManagedRunnerDir::UvToolDir, tools.clone());
                dirs.insert(ManagedRunnerDir::UvToolBinDir, bin.clone());
                dirs.insert(ManagedRunnerDir::UvCacheDir, cache.clone());
                dirs.insert(ManagedRunnerDir::UvPythonInstallDir, python.clone());

                // `uv` honours these on every platform and never edits a shell
                // profile or a user-level tool directory when they are set.
                env.insert("UV_TOOL_DIR".to_string(), path_string(&tools));
                env.insert("UV_TOOL_BIN_DIR".to_string(), path_string(&bin));
                env.insert("UV_CACHE_DIR".to_string(), path_string(&cache));
                env.insert("UV_PYTHON_INSTALL_DIR".to_string(), path_string(&python));
            }
        }
        Ok(Self {
            root: root.to_path_buf(),
            kind,
            dirs,
            env,
        })
    }

    /// Whether `root` is a safe place to build a managed environment.
    pub fn validate_root(root: &Path) -> Result<(), PackageRunnerError> {
        let reason = if !root.is_absolute() {
            Some("root must be an absolute path")
        } else if root
            .components()
            .any(|c| matches!(c, Component::ParentDir | Component::CurDir))
        {
            Some("root must not contain `.` or `..` segments")
        } else if !root.components().any(|c| matches!(c, Component::Normal(_))) {
            Some("root must name a directory below the filesystem root")
        } else if root.to_str().is_none() {
            Some("root must be valid UTF-8 so it can be exported as an environment variable")
        } else {
            None
        };
        match reason {
            Some(reason) => Err(PackageRunnerError::UnsafeRoot {
                path: root.to_path_buf(),
                reason: reason.to_string(),
            }),
            None => Ok(()),
        }
    }

    /// The managed root this environment lives in.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Which runner this environment belongs to.
    pub fn kind(&self) -> PackageRunnerKind {
        self.kind
    }

    /// Resolve a directory role to its absolute path.
    pub fn dir(&self, which: ManagedRunnerDir) -> Option<&Path> {
        self.dirs.get(&which).map(PathBuf::as_path)
    }

    /// The environment overrides to apply when launching the host tool.
    pub fn env(&self) -> &BTreeMap<String, String> {
        &self.env
    }
}

fn io_error(path: &Path, source: std::io::Error) -> PackageRunnerError {
    PackageRunnerError::Io {
        path: path.to_path_buf(),
        source,
    }
}

async fn create_dir(dir: &Path) -> Result<(), PackageRunnerError> {
    tokio::fs::create_dir_all(dir)
        .await
        .map_err(|source| io_error(dir, source))
}

/// Create an empty config file only when it is absent, so a second `prepare`
/// never erases a config the caller wrote between calls.
async fn ensure_file(path: &Path) -> Result<(), PackageRunnerError> {
    match tokio::fs::try_exists(path).await {
        Ok(true) => Ok(()),
        Ok(false) => tokio::fs::write(path, b"")
            .await
            .map_err(|source| io_error(path, source)),
        Err(source) => Err(io_error(path, source)),
    }
}

fn path_string(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

/// Host platform, carried explicitly so probing is testable on any machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HostPlatform {
    /// macOS, Linux and other POSIX hosts: one bare, executable-bit file.
    Unix,
    /// Windows: `CreateProcess` only starts real executables, so command
    /// shims (`.cmd` / `.bat`) must be resolved explicitly.
    Windows,
}

impl HostPlatform {
    /// The platform this build is running on.
    pub fn current() -> Self {
        if cfg!(windows) {
            Self::Windows
        } else {
            Self::Unix
        }
    }

    fn candidate_names(self, kind: PackageRunnerKind) -> &'static [&'static str] {
        match (self, kind) {
            (Self::Unix, PackageRunnerKind::Npx) => &["npx"],
            (Self::Unix, PackageRunnerKind::Uvx) => &["uvx"],
            (Self::Windows, PackageRunnerKind::Npx) => &["npx.cmd", "npx.exe", "npx.bat"],
            (Self::Windows, PackageRunnerKind::Uvx) => &["uvx.exe", "uvx.cmd", "uvx.bat"],
        }
    }
}

/// How the resolved host file can be started.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExecutableVariant {
    /// A real executable (`npx`, `npx.exe`).
    Native,
    /// A Windows command shim (`.cmd` / `.bat`) that `CreateProcess` cannot
    /// start directly; the caller must route it through `cmd.exe`.
    WindowsScript,
}

/// The host executable resolved for one runner kind.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunnerExecutable {
    program: PathBuf,
    kind: PackageRunnerKind,
    variant: ExecutableVariant,
}

impl RunnerExecutable {
    /// Absolute path of the resolved host command.
    pub fn program(&self) -> &Path {
        &self.program
    }

    /// Which runner this executable belongs to.
    pub fn kind(&self) -> PackageRunnerKind {
        self.kind
    }

    /// Whether the host file is a native executable or a Windows shim.
    pub fn variant(&self) -> ExecutableVariant {
        self.variant
    }

    /// Whether the caller must start this file through `cmd.exe`.
    pub fn requires_windows_shell(&self) -> bool {
        self.variant == ExecutableVariant::WindowsScript
    }
}

/// Where to look for host commands, and under which platform rules.
#[derive(Debug, Clone)]
pub struct RunnerHost {
    search_path: Vec<PathBuf>,
    platform: HostPlatform,
}

impl RunnerHost {
    /// Build a host from explicit search directories and platform rules.
    pub fn new(search_path: Vec<PathBuf>, platform: HostPlatform) -> Self {
        Self {
            search_path: search_path
                .into_iter()
                .filter(|path| !path.as_os_str().is_empty())
                .collect(),
            platform,
        }
    }

    /// Build a host from this process's `PATH` and current platform.
    // Explicit host env boundary: process PATH discovery for package runner (ADR-0029 T05).
    #[allow(clippy::disallowed_methods)]
    pub fn from_env() -> Self {
        let search_path = std::env::var_os("PATH")
            .map(|path| std::env::split_paths(&path).collect())
            .unwrap_or_default();
        Self::new(search_path, HostPlatform::current())
    }

    /// The platform rules this host probes under.
    pub fn platform(&self) -> HostPlatform {
        self.platform
    }

    /// Resolve the host command for `kind`, or explain how to install it.
    ///
    /// There is no fallback: a missing command is always a structured
    /// [`PackageRunnerError::HostCommandMissing`], never a bare command name
    /// handed to the OS for a second, opaque lookup.
    pub async fn probe(
        &self,
        kind: PackageRunnerKind,
    ) -> Result<RunnerExecutable, PackageRunnerError> {
        for dir in &self.search_path {
            for name in self.platform.candidate_names(kind) {
                let candidate = dir.join(name);
                let Ok(metadata) = tokio::fs::metadata(&candidate).await else {
                    continue;
                };
                let mut runnable = metadata.is_file();
                #[cfg(unix)]
                if runnable && self.platform == HostPlatform::Unix {
                    use std::os::unix::fs::PermissionsExt;
                    runnable = metadata.permissions().mode() & 0o111 != 0;
                }
                if !runnable {
                    continue;
                }
                let variant = match self.platform {
                    HostPlatform::Unix => ExecutableVariant::Native,
                    HostPlatform::Windows => windows_variant(name),
                };
                return Ok(RunnerExecutable {
                    program: candidate,
                    kind,
                    variant,
                });
            }
        }
        Err(PackageRunnerError::HostCommandMissing {
            runner: kind,
            searched: self.search_path.clone(),
            hint: kind.install_hint().to_string(),
        })
    }
}

/// Windows looks a bare `npx` up through `PATHEXT`, which is not something this
/// crate can reproduce, so only explicit suffixes count as runnable there.
fn windows_variant(name: &str) -> ExecutableVariant {
    if name.ends_with(".cmd") || name.ends_with(".bat") {
        ExecutableVariant::WindowsScript
    } else {
        ExecutableVariant::Native
    }
}

#[cfg(test)]
#[path = "package_runner_tests.rs"]
mod tests;

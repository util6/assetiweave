//! Verified artifact installation: download, hash, unpack, atomically promote.
//!
//! This is the *only* way a plugin payload should reach its install directory.
//! It owns one narrow contract with no business vocabulary in it:
//!
//! ```text
//! ArtifactSpec  ──►  download (streamed, capped, hashed)
//!                ──►  verify  (mandatory SHA-256)
//!                ──►  extract (zip / tar.gz / single binary, all screened)
//!                ──►  verify  (optional caller-supplied validator)
//!                ──►  promote (atomic rename, previous version rolled back on failure)
//! ```
//!
//! ```no_run
//! use std::path::Path;
//! use plugin_manager::{
//!     ArtifactFormat, ArtifactInstaller, ArtifactSource, ArtifactSpec, ProgressReporter,
//! };
//!
//! # async fn run() -> Result<(), plugin_manager::RegistryError> {
//! let spec = ArtifactSpec::new(
//!     ArtifactSource::remote("https://example.test/pkg-1.0.0.zip"),
//!     ArtifactFormat::Zip,
//!     "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
//! );
//! let installer = ArtifactInstaller::with_defaults()?;
//! let installed = installer
//!     .install(
//!         &spec,
//!         Path::new("/tmp/demo/packages/demo/versions/1.0.0"),
//!         ProgressReporter::none(),
//!     )
//!     .await?;
//! println!("installed {} bytes into {}", installed.bytes, installed.target_dir.display());
//! # Ok(())
//! # }
//! ```
//!
//! ## Progress
//!
//! [`ProgressReporter`] receives byte-denominated ticks. The sequence always
//! starts at [`ArtifactPhase::Downloading`], passes through `Verifying`,
//! `Extracting` and `Committing`, and ends with a [`ArtifactPhase::Complete`]
//! tick whose `done == total` (i.e. 100%) — including for artifacts of unknown
//! remote size. Callers bridge these ticks into their own task pipelines.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use crate::artifact_download;
use crate::artifact_extract;
use crate::artifact_swap::{self, StagingDir};
use crate::error::RegistryError;
use crate::verify_policy::{expected_digest, VerificationPolicy};

/// Default ceiling for the bytes pulled over the wire (or read from disk).
pub const DEFAULT_MAX_DOWNLOAD_BYTES: u64 = 512 * 1024 * 1024;
/// Default ceiling for bytes produced by unpacking.
pub const DEFAULT_MAX_EXTRACTED_BYTES: u64 = 1024 * 1024 * 1024;
/// Default ceiling for archive entry count.
pub const DEFAULT_MAX_ENTRIES: usize = 10_000;
/// Default end-to-end budget for one artifact request.
pub const DEFAULT_DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(300);

/// Where an artifact's bytes come from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ArtifactSource {
    /// An `https://` URL (plaintext `http://` is only allowed on loopback).
    Remote {
        /// Absolute URL of the artifact.
        url: String,
    },
    /// A file already on this machine (developer mode, offline installs).
    Local {
        /// Path to the artifact.
        path: PathBuf,
    },
}

impl ArtifactSource {
    /// A remote artifact.
    pub fn remote(url: impl Into<String>) -> Self {
        Self::Remote { url: url.into() }
    }

    /// A local artifact file.
    pub fn local(path: impl Into<PathBuf>) -> Self {
        Self::Local { path: path.into() }
    }

    /// Classifies a raw string: `http(s)://` is remote, anything else is a path.
    pub fn parse(raw: &str) -> Self {
        if raw.starts_with("http://") || raw.starts_with("https://") {
            Self::remote(raw)
        } else {
            Self::local(raw)
        }
    }

    /// Whether the bytes must be fetched over HTTP.
    pub fn is_remote(&self) -> bool {
        matches!(self, Self::Remote { .. })
    }
}

/// On-disk shape of an artifact.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArtifactFormat {
    /// A `.zip` archive.
    Zip,
    /// A gzip-compressed tarball (`.tar.gz` / `.tgz`).
    TarGz,
    /// A single executable file, installed with the Unix executable bit set.
    Binary,
}

impl ArtifactFormat {
    /// Infers the format from a file name, or `None` when it is not typed.
    ///
    /// A bare name with no archive suffix is deliberately *not* guessed as
    /// [`ArtifactFormat::Binary`]: single-binary artifacts need an explicit
    /// executable name, so the caller must opt in.
    pub fn from_name(name: &str) -> Option<Self> {
        let lower = name.to_ascii_lowercase();
        if lower.ends_with(".zip") {
            return Some(Self::Zip);
        }
        if lower.ends_with(".tar.gz") || lower.ends_with(".tgz") {
            return Some(Self::TarGz);
        }
        None
    }

    /// Stable label used in error messages and task metadata.
    pub fn label(&self) -> &'static str {
        match self {
            Self::Zip => "zip",
            Self::TarGz => "tar.gz",
            Self::Binary => "binary",
        }
    }
}

/// Caller-supplied validator run against the *staged* payload.
///
/// Returning `Err(reason)` aborts the install before anything is promoted, so a
/// plugin manager can enforce its own manifest rules without this crate growing
/// knowledge of them.
pub type ArtifactVerifier = Arc<dyn Fn(&Path) -> Result<(), String> + Send + Sync>;

/// Everything needed to install one artifact version.
#[derive(Clone)]
pub struct ArtifactSpec {
    /// Where the bytes come from.
    pub source: ArtifactSource,
    /// How to unpack them.
    pub format: ArtifactFormat,
    /// Mandatory expected SHA-256 of the artifact *as downloaded*.
    pub sha256: String,
    /// Optional size hint, used only to make progress estimates nicer.
    pub size: Option<u64>,
    /// Executable name for [`ArtifactFormat::Binary`]; may be a relative path.
    pub binary_name: Option<String>,
    /// Optional post-extraction validator.
    pub verifier: Option<ArtifactVerifier>,
    /// How strictly the digest is enforced. Defaults to
    /// [`VerificationPolicy::RequireDigest`].
    pub verification: VerificationPolicy,
}

impl std::fmt::Debug for ArtifactSpec {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ArtifactSpec")
            .field("source", &self.source)
            .field("format", &self.format)
            .field("sha256", &self.sha256)
            .field("size", &self.size)
            .field("binary_name", &self.binary_name)
            .field("verifier", &self.verifier.is_some())
            .field("verification", &self.verification)
            .finish()
    }
}

impl ArtifactSpec {
    /// Builds a spec with no size hint, no binary name and no verifier.
    pub fn new(source: ArtifactSource, format: ArtifactFormat, sha256: impl Into<String>) -> Self {
        Self {
            source,
            format,
            sha256: sha256.into(),
            size: None,
            binary_name: None,
            verifier: None,
            verification: VerificationPolicy::RequireDigest,
        }
    }

    /// Overrides the digest-verification policy.
    ///
    /// The default ([`VerificationPolicy::RequireDigest`]) keeps the historical
    /// mandatory-hash contract. Choose [`VerificationPolicy::AllowUnsigned`] only
    /// for a trusted remote source that genuinely publishes no digest; every
    /// other safety rail still applies.
    pub fn with_verification(mut self, policy: VerificationPolicy) -> Self {
        self.verification = policy;
        self
    }

    /// Records the expected byte size (progress hint only; SHA-256 is the check).
    pub fn with_size(mut self, size: u64) -> Self {
        self.size = Some(size);
        self
    }

    /// Names the executable produced by a [`ArtifactFormat::Binary`] install.
    pub fn with_binary_name(mut self, name: impl Into<String>) -> Self {
        self.binary_name = Some(name.into());
        self
    }

    /// Attaches a validator that runs against the staged payload.
    pub fn with_verifier(
        mut self,
        verifier: impl Fn(&Path) -> Result<(), String> + Send + Sync + 'static,
    ) -> Self {
        self.verifier = Some(Arc::new(verifier));
        self
    }
}

/// Stage an install has reached.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArtifactPhase {
    /// Bytes are being pulled in.
    Downloading,
    /// The digest has been checked (or is about to be).
    Verifying,
    /// The payload is being unpacked into staging.
    Extracting,
    /// The staged payload is being promoted onto the target directory.
    Committing,
    /// The install finished; `done == total` and the fraction is 1.0.
    Complete,
}

impl ArtifactPhase {
    /// Short stable label, suitable for task-pipeline stage names.
    pub fn label(&self) -> &'static str {
        match self {
            Self::Downloading => "downloading",
            Self::Verifying => "verifying",
            Self::Extracting => "extracting",
            Self::Committing => "committing",
            Self::Complete => "complete",
        }
    }
}

/// One byte-denominated progress tick.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ArtifactProgress {
    /// Stage the install reached.
    pub phase: ArtifactPhase,
    /// Bytes processed so far.
    pub done: u64,
    /// Bytes expected in total, or 0 when the size is unknown.
    pub total: u64,
}

impl ArtifactProgress {
    /// Builds a tick.
    pub fn new(phase: ArtifactPhase, done: u64, total: u64) -> Self {
        Self { phase, done, total }
    }

    /// Completion in `0.0..=1.0`; 0.0 while the total is unknown.
    pub fn fraction(&self) -> f64 {
        if self.total == 0 {
            return 0.0;
        }
        (self.done as f64 / self.total as f64).clamp(0.0, 1.0)
    }

    /// Whether this is the terminal tick of a successful install.
    pub fn is_complete(&self) -> bool {
        self.phase == ArtifactPhase::Complete
    }
}

/// Type-erased progress sink. Cheap to clone, silent by default.
#[derive(Clone, Default)]
pub struct ProgressReporter(Option<Arc<dyn Fn(ArtifactProgress) + Send + Sync>>);

impl ProgressReporter {
    /// A reporter that drops every tick.
    pub fn none() -> Self {
        Self(None)
    }

    /// Wraps any closure.
    pub fn from_fn(report: impl Fn(ArtifactProgress) + Send + Sync + 'static) -> Self {
        Self(Some(Arc::new(report)))
    }

    /// Whether ticks go nowhere.
    pub fn is_silent(&self) -> bool {
        self.0.is_none()
    }

    /// Emits one tick.
    pub fn report(&self, progress: ArtifactProgress) {
        if let Some(report) = &self.0 {
            report(progress);
        }
    }
}

impl std::fmt::Debug for ProgressReporter {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_tuple("ProgressReporter")
            .field(&if self.is_silent() {
                "silent"
            } else {
                "callback"
            })
            .finish()
    }
}

/// Result of a successful install.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstalledArtifact {
    /// The version directory now holding the payload.
    pub target_dir: PathBuf,
    /// Digest the installed artifact matched.
    pub sha256: String,
    /// Size of the artifact as downloaded.
    pub bytes: u64,
    /// Number of files materialised.
    pub entries: usize,
    /// Whether a previously installed version was replaced.
    pub replaced_existing: bool,
}

/// Safety rails for one install.
#[derive(Debug, Clone)]
pub struct ArtifactInstallOptions {
    /// Hard cap on the artifact size, enforced while streaming.
    pub max_download_bytes: u64,
    /// Hard cap on unpacked bytes, enforced on real output.
    pub max_extracted_bytes: u64,
    /// Hard cap on archive entries.
    pub max_entries: usize,
    /// End-to-end budget for one remote request.
    pub download_timeout: Duration,
}

impl Default for ArtifactInstallOptions {
    fn default() -> Self {
        Self {
            max_download_bytes: DEFAULT_MAX_DOWNLOAD_BYTES,
            max_extracted_bytes: DEFAULT_MAX_EXTRACTED_BYTES,
            max_entries: DEFAULT_MAX_ENTRIES,
            download_timeout: DEFAULT_DOWNLOAD_TIMEOUT,
        }
    }
}

impl ArtifactInstallOptions {
    /// Whether the caps still leave room for a real artifact.
    ///
    /// Guards against a caller zeroing a cap by accident, which would make every
    /// install fail with a confusing "too large" error.
    pub fn is_usable(&self) -> bool {
        self.max_download_bytes > 0 && self.max_extracted_bytes > 0 && self.max_entries > 0
    }
}

/// Installs verified artifacts. Holds only an HTTP client and its tunables, so
/// it is cheap to keep for the lifetime of a service.
pub struct ArtifactInstaller {
    http: reqwest::Client,
    loopback_http: reqwest::Client,
    options: ArtifactInstallOptions,
}

impl ArtifactInstaller {
    /// Builds an installer with explicit tunables.
    pub fn new(options: ArtifactInstallOptions) -> Result<Self, RegistryError> {
        if !options.is_usable() {
            return Err(RegistryError::ClientBuild {
                message: "artifact byte and entry caps must be non-zero".to_string(),
            });
        }
        let user_agent = format!(
            "AssetIWeave/{} artifact-installer",
            env!("CARGO_PKG_VERSION")
        );
        let http = reqwest::Client::builder()
            .user_agent(user_agent.clone())
            .timeout(options.download_timeout)
            .redirect(reqwest::redirect::Policy::limited(5))
            .build()
            .map_err(|error| RegistryError::ClientBuild {
                message: error.to_string(),
            })?;
        let loopback_http = reqwest::Client::builder()
            .no_proxy()
            .user_agent(user_agent)
            .timeout(options.download_timeout)
            .redirect(reqwest::redirect::Policy::limited(5))
            .build()
            .map_err(|error| RegistryError::ClientBuild {
                message: error.to_string(),
            })?;
        Ok(Self {
            http,
            loopback_http,
            options,
        })
    }

    fn client_for_url(&self, url: &str) -> &reqwest::Client {
        if crate::client::is_loopback_http_url(url) {
            &self.loopback_http
        } else {
            &self.http
        }
    }

    /// Builds an installer with [`ArtifactInstallOptions::default`].
    pub fn with_defaults() -> Result<Self, RegistryError> {
        Self::new(ArtifactInstallOptions::default())
    }

    /// Active tunables.
    pub fn options(&self) -> &ArtifactInstallOptions {
        &self.options
    }

    /// Installs `spec` into `target_dir`, atomically.
    ///
    /// The target is a *version* directory (for example
    /// `packages/<id>/versions/<semver>`). It is replaced as a whole: on success
    /// it holds exactly the artifact's payload, and on failure it either keeps
    /// its previous contents or does not exist at all. Staging files never
    /// outlive the call.
    pub async fn install(
        &self,
        spec: &ArtifactSpec,
        target_dir: &Path,
        progress: ProgressReporter,
    ) -> Result<InstalledArtifact, RegistryError> {
        let expected = expected_digest(spec)?;
        let target = target_dir.to_path_buf();
        artifact_swap::validate_target(&target).await?;

        let staging = StagingDir::create(&target).await?;
        let outcome = self
            .stage(spec, &target, &staging, expected.as_deref(), &progress)
            .await;
        staging.remove().await;
        outcome
    }

    async fn stage(
        &self,
        spec: &ArtifactSpec,
        target: &Path,
        staging: &StagingDir,
        expected: Option<&str>,
        progress: &ProgressReporter,
    ) -> Result<InstalledArtifact, RegistryError> {
        let artifact_path = staging.artifact_path();
        let client = match &spec.source {
            ArtifactSource::Remote { url } => self.client_for_url(url),
            ArtifactSource::Local { .. } => &self.http,
        };
        let acquired = artifact_download::acquire(
            client,
            spec,
            artifact_path,
            expected,
            &self.options,
            progress,
        )
        .await?;
        progress.report(ArtifactProgress::new(
            ArtifactPhase::Verifying,
            acquired.bytes,
            acquired.bytes,
        ));

        let extracted = artifact_extract::extract(
            spec,
            artifact_path,
            staging.payload_path(),
            &self.options,
            progress,
        )
        .await?;

        if let Some(verifier) = spec.verifier.as_ref() {
            verifier(staging.payload_path())
                .map_err(|reason| RegistryError::ArtifactVerificationFailed { reason })?;
        }

        progress.report(ArtifactProgress::new(
            ArtifactPhase::Committing,
            acquired.bytes,
            acquired.bytes,
        ));
        let replaced_existing = artifact_swap::commit(staging.payload_path(), target).await?;
        progress.report(ArtifactProgress::new(
            ArtifactPhase::Complete,
            acquired.bytes,
            acquired.bytes,
        ));
        Ok(InstalledArtifact {
            target_dir: target.to_path_buf(),
            sha256: acquired.sha256,
            bytes: acquired.bytes,
            entries: extracted.entries,
            replaced_existing,
        })
    }
}

impl std::fmt::Debug for ArtifactInstaller {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ArtifactInstaller")
            .field("options", &self.options)
            .finish_non_exhaustive()
    }
}

/// Validates and canonicalises the mandatory digest.
pub(crate) fn normalize_sha256(raw: &str) -> Result<String, RegistryError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(RegistryError::ArtifactHashMissing);
    }
    if trimmed.len() != 64
        || !trimmed
            .chars()
            .all(|character| character.is_ascii_hexdigit())
    {
        return Err(RegistryError::ArtifactHashInvalid {
            value: raw.to_string(),
        });
    }
    Ok(trimmed.to_ascii_lowercase())
}

#[cfg(test)]
#[path = "artifact_tests.rs"]
mod tests;

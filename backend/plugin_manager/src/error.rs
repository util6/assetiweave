//! Error surface of the plugin registry substrate.
//!
//! Every variant carries enough context for the caller (Tauri command or `aiwc`)
//! to render an actionable message without re-deriving paths or URLs. The
//! [`RegistryError::code`] mapping is stable and meant for i18n keys.

use std::path::{Path, PathBuf};

use thiserror::Error;

use crate::package_runner::PackageRunnerKind;
use crate::redact::Redacted;

/// Failures raised while reading a plugin registry document.
#[derive(Debug, Error)]
pub enum RegistryError {
    /// The namespace cannot be used as a cache directory name.
    #[error("plugin registry namespace `{namespace}` is invalid: {reason}")]
    InvalidNamespace { namespace: String, reason: String },

    /// Neither `ASSETIWEAVE_HOME` nor a user home directory could be resolved.
    #[error("cannot resolve the AssetIWeave home directory for the plugin registry cache")]
    HomeNotResolved,

    /// The registry is unreachable **and** no cached copy exists on disk.
    ///
    /// This is deliberately distinct from a transport error that was absorbed by
    /// a cached copy: callers must be able to tell "showing an old catalog" from
    /// "there is nothing to show". The engine never fabricates an embedded
    /// document to hide this state.
    #[error("plugin registry `{namespace}` is unreachable and no cached copy exists ({reason})")]
    OfflineWithoutCache { namespace: String, reason: String },

    /// The server answered `304 Not Modified` although no cached copy exists.
    #[error("plugin registry `{namespace}` answered 304 but no cached copy exists locally")]
    UnexpectedNotModified { namespace: String },

    /// The server answered with a non-success status.
    #[error("plugin registry `{namespace}` request to {url} returned HTTP {status}")]
    HttpStatus {
        namespace: String,
        status: u16,
        url: String,
    },

    /// The response body exceeded the configured byte cap.
    #[error("plugin registry `{namespace}` document exceeds the {limit} byte cap")]
    DocumentTooLarge { namespace: String, limit: usize },

    /// The request never produced a usable response (DNS, connect, TLS, timeout).
    #[error("plugin registry `{namespace}` request failed: {message}")]
    Transport { namespace: String, message: String },

    /// A local-source path does not exist.
    #[error("local plugin registry source does not exist: {}", path.display())]
    LocalSourceNotFound { path: PathBuf },

    /// Filesystem failure while reading or writing the registry cache.
    #[error("plugin registry cache I/O failed for {}: {source}", path.display())]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },

    /// The cache metadata file could not be (de)serialized.
    #[error("plugin registry cache metadata is unreadable at {}: {message}", path.display())]
    Serialization { path: PathBuf, message: String },

    /// The HTTP client could not be constructed from the supplied configuration.
    #[error("plugin registry HTTP client could not be built: {message}")]
    ClientBuild { message: String },

    // -- artifact installation -------------------------------------------------
    /// No SHA-256 was supplied for an artifact.
    ///
    /// Installation is never allowed to proceed unverified: an artifact without
    /// a digest could have been swapped by a compromised mirror.
    #[error("artifact installation requires a sha256 digest")]
    ArtifactHashMissing,

    /// The supplied SHA-256 is not a 64 character hexadecimal digest.
    #[error("artifact sha256 `{value}` is not a 64 character hexadecimal digest")]
    ArtifactHashInvalid { value: String },

    /// The bytes on disk do not hash to the expected digest.
    #[error("artifact sha256 mismatch: expected {expected}, downloaded {actual}")]
    ArtifactHashMismatch { expected: String, actual: String },

    /// The artifact URL uses plaintext HTTP to a non-loopback host.
    ///
    /// Loopback is exempt so local developer mirrors and the in-process mock
    /// registry used by tests stay usable.
    #[error("artifact URL must use HTTPS (plaintext HTTP is only allowed on loopback): {url}")]
    ArtifactInsecureSource { url: String },

    /// A locally referenced artifact does not exist.
    #[error("artifact source does not exist: {}", path.display())]
    ArtifactSourceNotFound { path: PathBuf },

    /// The artifact download never produced a usable response.
    #[error("artifact request to {url} failed: {message}")]
    ArtifactTransport { url: String, message: String },

    /// The artifact server answered with a non-success status.
    #[error("artifact request to {url} returned HTTP {status}")]
    ArtifactHttpStatus { url: String, status: u16 },

    /// The download exceeded the configured byte cap and was abandoned.
    #[error("artifact download exceeded the {limit} byte cap after {actual} bytes")]
    ArtifactDownloadTooLarge { actual: u64, limit: u64 },

    /// The unpacked payload exceeded the configured byte cap.
    #[error("artifact expands beyond the {limit} byte cap")]
    ArtifactExtractedTooLarge { limit: u64 },

    /// The archive declares more entries than the configured cap.
    #[error("artifact contains more than {limit} entries")]
    ArtifactTooManyEntries { limit: usize },

    /// An archive entry would escape the staging root or is not portable.
    ///
    /// `reason` distinguishes traversal, reserved Windows device names,
    /// absolute paths and symlink/hardlink entries.
    #[error("artifact entry `{entry}` is not installable: {reason}")]
    ArtifactUnsafeEntry { entry: String, reason: String },

    /// Two archive entries map to the same path on a case-insensitive filesystem.
    #[error("artifact contains colliding paths: `{first}` and `{second}`")]
    ArtifactPathCollision { first: String, second: String },

    /// The archive could not be parsed (truncated, wrong format, bad deflate).
    #[error("artifact archive is corrupt: {reason}")]
    ArtifactCorrupt { reason: String },

    /// A caller-supplied verifier rejected the staged payload.
    #[error("artifact verification failed: {reason}")]
    ArtifactVerificationFailed { reason: String },

    /// The destination directory is not a safe installation target.
    #[error("artifact install target is unsafe: {} ({reason})", path.display())]
    ArtifactTargetUnsafe { path: PathBuf, reason: String },

    /// A managed directory cannot be removed because the target escapes the
    /// managed root, is a symlink, or is not a directory.
    ///
    /// Raised before the disk is touched, so this always means zero change.
    #[error("refusing to remove managed directory {}: {reason}", path.display())]
    ManagedPathUnsafe { path: PathBuf, reason: String },

    /// The staged payload could not be promoted to the target directory.
    ///
    /// `rolled_back` reports whether the previous version was restored and is
    /// therefore still runnable.
    #[error(
        "artifact install into {} failed: {reason} (previous version restored: {rolled_back})",
        path.display()
    )]
    ArtifactSwapFailed {
        path: PathBuf,
        reason: String,
        rolled_back: bool,
    },
}

impl RegistryError {
    /// Stable machine-readable code for Tauri/CLI callers.
    pub fn code(&self) -> &'static str {
        match self {
            Self::InvalidNamespace { .. } => "plugin_registry_invalid_namespace",
            Self::HomeNotResolved => "plugin_registry_home_not_resolved",
            Self::OfflineWithoutCache { .. } => "plugin_registry_offline_without_cache",
            Self::UnexpectedNotModified { .. } => "plugin_registry_unexpected_not_modified",
            Self::HttpStatus { .. } => "plugin_registry_http_status",
            Self::DocumentTooLarge { .. } => "plugin_registry_document_too_large",
            Self::Transport { .. } => "plugin_registry_transport_error",
            Self::LocalSourceNotFound { .. } => "plugin_registry_local_source_not_found",
            Self::Io { .. } => "io_error",
            Self::Serialization { .. } => "serialization_error",
            Self::ClientBuild { .. } => "plugin_registry_client_build_error",
            Self::ArtifactHashMissing => "plugin_artifact_hash_missing",
            Self::ArtifactHashInvalid { .. } => "plugin_artifact_hash_invalid",
            Self::ArtifactHashMismatch { .. } => "plugin_artifact_hash_mismatch",
            Self::ArtifactInsecureSource { .. } => "plugin_artifact_insecure_source",
            Self::ArtifactSourceNotFound { .. } => "plugin_artifact_source_not_found",
            Self::ArtifactTransport { .. } => "plugin_artifact_transport_error",
            Self::ArtifactHttpStatus { .. } => "plugin_artifact_http_status",
            Self::ArtifactDownloadTooLarge { .. } => "plugin_artifact_download_too_large",
            Self::ArtifactExtractedTooLarge { .. } => "plugin_artifact_extracted_too_large",
            Self::ArtifactTooManyEntries { .. } => "plugin_artifact_too_many_entries",
            Self::ArtifactUnsafeEntry { .. } => "plugin_artifact_unsafe_entry",
            Self::ArtifactPathCollision { .. } => "plugin_artifact_path_collision",
            Self::ArtifactCorrupt { .. } => "plugin_artifact_corrupt",
            Self::ArtifactVerificationFailed { .. } => "plugin_artifact_verification_failed",
            Self::ArtifactTargetUnsafe { .. } => "plugin_artifact_target_unsafe",
            Self::ManagedPathUnsafe { .. } => "plugin_managed_path_unsafe",
            Self::ArtifactSwapFailed { .. } => "plugin_artifact_swap_failed",
        }
    }

    /// Whether the registry could not be contacted at all.
    ///
    /// Note that a *successful* offline reuse is not an error: it surfaces as
    /// [`crate::RegistryDocumentOrigin::CachedAfterFailure`].
    pub fn is_offline(&self) -> bool {
        matches!(
            self,
            Self::OfflineWithoutCache { .. } | Self::Transport { .. }
        )
    }
}

/// Failures raised while preparing a managed package-runner environment.
///
/// These are *prerequisite* failures, not transport failures: the host tool is
/// either present and usable or the caller must install it. Nothing here ever
/// silently degrades to a globally installed command.
#[derive(Debug, Error)]
pub enum PackageRunnerError {
    /// The package reference is empty, path-like, option-like or shell-like.
    #[error("package `{package}` is not a safe {runner} package reference: {reason}")]
    InvalidPackageName {
        runner: PackageRunnerKind,
        package: String,
        reason: String,
    },

    /// A declared version is not strict SemVer.
    #[error("package `{package}` version `{version}` is not strict SemVer: {reason}")]
    InvalidPackageVersion {
        package: String,
        version: String,
        reason: String,
    },

    /// The managed root is relative or contains traversal segments.
    #[error("managed runner root {} is unsafe: {reason}", path.display())]
    UnsafeRoot { path: PathBuf, reason: String },

    /// A directory or config file inside the managed root could not be created.
    #[error("managed runner path {} could not be prepared: {source}", path.display())]
    Io {
        path: PathBuf,
        source: std::io::Error,
    },

    /// The host does not provide the required command on `PATH`.
    #[error("`{runner}` is not available on this host ({hint}); searched: {searched:?}")]
    HostCommandMissing {
        runner: PackageRunnerKind,
        searched: Vec<PathBuf>,
        hint: String,
    },

    /// The launch spec and the prepared environment disagree about the runner.
    #[error(
        "runner mismatch: the launch needs `{expected}` but the environment or executable is for `{actual}`"
    )]
    EnvironmentMismatch {
        expected: PackageRunnerKind,
        actual: PackageRunnerKind,
    },
}

impl PackageRunnerError {
    /// Stable machine-readable code for Tauri/CLI callers.
    pub fn code(&self) -> &'static str {
        match self {
            Self::InvalidPackageName { .. } => "plugin_runner_invalid_package_name",
            Self::InvalidPackageVersion { .. } => "plugin_runner_invalid_package_version",
            Self::UnsafeRoot { .. } => "plugin_runner_unsafe_root",
            Self::Io { .. } => "plugin_runner_io_failed",
            Self::HostCommandMissing { .. } => "plugin_runner_host_missing",
            Self::EnvironmentMismatch { .. } => "plugin_runner_environment_mismatch",
        }
    }

    /// Whether the failure is a missing host prerequisite the user must install.
    pub fn is_missing_prerequisite(&self) -> bool {
        matches!(self, Self::HostCommandMissing { .. })
    }
}

/// Stable category of a [`PluginError`].
///
/// Upper layers (`AppService`, Tauri commands, `aiwc`) branch on this instead of
/// matching individual variants, so a new variant can be added without touching
/// every `match`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PluginErrorKind {
    /// DNS, connect, TLS or timeout: nothing usable came back.
    NetworkUnreachable,
    /// The server answered, with a non-success status.
    HttpStatus,
    /// The response body exceeded the configured byte cap.
    ResponseTooLarge,
    /// The peer violated the protocol (e.g. `304` with nothing cached).
    Protocol,
    /// The downloaded artifact does not hash to the expected digest.
    ChecksumMismatch,
    /// An archive entry resolved outside the managed plugin root.
    PathTraversalDenied,
    /// The archive is not a readable/valid package.
    CorruptArchive,
    /// On-disk state (cache metadata, `plugins.json`) is unreadable or malformed.
    CorruptState,
    /// A local filesystem operation failed.
    DiskIo,
    /// A version string is not strict SemVer.
    InvalidVersion,
    /// A caller-supplied argument is malformed.
    InvalidInput,
    /// A state file declares a schema version this build does not understand.
    UnsupportedSchema,
}

impl PluginErrorKind {
    /// Stable machine-readable code, suitable as an i18n key.
    pub fn code(self) -> &'static str {
        match self {
            Self::NetworkUnreachable => "plugin_network_unreachable",
            Self::HttpStatus => "plugin_http_status",
            Self::ResponseTooLarge => "plugin_response_too_large",
            Self::Protocol => "plugin_protocol_violation",
            Self::ChecksumMismatch => "plugin_checksum_mismatch",
            Self::PathTraversalDenied => "plugin_path_traversal_denied",
            Self::CorruptArchive => "plugin_corrupt_archive",
            Self::CorruptState => "plugin_corrupt_state",
            Self::DiskIo => "plugin_disk_io",
            Self::InvalidVersion => "plugin_invalid_version",
            Self::InvalidInput => "plugin_invalid_input",
            Self::UnsupportedSchema => "plugin_unsupported_schema",
        }
    }
}

/// Structured failure surface of the plugin substrate.
///
/// Every human-readable detail is either a [`Redacted`] (cannot carry a token)
/// or a plain path/digest, so `Display` and `Debug` are safe to log, show in the
/// UI and attach to bug reports. Prefer the constructors over the variants:
/// they run the scrubber.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum PluginError {
    /// The remote endpoint could not be reached at all.
    #[error("plugin registry is unreachable: {detail}")]
    NetworkUnreachable { detail: Redacted },

    /// The endpoint answered with a non-success status.
    #[error("plugin request returned HTTP {status} for {url}")]
    HttpStatus { status: u16, url: Redacted },

    /// The response body exceeded the configured cap.
    #[error("plugin response exceeds the {limit} byte cap")]
    ResponseTooLarge { limit: usize },

    /// The peer broke the protocol contract.
    #[error("plugin protocol violation: {detail}")]
    Protocol { detail: Redacted },

    /// The artifact does not match its published digest.
    #[error("plugin checksum mismatch: expected {expected}, got {actual}")]
    ChecksumMismatch { expected: String, actual: String },

    /// An archive entry escaped the managed root.
    #[error("refused to touch {}: the path escapes the managed plugin root", path.display())]
    PathTraversalDenied { path: PathBuf },

    /// The archive could not be read as a package.
    #[error("plugin archive is corrupt: {reason}")]
    CorruptArchive { reason: Redacted },

    /// On-disk state is unreadable or malformed.
    #[error("plugin state at {} is corrupt: {reason}", path.display())]
    CorruptState { path: PathBuf, reason: Redacted },

    /// A local filesystem operation failed.
    #[error("plugin disk I/O failed for {}: {message}", path.display())]
    DiskIo { path: PathBuf, message: Redacted },

    /// A version string is not strict SemVer.
    #[error("invalid {field} version `{input}`: {reason}")]
    InvalidVersion {
        field: &'static str,
        input: String,
        reason: Redacted,
    },

    /// A caller-supplied argument is malformed.
    #[error("invalid plugin {field}: {reason}")]
    InvalidInput {
        field: &'static str,
        reason: Redacted,
    },

    /// A state file was written by a newer build.
    ///
    /// Never silently downgraded: rewriting would destroy fields this build does
    /// not know about.
    #[error(
        "plugin state schemaVersion {found} is newer than the supported {supported}; \
         upgrade AssetIWeave to read it"
    )]
    UnsupportedSchemaVersion { found: u32, supported: u32 },
}

impl PluginError {
    /// A network failure, with the raw detail scrubbed.
    pub fn network(detail: impl Into<String>) -> Self {
        Self::NetworkUnreachable {
            detail: Redacted::new(detail),
        }
    }

    /// A non-success HTTP status; the URL is scrubbed of credentials.
    pub fn http_status(status: u16, url: impl Into<String>) -> Self {
        Self::HttpStatus {
            status,
            url: Redacted::new(url),
        }
    }

    /// A body larger than `limit` bytes.
    pub fn response_too_large(limit: usize) -> Self {
        Self::ResponseTooLarge { limit }
    }

    /// A protocol contract violation.
    pub fn protocol(detail: impl Into<String>) -> Self {
        Self::Protocol {
            detail: Redacted::new(detail),
        }
    }

    /// A digest mismatch between the artifact and the published checksum.
    pub fn checksum_mismatch(expected: impl Into<String>, actual: impl Into<String>) -> Self {
        Self::ChecksumMismatch {
            expected: expected.into(),
            actual: actual.into(),
        }
    }

    /// A path that would escape the managed plugin root.
    pub fn path_traversal_denied(path: impl AsRef<Path>) -> Self {
        Self::PathTraversalDenied {
            path: path.as_ref().to_path_buf(),
        }
    }

    /// An unreadable or invalid archive.
    pub fn corrupt_archive(reason: impl Into<String>) -> Self {
        Self::CorruptArchive {
            reason: Redacted::new(reason),
        }
    }

    /// Unreadable or malformed on-disk state at `path`.
    pub fn corrupt_state(path: impl AsRef<Path>, reason: impl Into<String>) -> Self {
        Self::CorruptState {
            path: path.as_ref().to_path_buf(),
            reason: Redacted::new(reason),
        }
    }

    /// A failed filesystem operation.
    pub fn disk_io(path: impl AsRef<Path>, message: impl Into<String>) -> Self {
        Self::DiskIo {
            path: path.as_ref().to_path_buf(),
            message: Redacted::new(message),
        }
    }

    /// A non-SemVer version string for `field` (`local` / `remote` / ...).
    pub fn invalid_version(
        field: &'static str,
        input: impl Into<String>,
        reason: impl Into<String>,
    ) -> Self {
        Self::InvalidVersion {
            field,
            input: input.into(),
            reason: Redacted::new(reason),
        }
    }

    /// A malformed argument named `field`.
    pub fn invalid_input(field: &'static str, reason: impl Into<String>) -> Self {
        Self::InvalidInput {
            field,
            reason: Redacted::new(reason),
        }
    }

    /// A state file declaring a schema version this build cannot read.
    pub fn unsupported_schema(found: u32, supported: u32) -> Self {
        Self::UnsupportedSchemaVersion { found, supported }
    }

    /// The classification upper layers match on.
    pub fn kind(&self) -> PluginErrorKind {
        match self {
            Self::NetworkUnreachable { .. } => PluginErrorKind::NetworkUnreachable,
            Self::HttpStatus { .. } => PluginErrorKind::HttpStatus,
            Self::ResponseTooLarge { .. } => PluginErrorKind::ResponseTooLarge,
            Self::Protocol { .. } => PluginErrorKind::Protocol,
            Self::ChecksumMismatch { .. } => PluginErrorKind::ChecksumMismatch,
            Self::PathTraversalDenied { .. } => PluginErrorKind::PathTraversalDenied,
            Self::CorruptArchive { .. } => PluginErrorKind::CorruptArchive,
            Self::CorruptState { .. } => PluginErrorKind::CorruptState,
            Self::DiskIo { .. } => PluginErrorKind::DiskIo,
            Self::InvalidVersion { .. } => PluginErrorKind::InvalidVersion,
            Self::InvalidInput { .. } => PluginErrorKind::InvalidInput,
            Self::UnsupportedSchemaVersion { .. } => PluginErrorKind::UnsupportedSchema,
        }
    }

    /// Stable machine-readable code for Tauri/CLI callers.
    pub fn code(&self) -> &'static str {
        self.kind().code()
    }

    /// Whether retrying the same operation could plausibly succeed.
    ///
    /// Transport failures, throttling, server errors and disk hiccups are
    /// transient; a wrong checksum or a directory traversal is not.
    pub fn is_retryable(&self) -> bool {
        match self {
            Self::NetworkUnreachable { .. } | Self::DiskIo { .. } => true,
            Self::HttpStatus { status, .. } => *status == 429 || *status >= 500,
            _ => false,
        }
    }
}

impl From<RegistryError> for PluginError {
    fn from(error: RegistryError) -> Self {
        match error {
            RegistryError::InvalidNamespace { namespace, reason } => {
                Self::invalid_input("namespace", format!("`{namespace}`: {reason}"))
            }
            RegistryError::HomeNotResolved => {
                Self::invalid_input("ASSETIWEAVE_HOME", "cannot resolve a home directory")
            }
            RegistryError::OfflineWithoutCache { namespace, reason } => {
                Self::network(format!("{namespace}: {reason}"))
            }
            RegistryError::UnexpectedNotModified { namespace } => {
                Self::protocol(format!("{namespace} answered 304 without a cached copy"))
            }
            RegistryError::HttpStatus {
                namespace,
                status,
                url,
            } => Self::http_status(status, format!("{url} ({namespace})")),
            RegistryError::DocumentTooLarge { limit, .. } => Self::response_too_large(limit),
            RegistryError::Transport { namespace, message } => {
                Self::network(format!("{namespace}: {message}"))
            }
            RegistryError::LocalSourceNotFound { path } => {
                Self::disk_io(path, "local source does not exist")
            }
            RegistryError::Io { path, source } => Self::disk_io(path, source.to_string()),
            RegistryError::Serialization { path, message } => Self::corrupt_state(path, message),
            RegistryError::ClientBuild { message } => Self::invalid_input("http_client", message),
            RegistryError::ArtifactHashMissing => {
                Self::invalid_input("sha256", "artifact installation requires a sha256 digest")
            }
            RegistryError::ArtifactHashInvalid { value } => Self::invalid_input(
                "sha256",
                format!("`{value}` is not a 64 character hexadecimal digest"),
            ),
            RegistryError::ArtifactHashMismatch { expected, actual } => {
                Self::checksum_mismatch(expected, actual)
            }
            RegistryError::ArtifactInsecureSource { url } => Self::invalid_input(
                "artifact_url",
                format!("`{url}` must use HTTPS outside loopback"),
            ),
            RegistryError::ArtifactSourceNotFound { path } => {
                Self::disk_io(path, "artifact source does not exist")
            }
            RegistryError::ArtifactTransport { url, message } => {
                Self::network(format!("{url}: {message}"))
            }
            RegistryError::ArtifactHttpStatus { url, status } => Self::http_status(status, url),
            RegistryError::ArtifactDownloadTooLarge { limit, .. } => {
                Self::response_too_large(usize::try_from(limit).unwrap_or(usize::MAX))
            }
            RegistryError::ArtifactExtractedTooLarge { limit } => {
                Self::response_too_large(usize::try_from(limit).unwrap_or(usize::MAX))
            }
            RegistryError::ArtifactTooManyEntries { limit } => Self::response_too_large(limit),
            RegistryError::ArtifactUnsafeEntry { entry, reason } => {
                Self::path_traversal_denied(format!("{entry} ({reason})"))
            }
            RegistryError::ArtifactPathCollision { first, second } => {
                Self::corrupt_archive(format!("colliding paths `{first}` and `{second}`"))
            }
            RegistryError::ArtifactCorrupt { reason } => Self::corrupt_archive(reason),
            RegistryError::ArtifactVerificationFailed { reason } => Self::protocol(reason),
            RegistryError::ArtifactTargetUnsafe { path, reason } => {
                Self::path_traversal_denied(format!("{} ({reason})", path.display()))
            }
            RegistryError::ManagedPathUnsafe { path, reason } => {
                Self::path_traversal_denied(format!("{} ({reason})", path.display()))
            }
            RegistryError::ArtifactSwapFailed {
                path,
                reason,
                rolled_back,
            } => Self::disk_io(
                path,
                format!("{reason} (previous version restored: {rolled_back})"),
            ),
        }
    }
}

#[cfg(test)]
#[path = "error_tests.rs"]
mod tests;

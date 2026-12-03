//! Error surface of the plugin registry substrate.
//!
//! Every variant carries enough context for the caller (Tauri command or `aiwc`)
//! to render an actionable message without re-deriving paths or URLs. The
//! [`RegistryError::code`] mapping is stable and meant for i18n keys.

use std::path::PathBuf;

use thiserror::Error;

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

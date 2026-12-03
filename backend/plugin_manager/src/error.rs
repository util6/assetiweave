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

//! Async transport for the conversation adapter Catalog v2.
//!
//! Every catalog document — the index and each package history — is read
//! through [`plugin_manager::RegistryClient`]. That substrate owns HTTP,
//! timeouts, byte caps, ETag revalidation and the on-disk cache, so this module
//! only has to answer three questions:
//!
//! 1. **Which client?** One per `$ASSETIWEAVE_HOME`, cached under
//!    `<home>/cache/plugin-registry/`.
//! 2. **Which cache slot?** [`catalog_namespace`] derives a stable, path-safe
//!    namespace from the document URL, so two catalogs (or a catalog and one of
//!    its histories) can never revalidate each other's bytes.
//! 3. **How do failures read?** [`map_registry_error`] turns the substrate's
//!    error into an [`AppError::Domain`] with a stable machine code and a
//!    recovery hint. In particular an offline miss is *never* papered over with
//!    an embedded document.
//!
//! The whole chain is `async` and cache-backed: the substrate owns the only HTTP
//! client, and no blocking client is reachable from here.

use std::path::Path;

use chrono::{DateTime, Utc};
use plugin_manager::{RegistryCache, RegistryClient, RegistryDocumentOrigin, RegistryError};
use sha2::{Digest, Sha256};

use crate::backend::application::error::{AppError, AppResult};

/// Namespace prefix for a catalog index document.
pub(crate) const INDEX_NAMESPACE: &str = "conversation-adapters-index";
/// Namespace prefix for a catalog history document.
pub(crate) const HISTORY_NAMESPACE: &str = "conversation-adapters-history";

/// Hint attached to offline errors; `--source-dir` is the documented escape
/// hatch for first-run without a network.
const OFFLINE_RECOVERY_HINT: &str = "connect to the network and retry, or point the market at a \
     local plugin source directory: `aiwc conversation adapter upgrade --source-dir=<dir>` \
     (or set ASSETIWEAVE_PLUGIN_SOURCE_DIR)";

/// A fetched catalog document, decoded from its raw registry bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CatalogDocument {
    /// Document body as text.
    pub text: String,
    /// Validator supplied by the remote, when present.
    pub etag: Option<String>,
    /// When the remote last confirmed these bytes.
    pub fetched_at: DateTime<Utc>,
    /// Provenance of the bytes (remote, revalidated, cache fallback or local).
    pub origin: RegistryDocumentOrigin,
}

/// Cache slot for `source`, scoped to `prefix`.
///
/// The URL is hashed rather than embedded so the result is always a short,
/// path-safe segment inside `[a-z0-9-_.]` — the same whitelist plugin package
/// ids use.
pub(crate) fn catalog_namespace(prefix: &str, source: &str) -> String {
    let digest = Sha256::digest(source.as_bytes());
    let mut fingerprint = String::with_capacity(16);
    for byte in digest.iter().take(8) {
        fingerprint.push_str(&format!("{byte:02x}"));
    }
    format!("{prefix}-{fingerprint}")
}

/// Registry client whose cache lives under `home` (`<home>/cache/plugin-registry`).
pub(crate) fn registry_client(home: &Path) -> AppResult<RegistryClient> {
    RegistryClient::new(RegistryCache::at_home(home)).map_err(map_registry_error)
}

/// Reads `source` through the registry client, decoding it as UTF-8 text.
///
/// `source` is an `http(s)://` URL or a local file/directory path; the client
/// treats the latter as a developer source and performs no HTTP request.
pub(crate) async fn fetch_catalog_document(
    client: &RegistryClient,
    namespace: &str,
    source: &str,
) -> AppResult<CatalogDocument> {
    let document = client
        .fetch(namespace, source)
        .await
        .map_err(map_registry_error)?;
    let origin = document.origin();
    let etag = document.etag().map(str::to_owned);
    let fetched_at = document.fetched_at();
    let text = String::from_utf8(document.into_bytes()).map_err(|error| {
        AppError::Validation(format!(
            "conversation adapter catalog document is not valid UTF-8 ({source}): {error}"
        ))
    })?;
    Ok(CatalogDocument {
        text,
        etag,
        fetched_at,
        origin,
    })
}

/// Translates a registry substrate error into the application error surface.
///
/// The machine code comes from [`RegistryError::code`], so front-end i18n can
/// key off it directly; an offline miss additionally carries a recovery hint
/// describing local import, because that is the only way forward on a first run
/// without a network.
pub(crate) fn map_registry_error(error: RegistryError) -> AppError {
    let code = error.code().to_string();
    let offline = error.is_offline();
    let retryable = offline
        || matches!(
            error,
            RegistryError::HttpStatus { .. }
                | RegistryError::DocumentTooLarge { .. }
                | RegistryError::Io { .. }
                | RegistryError::Serialization { .. }
                | RegistryError::ClientBuild { .. }
        );
    let message = if offline {
        format!("conversation adapter catalog is unavailable: {error}")
    } else {
        format!("conversation adapter catalog request failed: {error}")
    };
    AppError::Domain {
        code,
        message,
        retryable,
        details: offline
            .then(|| Box::new(serde_json::json!({ "recovery_hint": OFFLINE_RECOVERY_HINT }))),
    }
}

#[cfg(test)]
#[path = "conversation_adapter_catalog_v2_mock.rs"]
pub(crate) mod mock;

#[cfg(test)]
#[path = "conversation_adapter_catalog_v2_registry_tests.rs"]
mod tests;

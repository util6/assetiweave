//! Database-free plugin substrate for AssetIWeave.
//!
//! `plugin_manager` is the lowest layer every plugin surface (conversation
//! adapter market today, ACP providers tomorrow) builds on. It owns four
//! concerns and nothing else:
//!
//! 1. **Fetching a registry document** — async HTTP only, with byte caps,
//!    timeouts and redirect handling folded into [`RegistryClient`].
//! 2. **Caching that document on disk** — raw bytes plus ETag and fetch
//!    timestamp under `$ASSETIWEAVE_HOME/cache/plugin-registry/<namespace>/`,
//!    with conditional revalidation and offline reuse.
//! 3. **Judging versions** — [`UpdateStatus`] is the single strict-SemVer
//!    authority, so no surface compares version strings by hand.
//! 4. **Declaring enablement** — [`EnabledPluginsStore`] owns
//!    `$ASSETIWEAVE_HOME/plugins.json`, and [`normalize_plugin_id`] is the one
//!    legacy-id rewrite shared by SQL, disk renames and that file.
//!
//! The crate is deliberately narrow: zero `sqlx`, zero knowledge of
//! conversations, agents or Tauri. It must not depend on any other backend
//! business crate (ADR-0024 keeps the dependency DAG acyclic and pushes shared
//! substrate *below* `asset_core` / `agent_providers`, never beside them).
//!
//! ```no_run
//! use plugin_manager::{RegistryCache, RegistryClient};
//!
//! # async fn run() -> Result<(), plugin_manager::RegistryError> {
//! let client = RegistryClient::new(RegistryCache::from_env()?)?;
//! let document = client
//!     .fetch("com.assetiweave.market", "https://example.test/index.json")
//!     .await?;
//! println!("{} bytes, cached_at={:?}", document.bytes().len(), document.cached_at());
//! # Ok(())
//! # }
//! ```
//!
//! ## Cache layout
//!
//! ```text
//! $ASSETIWEAVE_HOME/cache/plugin-registry/<namespace>/
//! ├── document.bin   # raw response body, never transcoded
//! └── meta.json      # { url, etag, fetched_at }
//! ```
//!
//! ## Local source convention
//!
//! A `source` that is not an `http(s)://` URL is read from disk. When it names a
//! directory, [`LOCAL_SOURCE_DOCUMENT_FILE`] (`index.json`) inside it is read;
//! when it names a file, that file is read. Local sources perform no HTTP
//! request and write no cache entry.

pub mod brand_id;
pub mod cache;
pub mod client;
pub mod document;
pub mod enabled_store;
pub mod error;
mod namespace;
mod redact;
pub mod update_status;

#[cfg(test)]
pub mod test_support;

pub use brand_id::{
    is_legacy_brand_id, normalize_plugin_id, BRAND_ID_PREFIX, BRAND_ID_ROOT, LEGACY_ID_PREFIX,
    LEGACY_ID_ROOT,
};
pub use cache::{RegistryCache, RegistryCacheEntry, RegistryCacheMeta};
pub use client::{
    is_remote_source, RegistryClient, RegistryClientConfig, LOCAL_SOURCE_DOCUMENT_FILE,
};
pub use document::{RegistryDocument, RegistryDocumentOrigin};
pub use enabled_store::{
    EnabledPlugins, EnabledPluginsStore, ENABLED_PLUGINS_SCHEMA_VERSION, PLUGINS_FILE_NAME,
};
pub use error::{PluginError, PluginErrorKind, RegistryError};
pub use redact::{redact, Redacted, REDACTED_PLACEHOLDER};
pub use semver::Version;
pub use update_status::UpdateStatus;

#[cfg(test)]
#[path = "lib_tests.rs"]
mod tests;

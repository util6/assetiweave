//! Database-free plugin substrate for AssetIWeave.
//!
//! `plugin_manager` is the lowest layer every plugin surface (conversation
//! adapter market today, ACP providers tomorrow) builds on. It owns exactly two
//! concerns:
//!
//! 1. **Fetching a registry document** — async HTTP only, with byte caps,
//!    timeouts and redirect handling folded into [`RegistryClient`].
//! 2. **Caching that document on disk** — raw bytes plus ETag and fetch
//!    timestamp under `$ASSETIWEAVE_HOME/cache/plugin-registry/<namespace>/`,
//!    with conditional revalidation and offline reuse.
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

pub mod cache;
pub mod client;
pub mod document;
pub mod error;
mod namespace;

#[cfg(test)]
pub mod test_support;

pub use cache::{RegistryCache, RegistryCacheEntry, RegistryCacheMeta};
pub use client::{
    is_remote_source, RegistryClient, RegistryClientConfig, LOCAL_SOURCE_DOCUMENT_FILE,
};
pub use document::{RegistryDocument, RegistryDocumentOrigin};
pub use error::RegistryError;

#[cfg(test)]
#[path = "lib_tests.rs"]
mod tests;

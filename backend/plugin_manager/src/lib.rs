//! Database-free plugin substrate for AssetIWeave.
//!
//! `plugin_manager` is the lowest layer every plugin surface (conversation
//! adapter market today, ACP providers tomorrow) builds on. It owns exactly two
//! concerns:
//!
//! 1. **Caching a registry document on disk** — raw bytes plus ETag and fetch
//!    timestamp under `$ASSETIWEAVE_HOME/cache/plugin-registry/<namespace>/`,
//!    with revalidation and offline reuse.
//! 2. **Fetching that document** — async HTTP only, with byte caps, timeouts and
//!    redirect handling folded into `RegistryClient`.
//!
//! The crate is deliberately narrow: zero `sqlx`, zero knowledge of
//! conversations, agents or Tauri. It must not depend on any other backend
//! business crate (ADR-0024 keeps the dependency DAG acyclic and pushes shared
//! substrate *below* `asset_core` / `agent_providers`, never beside them).
//!
//! ## Cache layout
//!
//! ```text
//! $ASSETIWEAVE_HOME/cache/plugin-registry/<namespace>/
//! ├── document.bin   # raw response body, never transcoded
//! └── meta.json      # { url, etag, fetched_at }
//! ```

pub mod cache;
pub mod document;
pub mod error;
mod namespace;

pub use cache::{RegistryCache, RegistryCacheEntry, RegistryCacheMeta};
pub use document::{RegistryDocument, RegistryDocumentOrigin};
pub use error::RegistryError;

//! Database-free plugin substrate for AssetIWeave.
//!
//! `plugin_manager` is the lowest layer every plugin surface (conversation
//! adapter market today, ACP providers tomorrow) builds on. It owns the
//! registry document pipeline: fetching it asynchronously and caching it on disk
//! with conditional revalidation.
//!
//! The crate is deliberately narrow: zero `sqlx`, zero knowledge of
//! conversations, agents or Tauri. It must not depend on any other backend
//! business crate (ADR-0024 keeps the dependency DAG acyclic and pushes shared
//! substrate *below* `asset_core` / `agent_providers`, never beside them).

pub mod error;
mod namespace;

pub use error::RegistryError;

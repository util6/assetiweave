#![allow(clippy::disallowed_methods)]
//! Aggregated `asset_core` pure-kernel integration test suite (ADR-0029 / T14).
//!
//! Hosts pure-kernel acceptance links (database reclaim & managed backup retention)
//! that depend only on `asset_core` without touching any vertical slice crate.

#[path = "integration_tests/storage_reclaim_acceptance.rs"]
mod storage_reclaim_acceptance;

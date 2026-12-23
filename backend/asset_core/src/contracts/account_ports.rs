//! Narrow cross-slice port keeping `accounts` free of any `conversations` dependency (ADR-0029 / #502).
//!
//! The `accounts` slice crate re-exports these types at its root; `ConversationsService`
//! implements [`AccountConversationBindingPort`] and the composition root wires it in.

use crate::contracts::AppResult;
use sqlx::SqliteConnection;
use std::collections::HashMap;

/// Neutral stream descriptor emitted by `AccountsService` when binding a new web account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountConversationStreamSpec {
    pub id: String,
    pub adapter_id: String,
    pub name: String,
    pub location: String,
    pub created_at: String,
    pub updated_at: String,
}

/// Read-only binding validation context resolved without exposing conversation domain types.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedWebBindingContext {
    pub adapter_exists: bool,
    pub existing_stream_adapter_id: Option<String>,
}

#[async_trait::async_trait]
pub trait AccountConversationBindingPort: Send + Sync {
    async fn count_web_sessions_by_source(&self) -> AppResult<HashMap<String, u64>>;

    async fn resolve_web_binding_context(
        &self,
        site_id: &str,
        existing_source_id: Option<&str>,
    ) -> AppResult<ResolvedWebBindingContext>;

    async fn upsert_stream_tx(
        &self,
        conn: &mut SqliteConnection,
        stream: &AccountConversationStreamSpec,
    ) -> AppResult<()>;

    /// Bare `*_tx` primitive: does **not** bump `state_revisions` itself.
    /// Callers must bump `StateDomain::Conversations` once before committing.
    async fn purge_stream_history_tx(
        &self,
        conn: &mut SqliteConnection,
        source_id: &str,
    ) -> AppResult<()>;
}

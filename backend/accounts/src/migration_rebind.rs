//! Cross-slice source-id rebind hook injected into the conversations migration
//! hook by the composition root (ADR-0029 / T10).
//!
//! The conversations convergence transaction normalizes polluted `chatgpt-web`
//! source ids; this hook mirrors that rebinding onto `web_sync_account_configs`
//! inside the same transaction and bumps `StateDomain::Accounts` exactly once
//! when rows were actually rebound.

use std::collections::HashSet;

use asset_core::contracts::StateDomain;
use asset_core::db::{bump_state_revision_sqlx, SourceIdRebindHook, StoreResult};
use sqlx::SqliteConnection;

pub struct WebSyncSourceRebindHook;

#[async_trait::async_trait]
impl SourceIdRebindHook for WebSyncSourceRebindHook {
    async fn on_chatgpt_sources_rebound(
        &self,
        conn: &mut SqliteConnection,
        old_source_ids: &HashSet<String>,
        canonical_source_id: &str,
    ) -> StoreResult<()> {
        let updated = crate::store::rebind_web_sync_source_ids_tx(
            conn,
            "chatgpt-web",
            old_source_ids,
            canonical_source_id,
        )
        .await?;
        if updated > 0 {
            bump_state_revision_sqlx(conn, StateDomain::Accounts).await?;
        }
        Ok(())
    }
}

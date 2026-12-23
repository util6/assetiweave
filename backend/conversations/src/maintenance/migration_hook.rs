//! Two-phase migration hook keeping conversation-specific repairs out of the
//! cross-cutting `store/database.rs` kernel.

use std::path::Path;
use std::sync::Arc;

use sqlx::SqlitePool;

use crate::maintenance::migration::SourceIdRebindHook;
use crate::maintenance::migration::{
    converge_legacy_conversation_tables, maybe_create_pre_492_backup,
};
use crate::storage::conversation_subagent_fold::fold_legacy_subagent_pseudo_turns;
use crate::storage::conversation_turn_identity::repair_positional_turn_identities;
use asset_core::db::database::{
    begin_immediate, column_exists, table_exists, MigrationHook, MigrationHookFuture,
};
use asset_core::db::{StoreError, StoreResult};

/// Conversations migration hook.
///
/// The hook owns conversation-table convergence only; other slices that need
/// to rebind their own rows when polluted ChatGPT source ids are normalized
/// inject a [`SourceIdRebindHook`] at the composition root (ADR-0029 / T10).
#[derive(Default)]
pub struct ConversationsMigrationHook {
    source_id_rebind: Option<Arc<dyn SourceIdRebindHook>>,
}

impl ConversationsMigrationHook {
    /// Hook with no cross-slice source-id rebinding (kernel defaults / tests).
    pub const fn new() -> Self {
        Self {
            source_id_rebind: None,
        }
    }

    /// Hook that also notifies the given cross-slice rebind hook inside the
    /// convergence transaction.
    pub fn with_source_id_rebind(source_id_rebind: Arc<dyn SourceIdRebindHook>) -> Self {
        Self {
            source_id_rebind: Some(source_id_rebind),
        }
    }
}

impl MigrationHook for ConversationsMigrationHook {
    fn template_cache_key(&self) -> Option<&'static str> {
        Some("conversations-v1")
    }

    fn before_migrate<'a>(
        &'a self,
        db_path: &'a Path,
        pool: &'a SqlitePool,
    ) -> MigrationHookFuture<'a> {
        Box::pin(async move {
            normalize_legacy_part_ids(pool).await?;
            let mut should_optimize = false;
            // #492: backup & finish legacy positional/subagent repairs BEFORE renaming legacy tables.
            if table_exists(pool, "conversation_turns").await?
                && column_exists(pool, "conversation_turns", "id").await?
            {
                maybe_create_pre_492_backup(db_path, pool).await?;
                let repaired_turns = repair_positional_turn_identities(pool).await?;
                if repaired_turns > 0 {
                    should_optimize = true;
                }
                let fold_report = fold_legacy_subagent_pseudo_turns(pool).await?;
                if !fold_report.skipped_already_done
                    && (fold_report.folded_session_count > 0
                        || fold_report.converged_subagent_session_count > 0)
                {
                    should_optimize = true;
                }
            }
            Ok(should_optimize)
        })
    }

    fn after_migrate<'a>(
        &'a self,
        db_path: &'a Path,
        pool: &'a SqlitePool,
    ) -> MigrationHookFuture<'a> {
        Box::pin(async move {
            let mut should_optimize = false;
            // #492: converge staged `_legacy_v1_*` tables into 3-tier `BLOB(16)` schema.
            if converge_legacy_conversation_tables(db_path, pool, self.source_id_rebind.as_deref())
                .await?
            {
                should_optimize = true;
            }
            // Fresh 3-tier DBs skip the pre-MIGRATOR legacy repair branch above; record
            // both one-time markers once here with zero table scans so subsequent opens
            // short-circuit purely on `app_settings` KV.
            repair_positional_turn_identities(pool).await?;
            fold_legacy_subagent_pseudo_turns(pool).await?;
            Ok(should_optimize)
        })
    }
}

async fn normalize_legacy_part_ids(pool: &SqlitePool) -> StoreResult<()> {
    if !table_exists(pool, "conversation_parts").await? {
        return Ok(());
    }
    if !column_exists(pool, "conversation_parts", "id").await? {
        return Ok(());
    }

    let legacy_parts: Vec<(String, String, i64)> = sqlx::query_as(
        "SELECT id, turn_id, part_index FROM conversation_parts WHERE id NOT LIKE 'conversation-part-%'",
    )
    .fetch_all(pool)
    .await
    .map_err(StoreError::external)?;

    if !legacy_parts.is_empty() {
        let mut tx = begin_immediate(pool).await?;
        for (old_id, turn_id, part_index) in legacy_parts {
            let new_id = crate::model::derive_part_id("conversation-part", &turn_id, part_index);
            sqlx::query("UPDATE conversation_parts SET id = ?1 WHERE id = ?2")
                .bind(&new_id)
                .bind(&old_id)
                .execute(&mut *tx)
                .await
                .map_err(StoreError::external)?;
        }
        tx.commit().await.map_err(StoreError::external)?;
    }

    if table_exists(pool, "web_record_parts").await?
        && column_exists(pool, "web_record_parts", "id").await?
    {
        let legacy_web_parts: Vec<(String, String, i64)> = sqlx::query_as(
            "SELECT id, turn_id, part_index FROM web_record_parts WHERE id NOT LIKE 'web-record-part-%'",
        )
        .fetch_all(pool)
        .await
        .map_err(StoreError::external)?;

        if !legacy_web_parts.is_empty() {
            let mut tx = begin_immediate(pool).await?;
            for (old_id, turn_id, part_index) in legacy_web_parts {
                let new_id = crate::model::derive_part_id("web-record-part", &turn_id, part_index);
                sqlx::query("UPDATE web_record_parts SET id = ?1 WHERE id = ?2")
                    .bind(&new_id)
                    .bind(&old_id)
                    .execute(&mut *tx)
                    .await
                    .map_err(StoreError::external)?;
            }
            tx.commit().await.map_err(StoreError::external)?;
        }
    }

    Ok(())
}

#[cfg(test)]
#[path = "migration_hook_tests.rs"]
mod tests;

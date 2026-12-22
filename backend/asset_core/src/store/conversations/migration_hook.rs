//! Two-phase migration hook keeping conversation-specific repairs out of the
//! cross-cutting `store/database.rs` kernel.

use std::path::Path;

use sqlx::SqlitePool;

use super::three_tier::migration::SourceIdRebindHook;
use super::three_tier::{converge_legacy_conversation_tables, maybe_create_pre_492_backup};
use crate::backend::store::conversation_subagent_fold::fold_legacy_subagent_pseudo_turns;
use crate::backend::store::conversation_turn_identity::repair_positional_turn_identities;
use crate::backend::store::database::{
    begin_immediate, column_exists, table_exists, MigrationHook, MigrationHookFuture,
};
use crate::backend::store::{StoreError, StoreResult};

pub struct ConversationsMigrationHook;

impl MigrationHook for ConversationsMigrationHook {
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
            if converge_legacy_conversation_tables(
                db_path,
                pool,
                Some(&AccountWebSyncSourceRebindHook),
            )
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
            let new_id =
                crate::backend::domain::derive_part_id("conversation-part", &turn_id, part_index);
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
                let new_id =
                    crate::backend::domain::derive_part_id("web-record-part", &turn_id, part_index);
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

struct AccountWebSyncSourceRebindHook;

#[async_trait::async_trait]
impl SourceIdRebindHook for AccountWebSyncSourceRebindHook {
    async fn on_chatgpt_sources_rebound(
        &self,
        conn: &mut sqlx::SqliteConnection,
        old_source_ids: &std::collections::HashSet<String>,
        canonical_source_id: &str,
    ) -> StoreResult<()> {
        crate::backend::store::accounts::account_repo::rebind_web_sync_source_ids_sqlx_tx(
            conn,
            "chatgpt-web",
            old_source_ids,
            canonical_source_id,
        )
        .await
        .map(|_| ())
    }
}

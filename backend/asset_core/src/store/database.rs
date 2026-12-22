pub(super) use super::database_pool::connect_pool;
use super::database_pool::run_optimizer_pragma;
pub use super::database_pool::{
    begin_immediate, begin_immediate_with_retry, begin_read_snapshot, open_migrated_database,
    open_readonly_database, Database, DatabasePoolProfile,
};
use crate::backend::store::{StoreError, StoreResult};
use sqlx::{migrate::Migrator, AssertSqlSafe, Row, SqlitePool};
use std::path::Path;

pub(super) static MIGRATOR: Migrator = sqlx::migrate!("./migrations");

pub async fn open_migrated_pool(db_path: &Path) -> StoreResult<SqlitePool> {
    #[cfg(any(test, feature = "test-support"))]
    if let Some(pool) = super::test_support::try_open_template_pool(db_path).await? {
        return Ok(pool);
    }
    open_migrated_pool_native(db_path).await
}

#[cfg(test)]
pub async fn migrate_database(db_path: &Path) -> StoreResult<()> {
    let pool = open_migrated_pool(db_path).await?;
    pool.close().await;
    Ok(())
}

pub(crate) async fn open_migrated_pool_native(db_path: &Path) -> StoreResult<SqlitePool> {
    let pool = connect_pool(db_path).await?;
    run_migrations_and_repairs(db_path, &pool).await?;
    Ok(pool)
}

pub(super) async fn run_migrations_and_repairs(
    db_path: &Path,
    pool: &SqlitePool,
) -> StoreResult<()> {
    let mut should_optimize = false;
    let was_untracked_legacy = is_untracked_legacy_database(pool).await?;
    if was_untracked_legacy {
        upgrade_legacy_schema(pool).await?;
        should_optimize = true;
    }
    let has_migration_ledger = table_exists(pool, "_sqlx_migrations").await?;
    if !has_migration_ledger && !was_untracked_legacy {
        // 新建空库且未建迁移账本时启用 INCREMENTAL：WAL 连接建连时可能已写首页，
        // 必须跟随一次空库 VACUUM 才能使 auto_vacuum=INCREMENTAL 真正生效；稳态与遗留库零 VACUUM。
        let mut conn = pool.acquire().await.map_err(StoreError::external)?;
        let current_auto_vacuum: i64 = sqlx::query_scalar("PRAGMA auto_vacuum")
            .fetch_one(&mut *conn)
            .await
            .map_err(StoreError::external)?;
        if current_auto_vacuum != 2 {
            sqlx::query("PRAGMA auto_vacuum = INCREMENTAL")
                .execute(&mut *conn)
                .await
                .map_err(StoreError::external)?;
            sqlx::query("VACUUM")
                .execute(&mut *conn)
                .await
                .map_err(StoreError::external)?;
            should_optimize = true;
        }
    }
    let migrations_before = if has_migration_ledger {
        sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM _sqlx_migrations")
            .fetch_one(pool)
            .await
            .map_err(StoreError::external)?
    } else {
        0
    };
    repair_legacy_migration_ledger_versions(pool).await?;
    repair_known_modified_conversation_question_contract_migration(pool).await?;
    repair_known_modified_cleanup_util6_orphans_migration(pool).await?;
    repair_superseded_session_snapshot_migration(pool).await?;
    repair_superseded_skill_domain_convergence_migration(pool).await?;
    normalize_legacy_part_ids(pool).await?;
    // #492: backup & finish legacy positional/subagent repairs BEFORE renaming legacy tables.
    if table_exists(pool, "conversation_turns").await?
        && column_exists(pool, "conversation_turns", "id").await?
    {
        crate::backend::store::conversations::three_tier::maybe_create_pre_492_backup(
            db_path, pool,
        )
        .await?;
        let repaired_turns =
            crate::backend::store::conversation_turn_identity::repair_positional_turn_identities(
                pool,
            )
            .await?;
        if repaired_turns > 0 {
            should_optimize = true;
        }
        let fold_report =
            crate::backend::store::conversation_subagent_fold::fold_legacy_subagent_pseudo_turns(
                pool,
            )
            .await?;
        if !fold_report.skipped_already_done
            && (fold_report.folded_session_count > 0
                || fold_report.converged_subagent_session_count > 0)
        {
            should_optimize = true;
        }
    }
    MIGRATOR.run(pool).await.map_err(StoreError::external)?;
    let migrations_after = sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM _sqlx_migrations")
        .fetch_one(pool)
        .await
        .map_err(StoreError::external)?;
    if migrations_after > migrations_before {
        should_optimize = true;
    }
    // #492: converge staged `_legacy_v1_*` tables into 3-tier `BLOB(16)` schema.
    if crate::backend::store::conversations::three_tier::converge_legacy_conversation_tables(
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
    crate::backend::store::conversation_turn_identity::repair_positional_turn_identities(pool)
        .await?;
    crate::backend::store::conversation_subagent_fold::fold_legacy_subagent_pseudo_turns(pool)
        .await?;
    super::path_convergence::converge_portable_paths(pool).await?;
    if should_optimize {
        run_optimizer_pragma(pool).await?;
    }
    Ok(())
}


struct AccountWebSyncSourceRebindHook;

#[async_trait::async_trait]
impl crate::backend::store::conversations::three_tier::migration::SourceIdRebindHook
    for AccountWebSyncSourceRebindHook
{
    async fn on_chatgpt_sources_rebound(
        &self,
        conn: &mut sqlx::SqliteConnection,
        old_source_ids: &std::collections::HashSet<String>,
        canonical_source_id: &str,
    ) -> crate::backend::store::StoreResult<()> {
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

async fn is_untracked_legacy_database(pool: &SqlitePool) -> StoreResult<bool> {
    Ok(table_exists(pool, "sources").await? && !table_exists(pool, "_sqlx_migrations").await?)
}

pub(crate) async fn table_exists(pool: &SqlitePool, table: &str) -> StoreResult<bool> {
    let count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = ?")
            .bind(table)
            .fetch_one(pool)
            .await
            .map_err(StoreError::external)?;
    Ok(count == 1)
}

async fn upgrade_legacy_schema(pool: &SqlitePool) -> StoreResult<()> {
    for (table, column, statement) in LEGACY_COLUMN_MIGRATIONS {
        if table_exists(pool, table).await? && !column_exists(pool, table, column).await? {
            sqlx::query(*statement)
                .execute(pool)
                .await
                .map_err(StoreError::external)?;
        }
    }
    Ok(())
}

async fn repair_legacy_migration_ledger_versions(pool: &SqlitePool) -> StoreResult<()> {
    if !table_exists(pool, "_sqlx_migrations").await? {
        return Ok(());
    }
    let needs_repair: Option<i64> =
        sqlx::query_scalar("SELECT 1 FROM _sqlx_migrations WHERE version < 10000000000000 LIMIT 1")
            .fetch_optional(pool)
            .await
            .map_err(StoreError::external)?;
    if needs_repair.is_none() {
        return Ok(());
    }
    sqlx::query(
        "UPDATE _sqlx_migrations \
         SET version = (version / 10000) * 1000000 + (version % 10000) \
         WHERE version < 10000000000000",
    )
    .execute(pool)
    .await
    .map_err(StoreError::external)?;
    Ok(())
}

async fn repair_known_modified_conversation_question_contract_migration(
    pool: &SqlitePool,
) -> StoreResult<()> {
    if !table_exists(pool, "_sqlx_migrations").await? {
        return Ok(());
    }
    let checksum: Option<String> = sqlx::query_scalar(
        "SELECT upper(hex(checksum)) FROM _sqlx_migrations WHERE version = 20260825000005",
    )
    .fetch_optional(pool)
    .await
    .map_err(StoreError::external)?;
    if checksum.as_deref() != Some(KNOWN_MODIFIED_QUESTION_CONTRACT_CHECKSUM) {
        return Ok(());
    }

    for table in ["conversation_questions", "web_record_questions"] {
        if table_exists(pool, table).await? {
            for removed_column in [
                "question_index",
                "question_text",
                "answer_text",
                "code_text",
                "command_text",
                "grouping_origin",
            ] {
                if column_exists(pool, table, removed_column).await? {
                    return Err(StoreError::Validation(format!(
                        "cannot repair migration 20260825000005 checksum: {table}.{removed_column} still exists"
                    )));
                }
            }
        }
    }

    sqlx::query(
        "UPDATE _sqlx_migrations SET checksum = X'85BFCAA1EDBB892E90FB943086A77885E6A6C7D349106049CA71A43F9655A60682B18A9D69CCE576EEA3CCDCEE1E0CF2' WHERE version = 20260825000005",
    )
    .execute(pool)
    .await
    .map_err(StoreError::external)?;
    Ok(())
}

const KNOWN_MODIFIED_QUESTION_CONTRACT_CHECKSUM: &str = "E9A07424F1C86E99CED78966A8CB750B73D6C00E089576DD5C077B357B259BE2C34C14F0BEC320A2FB991B98B6BB9D38";

const KNOWN_MODIFIED_CLEANUP_UTIL6_ORPHANS_CHECKSUM: &str = "B45D2395822AF941B7760B9F39EC3E2ED35B8101540955EE01D219895637506A553E8620D57E48BD30BB66B5943FD928";

/// `20261106000001` 首版把「轮次位置映射」写成了内连接，会话行缺失的孤儿轮次会在
/// 重建时被静默丢弃；修正版改成左连接。已经应用过首版的库表结构完全正确、无需重跑，
/// 只是账本里的校验和还是旧文件的，需要在 `MIGRATOR.run` 之前先对齐，否则启动直接 panic。
const SUPERSEDED_SESSION_SNAPSHOT_CHECKSUM: &str = "0873471DAC6AB5BF57D94A48B78688DF7F91D6CF14A615E63664D3A79476319D7FC7C5B0F9AF64C3F68F0738BE572177";

const SESSION_SNAPSHOT_MIGRATION_VERSION: i64 = 20261106000001;

/// 把被修正过的 `20261106000001` 账本校验和对齐到当前文件。
///
/// 只认那一份确切的旧校验和，并且先确认库确实已经是 11 列位置身份结构：
/// 结构对不上就报错退出，绝不用校验和改写去掩盖一个真正不同的迁移文件。
async fn repair_superseded_session_snapshot_migration(pool: &SqlitePool) -> StoreResult<()> {
    if !table_exists(pool, "_sqlx_migrations").await? {
        return Ok(());
    }
    let checksum: Option<String> =
        sqlx::query_scalar("SELECT upper(hex(checksum)) FROM _sqlx_migrations WHERE version = ?1")
            .bind(SESSION_SNAPSHOT_MIGRATION_VERSION)
            .fetch_optional(pool)
            .await
            .map_err(StoreError::external)?;
    if checksum.as_deref() != Some(SUPERSEDED_SESSION_SNAPSHOT_CHECKSUM) {
        return Ok(());
    }

    for table in ["conversation_turns", "web_record_turns"] {
        if column_exists(pool, table, "external_id").await?
            || !column_exists(pool, table, "turn_index").await?
        {
            return Err(StoreError::Validation(format!(
                "cannot repair migration {SESSION_SNAPSHOT_MIGRATION_VERSION} checksum: {table} is not in the 11-column positional shape"
            )));
        }
    }
    // The pre-#238 `conversation_usage_events` table is intentionally not checked:
    // #238 drops it on the terminal schema, and the checksum match above already
    // guarantees the database is the pre-#238 shape where the repair applies.

    let Some(current) = MIGRATOR
        .iter()
        .find(|migration| migration.version == SESSION_SNAPSHOT_MIGRATION_VERSION)
    else {
        return Ok(());
    };
    sqlx::query("UPDATE _sqlx_migrations SET checksum = ?1 WHERE version = ?2")
        .bind(current.checksum.to_vec())
        .bind(SESSION_SNAPSHOT_MIGRATION_VERSION)
        .execute(pool)
        .await
        .map_err(StoreError::external)?;
    Ok(())
}

/// `20261218000001` 开发期草稿曾在本地库先应用并写入旧 SHA-384，随后终稿微调。
/// 仅识别该精确草稿校验和，且严格核验 7 张新 `skill_*` 表全部存在、8 张旧表已清空后才对齐校验和。
const SUPERSEDED_SKILL_DOMAIN_CONVERGENCE_CHECKSUM: &str = "5DF930052D02DE84429D9E30FE9FA441F688F03A02C3CB1CF5772172889762382557728329514AABF12EA185F72EF1AC";

const SKILL_DOMAIN_CONVERGENCE_MIGRATION_VERSION: i64 = 20261218000001;

async fn repair_superseded_skill_domain_convergence_migration(
    pool: &SqlitePool,
) -> StoreResult<()> {
    if !table_exists(pool, "_sqlx_migrations").await? {
        return Ok(());
    }
    let checksum: Option<String> =
        sqlx::query_scalar("SELECT upper(hex(checksum)) FROM _sqlx_migrations WHERE version = ?1")
            .bind(SKILL_DOMAIN_CONVERGENCE_MIGRATION_VERSION)
            .fetch_optional(pool)
            .await
            .map_err(StoreError::external)?;
    if checksum.as_deref() != Some(SUPERSEDED_SKILL_DOMAIN_CONVERGENCE_CHECKSUM) {
        return Ok(());
    }

    for table in [
        "skill_sources",
        "skills",
        "skill_upstreams",
        "skill_mount_targets",
        "skill_mounts",
        "skill_groups",
        "skill_group_members",
    ] {
        if !table_exists(pool, table).await? {
            return Err(StoreError::Validation(format!(
                "cannot repair migration {SKILL_DOMAIN_CONVERGENCE_MIGRATION_VERSION} checksum: converged table `{table}` is missing"
            )));
        }
    }
    for legacy_table in [
        "sources",
        "assets",
        "profiles",
        "asset_mounts",
        "asset_groups",
        "asset_group_members",
        "app_shortcut_items",
        "skill_remote_sources",
    ] {
        if table_exists(pool, legacy_table).await? {
            return Err(StoreError::Validation(format!(
                "cannot repair migration {SKILL_DOMAIN_CONVERGENCE_MIGRATION_VERSION} checksum: legacy table `{legacy_table}` still exists"
            )));
        }
    }

    let Some(current) = MIGRATOR
        .iter()
        .find(|migration| migration.version == SKILL_DOMAIN_CONVERGENCE_MIGRATION_VERSION)
    else {
        return Ok(());
    };
    sqlx::query("UPDATE _sqlx_migrations SET checksum = ?1 WHERE version = ?2")
        .bind(current.checksum.to_vec())
        .bind(SKILL_DOMAIN_CONVERGENCE_MIGRATION_VERSION)
        .execute(pool)
        .await
        .map_err(StoreError::external)?;
    Ok(())
}

async fn repair_known_modified_cleanup_util6_orphans_migration(
    pool: &SqlitePool,
) -> StoreResult<()> {
    if !table_exists(pool, "_sqlx_migrations").await? {
        return Ok(());
    }
    let checksum: Option<String> = sqlx::query_scalar(
        "SELECT upper(hex(checksum)) FROM _sqlx_migrations WHERE version = 20261024000005",
    )
    .fetch_optional(pool)
    .await
    .map_err(StoreError::external)?;

    if checksum.as_deref() != Some(KNOWN_MODIFIED_CLEANUP_UTIL6_ORPHANS_CHECKSUM) {
        return Ok(());
    }
    if !table_exists(pool, "conversation_parts").await? {
        return Ok(());
    }

    let mut transaction = begin_immediate(pool).await?;

    // 自愈被旧版 0005 误伤的正常命令零件
    sqlx::query(
        "UPDATE conversation_parts \
         SET attrs_json = json_remove(attrs_json, '$.has_command') \
         WHERE kind = 'command' \
            AND json_extract(attrs_json, '$.has_command') = 0 \
            AND content IS NOT NULL",
    )
    .execute(&mut *transaction)
    .await
    .map_err(StoreError::external)?;

    // 更新 checksum 为修正后的 0005 迁移 SHA384
    sqlx::query(
        "UPDATE _sqlx_migrations \
         SET checksum = X'9C3FE1960034A1516BDDAEC65B2C5C0E25D78B56193B4631E1AA07BA19600CE8B5E845FAF77BC7C4C5117EB1C861B2D7' \
         WHERE version = 20261024000005",
    )
    .execute(&mut *transaction)
    .await
    .map_err(StoreError::external)?;

    transaction.commit().await.map_err(StoreError::external)?;
    Ok(())
}

pub(crate) async fn column_exists(
    pool: &SqlitePool,
    table: &str,
    column: &str,
) -> StoreResult<bool> {
    let statement = format!("PRAGMA table_info({table})");
    let rows = sqlx::query(AssertSqlSafe(statement))
        .fetch_all(pool)
        .await
        .map_err(StoreError::external)?;
    rows.iter()
        .map(|row| row.try_get::<String, _>("name"))
        .collect::<Result<Vec<_>, _>>()
        .map(|columns| columns.iter().any(|candidate| candidate == column))
        .map_err(StoreError::external)
}

const LEGACY_COLUMN_MIGRATIONS: &[(&str, &str, &str)] = &[
    (
        "sources",
        "scanner_kind",
        "ALTER TABLE sources ADD COLUMN scanner_kind TEXT NOT NULL DEFAULT 'mixed'",
    ),
    (
        "sources",
        "source_origin",
        "ALTER TABLE sources ADD COLUMN source_origin TEXT NOT NULL DEFAULT 'local_folder'",
    ),
    (
        "sources",
        "repo_root",
        "ALTER TABLE sources ADD COLUMN repo_root TEXT",
    ),
    (
        "sources",
        "scan_root",
        "ALTER TABLE sources ADD COLUMN scan_root TEXT NOT NULL DEFAULT ''",
    ),
    (
        "sources",
        "origin_app_kind",
        "ALTER TABLE sources ADD COLUMN origin_app_kind TEXT",
    ),
    (
        "rail_menu_items",
        "label_zh",
        "ALTER TABLE rail_menu_items ADD COLUMN label_zh TEXT",
    ),
    (
        "rail_menu_items",
        "label_en",
        "ALTER TABLE rail_menu_items ADD COLUMN label_en TEXT",
    ),
    (
        "header_tab_items",
        "label_zh",
        "ALTER TABLE header_tab_items ADD COLUMN label_zh TEXT",
    ),
    (
        "header_tab_items",
        "label_en",
        "ALTER TABLE header_tab_items ADD COLUMN label_en TEXT",
    ),
    (
        "sub_nav_items",
        "label_zh",
        "ALTER TABLE sub_nav_items ADD COLUMN label_zh TEXT",
    ),
    (
        "sub_nav_items",
        "label_en",
        "ALTER TABLE sub_nav_items ADD COLUMN label_en TEXT",
    ),
    (
        "app_shortcut_items",
        "icon_svg",
        "ALTER TABLE app_shortcut_items ADD COLUMN icon_svg TEXT",
    ),
    (
        "asset_groups",
        "display_icon",
        "ALTER TABLE asset_groups ADD COLUMN display_icon TEXT",
    ),
    (
        "asset_groups",
        "icon_svg",
        "ALTER TABLE asset_groups ADD COLUMN icon_svg TEXT",
    ),
];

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

#[cfg(test)]
#[path = "database_tests.rs"]
pub(crate) mod tests;

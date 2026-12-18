//! 只读的计数与状态查询辅助。
//!
//! 从 `database` 模块抽出：那里负责连接、迁移与历史修复，纯查询逻辑混在一起会让
//! 单个文件持续膨胀。两个函数都不写库，也不参与迁移。

use sqlx::SqlitePool;

use crate::backend::store::{StoreError, StoreResult};

pub async fn latest_scan_status(pool: &SqlitePool) -> StoreResult<String> {
    let status: Option<String> = sqlx::query_scalar(
        "SELECT last_scan_status FROM skill_sources ORDER BY last_scanned_at DESC NULLS LAST LIMIT 1",
    )
    .fetch_optional(pool)
    .await
    .map_err(StoreError::external)?
    .flatten();
    Ok(status.unwrap_or_else(|| "等待首次扫描".to_string()))
}

pub async fn count_rows(pool: &SqlitePool, table: &str) -> StoreResult<usize> {
    let count: i64 = match table {
        "skill_sources" => sqlx::query_scalar("SELECT COUNT(*) FROM skill_sources")
            .fetch_one(pool)
            .await
            .map_err(StoreError::external)?,
        "skills" => sqlx::query_scalar("SELECT COUNT(*) FROM skills")
            .fetch_one(pool)
            .await
            .map_err(StoreError::external)?,
        "skill_mount_targets" => sqlx::query_scalar("SELECT COUNT(*) FROM skill_mount_targets")
            .fetch_one(pool)
            .await
            .map_err(StoreError::external)?,
        "navigation_state" => sqlx::query_scalar("SELECT COUNT(*) FROM navigation_state")
            .fetch_one(pool)
            .await
            .map_err(StoreError::external)?,
        other => {
            return Err(StoreError::Validation(format!(
                "unsupported count table: {other}"
            )));
        }
    };
    Ok(count as usize)
}

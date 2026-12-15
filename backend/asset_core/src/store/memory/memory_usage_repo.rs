use crate::backend::store::StoreResult;
use sqlx::SqlitePool;

pub async fn record_memory_usage_event_sqlx(
    pool: &SqlitePool,
    memory_kind: &str,
    memory_id: &str,
    use_kind: &str,
    use_id: &str,
    used_at: &str,
) -> StoreResult<bool> {
    let result = sqlx::query(
        "INSERT OR IGNORE INTO memory_usage_events (memory_kind, memory_id, use_kind, use_id, used_at) VALUES (?1, ?2, ?3, ?4, ?5)",
    )
    .bind(memory_kind)
    .bind(memory_id)
    .bind(use_kind)
    .bind(use_id)
    .bind(used_at)
    .execute(pool)
    .await?;
    Ok(result.rows_affected() == 1)
}

#[cfg(test)]
#[cfg(test)]
#[path = "memory_usage_repo_tests.rs"]
mod tests;

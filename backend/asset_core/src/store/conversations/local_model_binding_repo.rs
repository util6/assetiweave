use crate::backend::store::{StoreError, StoreResult};
use chrono::Utc;
use sqlx::{Row as _, SqlitePool};

/// Manual binding action stored in `local_model_bindings.action`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LocalBindingAction {
    Rebind,
    Ignore,
}

impl LocalBindingAction {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Rebind => "rebind",
            Self::Ignore => "ignore",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "rebind" => Some(Self::Rebind),
            "ignore" => Some(Self::Ignore),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct LocalModelBinding {
    pub tenant_id: String,
    pub raw_model_norm: String,
    pub raw_model: String,
    pub provider: String,
    pub action: LocalBindingAction,
    pub target_base_model_id: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

/// Canonical binding key: `LOWER(TRIM(raw_model))`. Kept in ASCII lowercase to match
/// SQLite's built-in `LOWER()` semantics used by the migration.
pub fn normalize_raw_model_norm(raw_model: &str) -> String {
    raw_model.trim().to_ascii_lowercase()
}

fn row_to_binding(row: &sqlx::sqlite::SqliteRow) -> LocalModelBinding {
    let action_raw: String = row.get("action");
    LocalModelBinding {
        tenant_id: row.get("tenant_id"),
        raw_model_norm: row.get("raw_model_norm"),
        raw_model: row.get("raw_model"),
        provider: row.get("provider"),
        action: LocalBindingAction::parse(&action_raw).unwrap_or(LocalBindingAction::Ignore),
        target_base_model_id: row.get("target_base_model_id"),
        created_at: row.get("created_at"),
        updated_at: row.get("updated_at"),
    }
}

/// Upserts one rebind or ignore rule keyed by the normalized raw model name.
/// `ignore` forces `target_base_model_id` to NULL, `rebind` requires a non-empty target.
pub async fn upsert_local_model_binding_sqlx(
    pool: &SqlitePool,
    tenant_id: &str,
    raw_model: &str,
    provider: &str,
    action: LocalBindingAction,
    target_base_model_id: Option<&str>,
) -> StoreResult<()> {
    let trimmed_raw = raw_model.trim();
    if trimmed_raw.is_empty() {
        return Err(StoreError::Validation(
            "raw_model cannot be empty".to_string(),
        ));
    }
    let raw_model_norm = normalize_raw_model_norm(trimmed_raw);
    let target = match action {
        LocalBindingAction::Rebind => {
            let target = target_base_model_id.map(str::trim).unwrap_or_default();
            if target.is_empty() {
                return Err(StoreError::Validation(
                    "target_base_model_id cannot be empty for a rebind".to_string(),
                ));
            }
            Some(target.to_string())
        }
        LocalBindingAction::Ignore => None,
    };

    let now = Utc::now().to_rfc3339();
    sqlx::query(
        r#"
        INSERT INTO local_model_bindings (
            tenant_id, raw_model_norm, raw_model, provider, action,
            target_base_model_id, created_at, updated_at
        ) VALUES (?, ?, ?, ?, ?, ?, ?, ?)
        ON CONFLICT(tenant_id, raw_model_norm) DO UPDATE SET
            raw_model = excluded.raw_model,
            provider = CASE WHEN excluded.provider <> '' THEN excluded.provider
                            ELSE local_model_bindings.provider END,
            action = excluded.action,
            target_base_model_id = excluded.target_base_model_id,
            updated_at = excluded.updated_at
        "#,
    )
    .bind(tenant_id)
    .bind(&raw_model_norm)
    .bind(trimmed_raw)
    .bind(provider.trim())
    .bind(action.as_str())
    .bind(target.as_deref())
    .bind(&now)
    .bind(&now)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn delete_local_model_binding_sqlx(
    pool: &SqlitePool,
    tenant_id: &str,
    raw_model: &str,
) -> StoreResult<bool> {
    let raw_model_norm = normalize_raw_model_norm(raw_model);
    if raw_model_norm.is_empty() {
        return Ok(false);
    }
    let result =
        sqlx::query("DELETE FROM local_model_bindings WHERE tenant_id = ? AND raw_model_norm = ?")
            .bind(tenant_id)
            .bind(&raw_model_norm)
            .execute(pool)
            .await?;
    Ok(result.rows_affected() > 0)
}

pub async fn load_local_model_bindings_sqlx(
    pool: &SqlitePool,
    tenant_id: &str,
) -> StoreResult<Vec<LocalModelBinding>> {
    let rows = sqlx::query(
        r#"
        SELECT tenant_id, raw_model_norm, raw_model, provider, action,
               target_base_model_id, created_at, updated_at
        FROM local_model_bindings
        WHERE tenant_id = ?
        ORDER BY raw_model_norm
        "#,
    )
    .bind(tenant_id)
    .fetch_all(pool)
    .await?;
    Ok(rows.iter().map(row_to_binding).collect())
}

#[cfg(test)]
#[path = "local_model_binding_repo_tests.rs"]
mod tests;

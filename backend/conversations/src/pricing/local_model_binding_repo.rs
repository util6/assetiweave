use asset_core::db::{StoreError, StoreResult};
use chrono::Utc;
use sqlx::{Row as _, SqlitePool};

/// Binding action stored in `local_model_bindings.action`.
///
/// `Auto` is the ledger's default state for every observed raw model: the target is
/// the derived canonical base, or `NULL` when the raw name is not mergeable. `Rebind`
/// and `Ignore` are explicit user decisions and must never be overwritten by an
/// automatic recompute.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LocalBindingAction {
    Auto,
    Rebind,
    Ignore,
}

impl LocalBindingAction {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Rebind => "rebind",
            Self::Ignore => "ignore",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "auto" => Some(Self::Auto),
            "rebind" => Some(Self::Rebind),
            "ignore" => Some(Self::Ignore),
            _ => None,
        }
    }
}

/// Which rows an [`upsert_auto_bindings_sqlx`] batch is allowed to touch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AutoBindingWriteMode {
    /// Insert only raw models the ledger has never seen; existing rows — including
    /// `auto` rows — are left byte-for-byte untouched.
    InsertMissingOnly,
    /// Refresh derived targets for existing `auto` rows and insert missing ones.
    /// The SQL guard `WHERE action = 'auto'` makes `rebind` / `ignore` untouchable.
    RecomputeAutoOnly,
}

/// One derived `auto` binding candidate. `raw_model` is trimmed before use; blank
/// names are skipped by the batch writer. An empty `target_base_model_id` is stored
/// as `NULL` ("not mergeable").
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AutoBindingInput {
    pub raw_model: String,
    pub provider: String,
    pub target_base_model_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LocalModelBinding {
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
        raw_model_norm: row.get("raw_model_norm"),
        raw_model: row.get("raw_model"),
        provider: row.get("provider"),
        action: LocalBindingAction::parse(&action_raw).unwrap_or(LocalBindingAction::Ignore),
        target_base_model_id: row.get("target_base_model_id"),
        created_at: row.get("created_at"),
        updated_at: row.get("updated_at"),
    }
}

/// Upserts one binding keyed by the normalized raw model name and bumps `StateDomain::Conversations`.
///
/// - `auto` stores the derived target, or `NULL` when the target is empty/blank.
/// - `ignore` always forces `target_base_model_id` to `NULL`.
/// - `rebind` requires a non-empty target.
pub async fn upsert_local_model_binding_sqlx(
    pool: &SqlitePool,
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
        LocalBindingAction::Auto => target_base_model_id
            .map(str::trim)
            .filter(|target| !target.is_empty())
            .map(str::to_string),
        LocalBindingAction::Ignore => None,
    };

    let now = Utc::now().to_rfc3339();
    let mut tx = asset_core::db::begin_immediate(pool).await?;
    sqlx::query(
        r#"
        INSERT INTO local_model_bindings (
            raw_model_norm, raw_model, provider, action,
            target_base_model_id, created_at, updated_at
        ) VALUES (?, ?, ?, ?, ?, ?, ?)
        ON CONFLICT(raw_model_norm) DO UPDATE SET
            raw_model = excluded.raw_model,
            provider = CASE WHEN excluded.provider <> '' THEN excluded.provider
                            ELSE local_model_bindings.provider END,
            action = excluded.action,
            target_base_model_id = excluded.target_base_model_id,
            updated_at = excluded.updated_at
        "#,
    )
    .bind(&raw_model_norm)
    .bind(trimmed_raw)
    .bind(provider.trim())
    .bind(action.as_str())
    .bind(target.as_deref())
    .bind(&now)
    .bind(&now)
    .execute(&mut *tx)
    .await?;
    asset_core::db::bump_state_revision_sqlx(
        &mut tx,
        asset_core::contracts::StateDomain::Conversations,
    )
    .await
    .map_err(StoreError::external)?;
    tx.commit().await?;
    Ok(())
}

/// Number of derived bindings written per statement batch. Bounded so one large
/// sync cannot build an unbounded statement.
const AUTO_BINDING_BATCH_SIZE: usize = 200;

/// Derives and persists `auto` bindings in one transaction.
///
/// Blank `raw_model` names are skipped and never counted. `provider` is only
/// refreshed when the incoming value is non-empty. The two modes differ only in the
/// conflict clause, which is what keeps user decisions safe:
///
/// - [`AutoBindingWriteMode::InsertMissingOnly`] never touches an existing row.
/// - [`AutoBindingWriteMode::RecomputeAutoOnly`] refreshes `auto` rows only; the SQL
///   guard `WHERE local_model_bindings.action = 'auto'` makes `rebind` / `ignore`
///   impossible to overwrite, even by a buggy caller.
///
/// Returns the number of rows actually inserted or updated.
pub async fn upsert_auto_bindings_sqlx(
    pool: &SqlitePool,
    entries: &[AutoBindingInput],
    mode: AutoBindingWriteMode,
) -> StoreResult<usize> {
    if entries.is_empty() {
        return Ok(0);
    }
    let sql = match mode {
        AutoBindingWriteMode::InsertMissingOnly => {
            r#"
            INSERT INTO local_model_bindings (
                raw_model_norm, raw_model, provider, action,
                target_base_model_id, created_at, updated_at
            ) VALUES (?, ?, ?, ?, ?, ?, ?)
            ON CONFLICT(raw_model_norm) DO NOTHING
            "#
        }
        AutoBindingWriteMode::RecomputeAutoOnly => {
            r#"
            INSERT INTO local_model_bindings (
                raw_model_norm, raw_model, provider, action,
                target_base_model_id, created_at, updated_at
            ) VALUES (?, ?, ?, ?, ?, ?, ?)
            ON CONFLICT(raw_model_norm) DO UPDATE SET
                target_base_model_id = excluded.target_base_model_id,
                provider = CASE WHEN excluded.provider <> '' THEN excluded.provider
                                ELSE local_model_bindings.provider END,
                updated_at = excluded.updated_at
            WHERE local_model_bindings.action = 'auto'
            "#
        }
    };

    let now = Utc::now().to_rfc3339();
    let mut tx = asset_core::db::begin_immediate(pool).await?;
    let mut written = 0usize;
    for chunk in entries.chunks(AUTO_BINDING_BATCH_SIZE) {
        for entry in chunk {
            let trimmed_raw = entry.raw_model.trim();
            if trimmed_raw.is_empty() {
                continue;
            }
            let raw_model_norm = normalize_raw_model_norm(trimmed_raw);
            let target = entry
                .target_base_model_id
                .as_deref()
                .map(str::trim)
                .filter(|target| !target.is_empty());
            let result = sqlx::query(sql)
                .bind(&raw_model_norm)
                .bind(trimmed_raw)
                .bind(entry.provider.trim())
                .bind(LocalBindingAction::Auto.as_str())
                .bind(target)
                .bind(&now)
                .bind(&now)
                .execute(&mut *tx)
                .await?;
            written += result.rows_affected() as usize;
        }
    }
    tx.commit().await?;
    Ok(written)
}

/// Unconditionally writes the raw model back to `action = 'auto'`.
///
/// This is the explicit "cancel rebind / cancel ignore" product action, so it is
/// allowed to overwrite `rebind` / `ignore`. `created_at` is never touched on an
/// existing row; only `updated_at` moves.
pub async fn revert_local_model_binding_to_auto_sqlx(
    pool: &SqlitePool,
    raw_model: &str,
    provider: &str,
    target_base_model_id: Option<&str>,
) -> StoreResult<()> {
    let trimmed_raw = raw_model.trim();
    if trimmed_raw.is_empty() {
        return Err(StoreError::Validation(
            "raw_model cannot be empty".to_string(),
        ));
    }
    let raw_model_norm = normalize_raw_model_norm(trimmed_raw);
    let target = target_base_model_id
        .map(str::trim)
        .filter(|target| !target.is_empty());
    let now = Utc::now().to_rfc3339();
    let mut tx = asset_core::db::begin_immediate(pool).await?;
    sqlx::query(
        r#"
        INSERT INTO local_model_bindings (
            raw_model_norm, raw_model, provider, action,
            target_base_model_id, created_at, updated_at
        ) VALUES (?, ?, ?, ?, ?, ?, ?)
        ON CONFLICT(raw_model_norm) DO UPDATE SET
            raw_model = excluded.raw_model,
            provider = CASE WHEN excluded.provider <> '' THEN excluded.provider
                            ELSE local_model_bindings.provider END,
            action = excluded.action,
            target_base_model_id = excluded.target_base_model_id,
            updated_at = excluded.updated_at
        "#,
    )
    .bind(&raw_model_norm)
    .bind(trimmed_raw)
    .bind(provider.trim())
    .bind(LocalBindingAction::Auto.as_str())
    .bind(target)
    .bind(&now)
    .bind(&now)
    .execute(&mut *tx)
    .await?;
    asset_core::db::bump_state_revision_sqlx(
        &mut tx,
        asset_core::contracts::StateDomain::Conversations,
    )
    .await
    .map_err(StoreError::external)?;
    tx.commit().await?;
    Ok(())
}

/// Deletes one ledger row outright. Note: product-level "cancel ignore / cancel
/// rebind" must go through [`revert_local_model_binding_to_auto_sqlx`] so the raw
/// model keeps an `auto` ledger entry instead of disappearing.
#[allow(dead_code)]
pub async fn delete_local_model_binding_sqlx(
    pool: &SqlitePool,
    raw_model: &str,
) -> StoreResult<bool> {
    let raw_model_norm = normalize_raw_model_norm(raw_model);
    if raw_model_norm.is_empty() {
        return Ok(false);
    }
    let result = sqlx::query("DELETE FROM local_model_bindings WHERE raw_model_norm = ?")
        .bind(&raw_model_norm)
        .execute(pool)
        .await?;
    Ok(result.rows_affected() > 0)
}

pub async fn load_local_model_bindings_sqlx(
    pool: &SqlitePool,
) -> StoreResult<Vec<LocalModelBinding>> {
    let rows = sqlx::query(
        r#"
        SELECT raw_model_norm, raw_model, provider, action,
               target_base_model_id, created_at, updated_at
        FROM local_model_bindings
        ORDER BY raw_model_norm
        "#,
    )
    .fetch_all(pool)
    .await?;
    Ok(rows.iter().map(row_to_binding).collect())
}

#[cfg(test)]
#[path = "local_model_binding_repo_tests.rs"]
mod tests;

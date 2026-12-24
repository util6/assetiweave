//! Session birth-certificate safety net in the main SQLite database.
//!
//! Disposable sandboxes prevent current probes and ephemeral turns from touching native agent
//! session directories in the first place. This table provides the thin Rust-side fallback for
//! races or runtimes that still persist a session behind our back: **zero JS adapter changes**,
//! checked strictly inside Rust import paths, with retroactive delete/hide reconciliation when a
//! receipt arrives after an import run already picked up the session.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use agent_contracts::{DriverKind, ProbeSessionReceipt, ProbeSessionSink};
use asset_core::contracts::StateDomain;
use asset_core::db::{
    begin_immediate_with_retry, bump_state_revision_sqlx, StoreError, StoreResult,
};
use sqlx::{Row, SqlitePool};

use crate::maintenance::cleanup_repo::delete_conversation_sessions_cascade_sqlx_tx;
use crate::model::id::{format_canonical_session_id, SessionIdBytes, SessionIdTail};
use crate::model::{ConversationRecordKind, ConversationSession};

pub const BIRTH_DISPOSITION_DROP: &str = "drop";
pub const BIRTH_DISPOSITION_HIDE: &str = "hide";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConversationBirthCertificate {
    pub adapter_id: String,
    pub external_id: String,
    pub instance_id: String,
    pub origin: String,
    pub execution_purpose: Option<String>,
    pub disposition: String,
    pub created_at: String,
}

/// Maps a control-plane [`DriverKind`] onto the canonical conversation adapter identifier.
pub fn driver_to_adapter_id(driver: &DriverKind) -> String {
    match driver {
        DriverKind::Claude => "claude-code".to_string(),
        DriverKind::Codex => "codex".to_string(),
        DriverKind::OpenCode => "opencode".to_string(),
        DriverKind::CodeBuddy => "codebuddy".to_string(),
        DriverKind::Antigravity => "antigravity".to_string(),
        DriverKind::DirectHttp => "direct_http".to_string(),
        DriverKind::GenericAcp => "generic_acp".to_string(),
        DriverKind::Custom(id) => id.clone(),
    }
}

/// Classifies whether a session origin should be dropped outright or hidden from user lists.
pub fn disposition_for_origin(origin: &str) -> &'static str {
    match origin {
        "active_probe" | "model_verification" => BIRTH_DISPOSITION_DROP,
        _ => BIRTH_DISPOSITION_HIDE,
    }
}

/// Applies a `"hide"` birth certificate onto an incoming [`ConversationSession`] before storage.
pub(crate) fn apply_birth_certificate_to_session(
    session: &mut ConversationSession,
    cert: &ConversationBirthCertificate,
) {
    session.execution_origin = "internal_agent".to_string();
    if cert.execution_purpose.is_some() {
        session.execution_purpose = cert.execution_purpose.clone();
    }
    session.user_visible = false;
}

pub async fn upsert_birth_certificate_sqlx_tx(
    conn: &mut sqlx::SqliteConnection,
    cert: &ConversationBirthCertificate,
) -> StoreResult<()> {
    sqlx::query(
        r#"
        INSERT INTO conversation_birth_certificates (
            adapter_id, external_id, instance_id, origin, execution_purpose, disposition, created_at
        )
        VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
        ON CONFLICT(adapter_id, external_id) DO UPDATE SET
            instance_id = excluded.instance_id,
            origin = excluded.origin,
            execution_purpose = COALESCE(excluded.execution_purpose, conversation_birth_certificates.execution_purpose),
            disposition = excluded.disposition,
            created_at = excluded.created_at
        "#,
    )
    .bind(&cert.adapter_id)
    .bind(&cert.external_id)
    .bind(&cert.instance_id)
    .bind(&cert.origin)
    .bind(&cert.execution_purpose)
    .bind(&cert.disposition)
    .bind(&cert.created_at)
    .execute(conn)
    .await
    .map_err(StoreError::external)?;
    Ok(())
}

pub async fn load_birth_certificates_batch_conn(
    conn: &mut sqlx::SqliteConnection,
    adapter_id: &str,
    external_ids: &[String],
) -> StoreResult<HashMap<String, ConversationBirthCertificate>> {
    let mut out = HashMap::new();
    if external_ids.is_empty() {
        return Ok(out);
    }
    let ext_json = serde_json::to_string(external_ids).map_err(StoreError::external)?;
    let rows = sqlx::query(
        "SELECT adapter_id, external_id, instance_id, origin, execution_purpose, disposition, created_at \
         FROM conversation_birth_certificates \
         WHERE adapter_id = ?1 AND external_id IN (SELECT value FROM json_each(?2))",
    )
    .bind(adapter_id)
    .bind(&ext_json)
    .fetch_all(conn)
    .await
    .map_err(StoreError::external)?;
    for row in rows {
        let external_id: String = row.try_get("external_id").map_err(StoreError::external)?;
        out.insert(
            external_id.clone(),
            ConversationBirthCertificate {
                adapter_id: row.try_get("adapter_id").map_err(StoreError::external)?,
                external_id,
                instance_id: row.try_get("instance_id").map_err(StoreError::external)?,
                origin: row.try_get("origin").map_err(StoreError::external)?,
                execution_purpose: row
                    .try_get("execution_purpose")
                    .map_err(StoreError::external)?,
                disposition: row.try_get("disposition").map_err(StoreError::external)?,
                created_at: row.try_get("created_at").map_err(StoreError::external)?,
            },
        );
    }
    Ok(out)
}

pub async fn get_birth_certificate_tx(
    conn: &mut sqlx::SqliteConnection,
    adapter_id: &str,
    external_id: &str,
) -> StoreResult<Option<ConversationBirthCertificate>> {
    let row = sqlx::query(
        "SELECT adapter_id, external_id, instance_id, origin, execution_purpose, disposition, created_at \
         FROM conversation_birth_certificates \
         WHERE adapter_id = ?1 AND external_id = ?2",
    )
    .bind(adapter_id)
    .bind(external_id)
    .fetch_optional(conn)
    .await
    .map_err(StoreError::external)?;
    match row {
        Some(row) => Ok(Some(ConversationBirthCertificate {
            adapter_id: row.try_get("adapter_id").map_err(StoreError::external)?,
            external_id: row.try_get("external_id").map_err(StoreError::external)?,
            instance_id: row.try_get("instance_id").map_err(StoreError::external)?,
            origin: row.try_get("origin").map_err(StoreError::external)?,
            execution_purpose: row
                .try_get("execution_purpose")
                .map_err(StoreError::external)?,
            disposition: row.try_get("disposition").map_err(StoreError::external)?,
            created_at: row.try_get("created_at").map_err(StoreError::external)?,
        })),
        None => Ok(None),
    }
}

/// Persists a birth certificate and retroactively deletes/hides any session already imported.
pub async fn record_birth_certificate_and_reconcile_sqlx(
    pool: &SqlitePool,
    receipt: &ProbeSessionReceipt,
) -> StoreResult<()> {
    let external_id = receipt.native_session_id.trim();
    if receipt.session_deleted || external_id.is_empty() {
        return Ok(());
    }
    let cert = ConversationBirthCertificate {
        adapter_id: driver_to_adapter_id(&receipt.driver),
        external_id: external_id.to_string(),
        instance_id: receipt.instance_id.as_str().to_string(),
        origin: receipt.origin.clone(),
        execution_purpose: receipt.execution_purpose.clone(),
        disposition: disposition_for_origin(&receipt.origin).to_string(),
        created_at: receipt.created_at.to_rfc3339(),
    };

    let mut tx = begin_immediate_with_retry(pool, 8).await?;
    upsert_birth_certificate_sqlx_tx(&mut tx, &cert).await?;

    let mut mutated = false;
    if cert.disposition == BIRTH_DISPOSITION_DROP {
        let rows = sqlx::query(
            "SELECT session_id, id_hash_tail FROM conversation_sessions \
             WHERE adapter_id = ?1 AND external_id = ?2",
        )
        .bind(&cert.adapter_id)
        .bind(&cert.external_id)
        .fetch_all(&mut *tx)
        .await
        .map_err(StoreError::external)?;
        let mut session_ids = Vec::with_capacity(rows.len());
        for row in rows {
            let sid_vec: Vec<u8> = row.try_get("session_id").map_err(StoreError::external)?;
            let tail_vec: Vec<u8> = row.try_get("id_hash_tail").map_err(StoreError::external)?;
            if let (Ok(head), Ok(tail)) = (
                SessionIdBytes::try_from(sid_vec.as_slice()),
                SessionIdTail::try_from(tail_vec.as_slice()),
            ) {
                session_ids.push(format_canonical_session_id(
                    ConversationRecordKind::Session,
                    &head,
                    &tail,
                ));
            }
        }
        if !session_ids.is_empty() {
            let deleted = delete_conversation_sessions_cascade_sqlx_tx(
                &mut tx,
                &session_ids,
                Some("birth_certificate"),
                Some(&cert.origin),
            )
            .await?;
            mutated = deleted.deleted.sessions > 0;
        }
    } else {
        let updated = sqlx::query(
            "UPDATE conversation_sessions \
             SET execution_origin = 'internal_agent', \
                 execution_purpose = COALESCE(?1, execution_purpose), \
                 user_visible = 0 \
             WHERE adapter_id = ?2 AND external_id = ?3",
        )
        .bind(&cert.execution_purpose)
        .bind(&cert.adapter_id)
        .bind(&cert.external_id)
        .execute(&mut *tx)
        .await
        .map_err(StoreError::external)?;
        mutated = updated.rows_affected() > 0;
    }

    if mutated {
        bump_state_revision_sqlx(&mut tx, StateDomain::Conversations).await?;
    }
    tx.commit().await.map_err(StoreError::external)?;
    Ok(())
}

/// [`ProbeSessionSink`] backed by the main AssetIWeave SQLite database.
#[derive(Clone, Debug)]
pub struct MainDbSessionBirthSink {
    pool: SqlitePool,
    pending: Arc<Mutex<Vec<tokio::task::JoinHandle<()>>>>,
}

impl MainDbSessionBirthSink {
    pub fn new(pool: SqlitePool) -> Self {
        Self {
            pool,
            pending: Arc::new(Mutex::new(Vec::new())),
        }
    }

    /// Awaits all in-flight asynchronous birth-certificate writes (used before CLI exit).
    pub async fn flush(&self) {
        let handles = {
            let mut guard = self
                .pending
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            std::mem::take(&mut *guard)
        };
        for handle in handles {
            let _ = handle.await;
        }
    }
}

impl ProbeSessionSink for MainDbSessionBirthSink {
    fn on_probe_session(&self, receipt: ProbeSessionReceipt) {
        if receipt.session_deleted || receipt.native_session_id.trim().is_empty() {
            return;
        }
        let Ok(handle) = tokio::runtime::Handle::try_current() else {
            tracing::warn!(
                action = "conversations.birth_certificate.no_runtime",
                driver = %receipt.driver,
                native_session_id = %receipt.native_session_id,
                "skipped persisting session birth certificate because no Tokio runtime is active"
            );
            return;
        };
        let pool = self.pool.clone();
        let join = handle.spawn(async move {
            if let Err(error) = record_birth_certificate_and_reconcile_sqlx(&pool, &receipt).await {
                tracing::warn!(
                    action = "conversations.birth_certificate.record_failed",
                    driver = %receipt.driver,
                    native_session_id = %receipt.native_session_id,
                    error = %error,
                    "failed to persist session birth certificate"
                );
            }
        });
        let mut guard = self
            .pending
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.retain(|handle| !handle.is_finished());
        guard.push(join);
    }
}

#[cfg(test)]
#[path = "birth_certificates_tests.rs"]
mod tests;

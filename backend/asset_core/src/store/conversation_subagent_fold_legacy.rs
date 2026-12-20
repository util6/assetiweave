//! Pre-#492 legacy SQLite write helpers for `conversation_subagent_fold`.
//!
//! `database.rs` runs legacy pseudo-turn folding strictly before `MIGRATOR`
//! upgrades `conversation_sessions` / `conversation_turns` / `conversation_parts`
//! into the 3-tier `BLOB(16)` schema.

use sqlx::{Sqlite, Transaction};

use crate::backend::domain::conversations::id::{derive_conversation_part_id, derive_part_id_key};
use crate::backend::domain::ConversationSession;
use crate::backend::store::conversations::snapshot::PreparedTurn;
use crate::backend::store::{StoreError, StoreResult};

pub(super) async fn upsert_legacy_session_tx(
    tx: &mut Transaction<'_, Sqlite>,
    session: &ConversationSession,
) -> StoreResult<()> {
    sqlx::query(
        r#"
        INSERT INTO conversation_sessions (
            id, source_id, adapter_id, external_id, title, project_path,
            started_at, updated_at, source_locator, source_fingerprint,
            missing, created_at, imported_at, execution_origin,
            execution_purpose, user_visible, last_cwd
        ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)
        ON CONFLICT(id) DO UPDATE SET
            source_id = excluded.source_id,
            adapter_id = excluded.adapter_id,
            external_id = excluded.external_id,
            title = excluded.title,
            project_path = excluded.project_path,
            started_at = excluded.started_at,
            updated_at = excluded.updated_at,
            source_locator = excluded.source_locator,
            source_fingerprint = excluded.source_fingerprint,
            missing = excluded.missing,
            imported_at = excluded.imported_at,
            execution_origin = excluded.execution_origin,
            execution_purpose = excluded.execution_purpose,
            user_visible = excluded.user_visible,
            last_cwd = COALESCE(excluded.last_cwd, conversation_sessions.last_cwd)
        "#,
    )
    .bind(&session.id)
    .bind(&session.source_id)
    .bind(&session.adapter_id)
    .bind(&session.external_id)
    .bind(&session.title)
    .bind(&session.project_path)
    .bind(&session.started_at)
    .bind(&session.updated_at)
    .bind(&session.source_locator)
    .bind(&session.source_fingerprint)
    .bind(i64::from(session.missing))
    .bind(&session.created_at)
    .bind(&session.imported_at)
    .bind(&session.execution_origin)
    .bind(&session.execution_purpose)
    .bind(i64::from(session.user_visible))
    .bind(&session.last_cwd)
    .execute(&mut **tx)
    .await
    .map_err(StoreError::external)?;
    Ok(())
}

pub(super) async fn update_legacy_last_cwd_tx(
    tx: &mut Transaction<'_, Sqlite>,
    session_id: &str,
    last_cwd: Option<&str>,
) -> StoreResult<()> {
    sqlx::query("UPDATE conversation_sessions SET last_cwd = ?1 WHERE id = ?2")
        .bind(last_cwd)
        .bind(session_id)
        .execute(&mut **tx)
        .await
        .map_err(StoreError::external)?;
    Ok(())
}

pub(super) async fn replace_legacy_snapshot_tx(
    tx: &mut Transaction<'_, Sqlite>,
    session: &ConversationSession,
    prepared: &[PreparedTurn],
) -> StoreResult<()> {
    sqlx::query(
        "DELETE FROM conversation_parts \
         WHERE turn_id IN (SELECT id FROM conversation_turns WHERE session_id = ?1)",
    )
    .bind(&session.id)
    .execute(&mut **tx)
    .await
    .map_err(StoreError::external)?;
    sqlx::query("DELETE FROM conversation_turns WHERE session_id = ?1")
        .bind(&session.id)
        .execute(&mut **tx)
        .await
        .map_err(StoreError::external)?;

    for item in prepared {
        let turn = &item.turn;
        let usage_json = turn
            .usage
            .as_ref()
            .and_then(crate::backend::domain::TurnUsage::encode_json);
        sqlx::query(
            r#"
            INSERT INTO conversation_turns (
                id, session_id, turn_index, prompt, process, response,
                started_at, ended_at, model, imported_at, usage_json
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
            "#,
        )
        .bind(&turn.id)
        .bind(&session.id)
        .bind(turn.turn_index)
        .bind(&turn.prompt)
        .bind(&turn.process)
        .bind(&turn.response)
        .bind(&turn.started_at)
        .bind(&turn.ended_at)
        .bind(&turn.model)
        .bind(&turn.imported_at)
        .bind(&usage_json)
        .execute(&mut **tx)
        .await
        .map_err(StoreError::external)?;

        for part in &item.parts {
            let part_id = derive_conversation_part_id(&turn.id, part.part_index);
            let id_key = derive_part_id_key(&part_id).unwrap_or([0u8; 8]);
            sqlx::query(
                r#"
                INSERT INTO conversation_parts (
                    turn_id, part_index, id_key, kind, content, attrs_json, translated_text
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
                "#,
            )
            .bind(&turn.id)
            .bind(part.part_index)
            .bind(id_key.as_slice())
            .bind(&part.kind)
            .bind(&part.content)
            .bind(&part.attrs_json)
            .bind(&part.translated_text)
            .execute(&mut **tx)
            .await
            .map_err(StoreError::external)?;
        }
    }
    Ok(())
}

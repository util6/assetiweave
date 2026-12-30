use crate::model::id::{format_canonical_session_id, SessionIdBytes, SessionIdTail};
use crate::model::ConversationRecordKind;
use asset_core::db::StoreError;
use asset_core::db::StoreResult;
use sqlx::Row;
use std::collections::BTreeSet;

pub(super) async fn mark_missing_conversation_sessions_sqlx_tx(
    conn: &mut sqlx::SqliteConnection,
    source_id: &str,
    incoming_session_ids: &BTreeSet<String>,
    _sync_run_id: &str,
    now: &str,
) -> StoreResult<Vec<String>> {
    let mut changed_session_ids = Vec::new();
    let existing_sessions = sqlx::query(
        "SELECT session_id, id_hash_tail, missing FROM conversation_sessions WHERE source_id = ?1",
    )
    .bind(source_id)
    .fetch_all(&mut *conn)
    .await
    .map_err(StoreError::external)?;
    for row in existing_sessions {
        let sid_vec: Vec<u8> = row.try_get("session_id").map_err(StoreError::external)?;
        let tail_vec: Vec<u8> = row.try_get("id_hash_tail").map_err(StoreError::external)?;
        let (Ok(head), Ok(tail)) = (
            SessionIdBytes::try_from(sid_vec.as_slice()),
            SessionIdTail::try_from(tail_vec.as_slice()),
        ) else {
            continue;
        };
        let missing: i64 = row.try_get("missing").map_err(StoreError::external)?;
        let session_id = format_canonical_session_id(ConversationRecordKind::Session, &head, &tail);
        if incoming_session_ids.contains(&session_id) {
            if missing == 0 {
                continue;
            }
            sqlx::query("UPDATE conversation_sessions SET missing = 0 WHERE session_id = ?1")
                .bind(head.as_slice())
                .execute(&mut *conn)
                .await
                .map_err(StoreError::external)?;
            changed_session_ids.push(session_id);
            continue;
        }
        if missing != 0 {
            continue;
        }
        sqlx::query(
            "UPDATE conversation_sessions SET missing = 1, imported_at = ?1 WHERE session_id = ?2",
        )
        .bind(now)
        .bind(head.as_slice())
        .execute(&mut *conn)
        .await
        .map_err(StoreError::external)?;
        changed_session_ids.push(session_id);
    }
    Ok(changed_session_ids)
}

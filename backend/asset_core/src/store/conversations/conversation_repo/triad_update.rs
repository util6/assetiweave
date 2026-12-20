use sqlx::{AssertSqlSafe, Sqlite, SqlitePool, Transaction};

use super::triad_keys;
use crate::backend::domain::conversations::triad::TurnProcess;
use crate::backend::domain::conversations::{derive_part_id_key, ConversationRecordKind};
use crate::backend::store::{StoreError, StoreResult};

/// Updates a triad item or response translation by jumping straight to the single
/// owning turn via `conversation_triad_part_keys` (#488).
pub async fn update_triad_part_translation_tx(
    tx: &mut Transaction<'_, Sqlite>,
    record_kind: ConversationRecordKind,
    part_id: &str,
    translated_text: &str,
) -> StoreResult<bool> {
    let Some(id_key) = derive_part_id_key(part_id) else {
        return Ok(false);
    };
    let matches =
        triad_keys::lookup_triad_part_keys_by_exact_key(&mut **tx, record_kind, &id_key).await?;
    let is_web = record_kind == ConversationRecordKind::Web;
    let table = if is_web {
        "web_record_turns"
    } else {
        "conversation_turns"
    };

    for m in matches {
        let derived = triad_keys::derive_triad_part_id(record_kind, &m.turn_id, m.part_index);
        if derived != part_id {
            continue;
        }
        let row: Option<(Option<String>, Option<String>)> = sqlx::query_as(AssertSqlSafe(format!(
            "SELECT process, response FROM {table} WHERE id = ?1"
        )))
        .bind(&m.turn_id)
        .fetch_optional(&mut **tx)
        .await
        .map_err(StoreError::external)?;
        let Some((process_json, response_text)) = row else {
            continue;
        };

        let mut process: TurnProcess = process_json
            .as_deref()
            .and_then(|s| serde_json::from_str(s).ok())
            .unwrap_or_default();
        let mut updated = false;

        if !m.is_response {
            if let Some(item) = process.items.iter_mut().find(|item| item.seq == m.part_index) {
                item.translated_text = Some(translated_text.to_string());
                updated = true;
            }
        } else if response_text.as_deref().is_some_and(|r| !r.trim().is_empty()) {
            process.response_translated_text = Some(translated_text.to_string());
            updated = true;
        }

        if updated {
            let new_json = serde_json::to_string(&process).map_err(StoreError::external)?;
            sqlx::query(AssertSqlSafe(format!(
                "UPDATE {table} SET process = ?1 WHERE id = ?2"
            )))
            .bind(new_json)
            .bind(&m.turn_id)
            .execute(&mut **tx)
            .await
            .map_err(StoreError::external)?;
            return Ok(true);
        }
    }

    Ok(false)
}

pub async fn update_triad_part_translation(
    pool: &SqlitePool,
    record_kind: ConversationRecordKind,
    part_id: &str,
    translated_text: &str,
) -> StoreResult<bool> {
    let mut tx = crate::backend::store::begin_immediate(pool).await?;
    let res =
        update_triad_part_translation_tx(&mut tx, record_kind, part_id, translated_text).await?;
    if res {
        tx.commit().await.map_err(StoreError::external)?;
    }
    Ok(res)
}

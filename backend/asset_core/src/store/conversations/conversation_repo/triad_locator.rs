use super::projection::{
    conversation_card_block_locator, load_conversation_card_projection_context_for_record_sqlx,
};
use super::*;
use crate::backend::domain::conversations::triad::TurnProcess;
use crate::backend::domain::conversations::{
    derive_conversation_part_id, derive_part_id_key, derive_standard_part_id,
    parse_id_key_prefix, ConversationBlockDetail, ConversationCardRenderer,
    ConversationContentCardDescriptor, ConversationPart, ConversationPartKind,
    ConversationPartRole, ConversationRecordKind, IdKeyLookup,
};

#[derive(Debug, Clone)]
pub struct TriadPartCandidate {
    pub full_id: String,
    pub session_id: String,
    pub turn_id: String,
    pub part_index: i64,
    pub is_web: bool,
    pub is_response: bool,
}

/// Resolves triad command/response parts via the clustered `conversation_triad_part_keys`
/// lookup table — zero reads from `conversation_turns`/`web_record_turns` and zero JSON parsing.
pub async fn query_triad_parts_by_prefix(
    pool: &SqlitePool,
    clean_hash: &str,
    allow_session: bool,
    allow_web: bool,
) -> StoreResult<Vec<TriadPartCandidate>> {
    let Some(parsed) = parse_id_key_prefix(clean_hash) else {
        return Ok(Vec::new());
    };
    let lower_clean = parsed.normalized_hex;
    let mut candidates = Vec::new();

    for (enabled, kind, is_web) in [
        (allow_session, ConversationRecordKind::Session, false),
        (allow_web, ConversationRecordKind::Web, true),
    ] {
        if !enabled {
            continue;
        }
        let matches = match &parsed.lookup {
            IdKeyLookup::Exact(key) => {
                triad_keys::lookup_triad_part_keys_by_exact_key(pool, kind, key).await?
            }
            IdKeyLookup::Range { low, high } => {
                triad_keys::lookup_triad_part_keys_by_range(pool, kind, low, high.as_ref()).await?
            }
        };
        for m in matches {
            let full_id = if is_web {
                derive_standard_part_id("web-record-part", &m.turn_id, m.part_index)
            } else {
                derive_conversation_part_id(&m.turn_id, m.part_index)
            };
            if matches_hash_or_key(&full_id, &lower_clean) {
                candidates.push(TriadPartCandidate {
                    full_id,
                    session_id: m.session_id,
                    turn_id: m.turn_id,
                    part_index: m.part_index,
                    is_web,
                    is_response: m.is_response,
                });
            }
        }
    }

    Ok(candidates)
}

fn matches_hash_or_key(full_id: &str, clean_prefix: &str) -> bool {
    let clean_id = full_id
        .strip_prefix("conversation-part-")
        .or_else(|| full_id.strip_prefix("web-record-part-"))
        .unwrap_or(full_id);
    if clean_id.starts_with(clean_prefix) || full_id.starts_with(clean_prefix) {
        return true;
    }
    if clean_prefix.len() <= 16 {
        if let Some(id_key) = derive_part_id_key(full_id) {
            let key_hex: String = id_key.iter().map(|b| format!("{:02x}", b)).collect();
            if key_hex.starts_with(clean_prefix) {
                return true;
            }
        }
    }
    false
}

/// Loads a single triad command/response block by jumping directly via
/// `conversation_triad_part_keys` to the owning turn row.
pub async fn load_triad_block_detail(
    pool: &SqlitePool,
    record_kind: ConversationRecordKind,
    resolved_part_id: &str,
    block_id: &str,
) -> StoreResult<Option<ConversationBlockDetail>> {
    let Some(id_key) = derive_part_id_key(resolved_part_id) else {
        return Ok(None);
    };
    let matches =
        triad_keys::lookup_triad_part_keys_by_exact_key(pool, record_kind, &id_key).await?;
    let is_web = record_kind == ConversationRecordKind::Web;
    let table = if is_web {
        "web_record_turns"
    } else {
        "conversation_turns"
    };

    for m in matches {
        let derived = triad_keys::derive_triad_part_id(record_kind, &m.turn_id, m.part_index);
        if derived != resolved_part_id {
            continue;
        }
        let row: Option<(String, String, Option<String>, Option<String>)> = sqlx::query_as(
            AssertSqlSafe(format!(
                "SELECT session_id, id, process, response FROM {table} WHERE id = ?1"
            )),
        )
        .bind(&m.turn_id)
        .fetch_optional(pool)
        .await
        .map_err(StoreError::external)?;
        let Some((session_id, turn_id, process_json, response_text)) = row else {
            continue;
        };
        let process: Option<TurnProcess> = process_json
            .as_deref()
            .and_then(|s| serde_json::from_str(s).ok());

        if !m.is_response {
            if let Some(ref p) = process {
                if let Some(item) = p.items.iter().find(|item| item.seq == m.part_index) {
                    return build_process_item_detail(
                        pool,
                        record_kind,
                        &session_id,
                        &turn_id,
                        resolved_part_id,
                        block_id,
                        p,
                        item,
                    )
                    .await
                    .map(Some);
                }
            }
        } else if let Some(ref resp) = response_text {
            if !resp.trim().is_empty() {
                return build_response_detail(
                    pool,
                    record_kind,
                    &session_id,
                    &turn_id,
                    resolved_part_id,
                    block_id,
                    m.part_index,
                    process.as_ref(),
                    resp,
                )
                .await
                .map(Some);
            }
        }
    }

    Ok(None)
}

#[allow(clippy::too_many_arguments)]
async fn build_process_item_detail(
    pool: &SqlitePool,
    record_kind: ConversationRecordKind,
    session_id: &str,
    turn_id: &str,
    resolved_part_id: &str,
    block_id: &str,
    process: &TurnProcess,
    item: &crate::backend::domain::conversations::triad::TurnProcessItem,
) -> StoreResult<ConversationBlockDetail> {
    let (adapter_id, card_kinds) =
        load_conversation_card_projection_context_for_record_sqlx(pool, record_kind, session_id)
            .await?;
    let cwd = item.cwd.clone().or_else(|| process.cwd.clone());
    let source_execution_id = Some(format!("exec-{turn_id}-{}", item.seq));
    let part = ConversationPart {
        id: resolved_part_id.to_string(),
        turn_id: turn_id.to_string(),
        part_index: item.seq,
        role: ConversationPartRole::Tool,
        kind: ConversationPartKind::Command,
        text: item.summary.clone(),
        language: None,
        command: item.content.clone(),
        cwd,
        status: item.status.clone(),
        exit_code: item.exit_code,
        command_label: item.label.clone(),
        source_execution_id,
        content_card: Some(ConversationContentCardDescriptor {
            schema_version: 1,
            kind: item.kind.clone(),
            renderer: None,
            semantic_role: None,
        }),
        metadata_json: None,
        translated_text: item.translated_text.clone(),
        signal: item.signal.clone(),
        tool_name: None,
        file_path: None,
    };
    let cards =
        crate::backend::domain::conversations::projection::project_conversation_content_cards(
            &part,
            &adapter_id,
            &card_kinds,
        )?;
    let card = cards
        .iter()
        .find(|card| card.node_id == block_id || card.node_id == resolved_part_id)
        .or_else(|| cards.first());

    if let Some(card) = card {
        let mut locator = conversation_card_block_locator(record_kind, session_id, &part, card);
        if block_id == part.id
            || resolved_part_id == part.id
            || crate::backend::domain::conversation_id_fragment(&part.id) == block_id
        {
            locator.block_id = block_id.to_string();
        }
        Ok(ConversationBlockDetail {
            locator,
            content: card.body.clone(),
            translated_content: card.translated_body.clone(),
        })
    } else {
        let content = item
            .content
            .clone()
            .or_else(|| item.summary.clone())
            .unwrap_or_default();
        let locator = fallback_locator(
            record_kind,
            session_id,
            &part,
            block_id,
            item.kind.clone(),
            item.label.clone(),
            None,
            content.chars().count(),
        );
        Ok(ConversationBlockDetail {
            locator,
            content,
            translated_content: item.translated_text.clone(),
        })
    }
}

#[allow(clippy::too_many_arguments)]
async fn build_response_detail(
    pool: &SqlitePool,
    record_kind: ConversationRecordKind,
    session_id: &str,
    turn_id: &str,
    resolved_part_id: &str,
    block_id: &str,
    resp_seq: i64,
    process: Option<&TurnProcess>,
    resp: &str,
) -> StoreResult<ConversationBlockDetail> {
    let is_web = record_kind == ConversationRecordKind::Web;
    let (adapter_id, card_kinds) =
        load_conversation_card_projection_context_for_record_sqlx(pool, record_kind, session_id)
            .await?;
    let resp_card_kind = if is_web {
        format!("{adapter_id}.answer")
    } else {
        process
            .and_then(|p| p.response_card_kind.clone())
            .unwrap_or_else(|| "answer".to_string())
    };
    let part = ConversationPart {
        id: resolved_part_id.to_string(),
        turn_id: turn_id.to_string(),
        part_index: resp_seq,
        role: ConversationPartRole::Assistant,
        kind: ConversationPartKind::Text,
        text: Some(resp.to_string()),
        language: None,
        command: None,
        cwd: None,
        status: None,
        exit_code: None,
        command_label: None,
        source_execution_id: None,
        content_card: Some(ConversationContentCardDescriptor {
            schema_version: 1,
            kind: resp_card_kind.clone(),
            renderer: None,
            semantic_role: None,
        }),
        metadata_json: None,
        translated_text: process.and_then(|p| p.response_translated_text.clone()),
        signal: None,
        tool_name: None,
        file_path: None,
    };
    let cards =
        crate::backend::domain::conversations::projection::project_conversation_content_cards(
            &part,
            &adapter_id,
            &card_kinds,
        )?;
    let card = cards
        .iter()
        .find(|card| card.node_id == block_id || card.node_id == resolved_part_id)
        .or_else(|| cards.first());

    if let Some(card) = card {
        let mut locator = conversation_card_block_locator(record_kind, session_id, &part, card);
        if block_id == part.id
            || resolved_part_id == part.id
            || crate::backend::domain::conversation_id_fragment(&part.id) == block_id
        {
            locator.block_id = block_id.to_string();
        }
        Ok(ConversationBlockDetail {
            locator,
            content: card.body.clone(),
            translated_content: card.translated_body.clone(),
        })
    } else {
        let locator = fallback_locator(
            record_kind,
            session_id,
            &part,
            block_id,
            resp_card_kind,
            None,
            Some("answer".to_string()),
            resp.chars().count(),
        );
        Ok(ConversationBlockDetail {
            locator,
            content: resp.to_string(),
            translated_content: process.and_then(|p| p.response_translated_text.clone()),
        })
    }
}

pub use super::triad_update::*;

#[allow(clippy::too_many_arguments)]
fn fallback_locator(
    record_kind: ConversationRecordKind,
    session_id: &str,
    part: &ConversationPart,
    block_id: &str,
    kind: String,
    label: Option<String>,
    semantic_role: Option<String>,
    content_len: usize,
) -> ConversationBlockLocator {
    ConversationBlockLocator {
        record_kind: conversation_record_kind_label(record_kind).to_string(),
        session_id: session_id.to_string(),
        turn_id: part.turn_id.clone(),
        block_id: block_id.to_string(),
        part_id: Some(part.id.clone()),
        kind,
        label,
        semantic_role,
        renderer: ConversationCardRenderer::Plain,
        role: part.role,
        content_length: content_len,
        language: part.language.clone(),
        cwd: part.cwd.clone(),
        status: part.status.clone(),
        exit_code: part.exit_code,
    }
}

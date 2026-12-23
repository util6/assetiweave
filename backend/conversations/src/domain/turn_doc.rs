//! 3-tier conversation turn storage codecs (`qa` warm blob + `docs` cold blob)
//! and deterministic hot-table metric/translation extraction (#492).

use serde::{Deserialize, Serialize};

use super::triad::{TriadPart, TurnProcess};

pub const TURN_BLOB_CODEC_RAW: i64 = 0;
pub const TURN_BLOB_CODEC_ZSTD: i64 = 1;
pub const TURN_DOC_SCHEMA_VERSION_V1: i64 = 1;
pub const TURN_ZSTD_THRESHOLD_BYTES: usize = 512;
pub const TURN_ZSTD_LEVEL: i32 = 3;

pub const TURN_ACTIVITY_COMMAND: i64 = 1 << 0;
pub const TURN_ACTIVITY_TOOL: i64 = 1 << 1;
pub const TURN_ACTIVITY_FILE_CHANGE: i64 = 1 << 2;
pub const TURN_ACTIVITY_SUBAGENT: i64 = 1 << 3;

/// Warm QA payload stored in `*_turn_qa`. Intentionally omits `deny_unknown_fields`
/// for forward compatibility with future schema versions.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct TurnQaV1 {
    pub p: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub r: Option<String>,
}

/// Intermediate part persisted inside cold `*_turn_docs` (without `translated_text`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoredTurnPart {
    pub part_index: i64,
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attrs_json: Option<String>,
}

impl StoredTurnPart {
    pub fn from_triad_part(part: &TriadPart) -> Self {
        Self {
            part_index: part.part_index,
            kind: part.kind.clone(),
            content: part.content.clone(),
            attrs_json: part.attrs_json.clone(),
        }
    }

    pub fn to_triad_part(&self) -> TriadPart {
        TriadPart {
            part_index: self.part_index,
            kind: self.kind.clone(),
            content: self.content.clone(),
            attrs_json: self.attrs_json.clone(),
            translated_text: None,
        }
    }
}

/// Cold process document stored in `*_turn_docs`. Intentionally omits
/// `deny_unknown_fields` so offline historical sessions stay readable across upgrades.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct TurnDocV1 {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub process: Option<TurnProcess>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub parts: Vec<StoredTurnPart>,
}

impl TurnDocV1 {
    pub fn is_empty(&self) -> bool {
        self.process.as_ref().is_none_or(TurnProcess::is_empty) && self.parts.is_empty()
    }
}

/// Precomputed hot metrics stored on `*_turns` so L1 outline and cleanup
/// candidate scans never read cold `*_turn_docs`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TurnHotMetrics {
    pub qa_chars: i64,
    pub detail_chars: i64,
    pub cards_count: i64,
    pub activity_flags: i64,
    pub answer_part_idx: Option<i64>,
}

pub fn encode_blob_payload(raw: &[u8]) -> Result<(i64, Vec<u8>), String> {
    if raw.len() >= TURN_ZSTD_THRESHOLD_BYTES {
        let compressed = zstd::bulk::compress(raw, TURN_ZSTD_LEVEL)
            .map_err(|err| format!("zstd compress failed: {err}"))?;
        if compressed.len() < raw.len() {
            return Ok((TURN_BLOB_CODEC_ZSTD, compressed));
        }
    }
    Ok((TURN_BLOB_CODEC_RAW, raw.to_vec()))
}

pub fn decode_blob_payload(codec: i64, blob: &[u8]) -> Result<Vec<u8>, String> {
    match codec {
        TURN_BLOB_CODEC_RAW => Ok(blob.to_vec()),
        TURN_BLOB_CODEC_ZSTD => {
            zstd::stream::decode_all(blob).map_err(|err| format!("zstd decompress failed: {err}"))
        }
        other => Err(format!("unsupported turn blob codec: {other}")),
    }
}

pub fn encode_turn_qa(prompt: &str, response: Option<&str>) -> Result<(i64, Vec<u8>), String> {
    let payload = TurnQaV1 {
        p: prompt.to_string(),
        r: response.map(str::to_string),
    };
    let raw =
        serde_json::to_vec(&payload).map_err(|err| format!("encode TurnQaV1 failed: {err}"))?;
    encode_blob_payload(&raw)
}

pub fn decode_turn_qa(codec: i64, blob: &[u8]) -> Result<TurnQaV1, String> {
    let raw = decode_blob_payload(codec, blob)?;
    serde_json::from_slice(&raw).map_err(|err| format!("decode TurnQaV1 failed: {err}"))
}

pub fn encode_turn_doc(doc: &TurnDocV1) -> Result<(i64, Vec<u8>), String> {
    let raw = serde_json::to_vec(doc).map_err(|err| format!("encode TurnDocV1 failed: {err}"))?;
    encode_blob_payload(&raw)
}

pub fn decode_turn_doc(codec: i64, blob: &[u8]) -> Result<TurnDocV1, String> {
    let raw = decode_blob_payload(codec, blob)?;
    serde_json::from_slice(&raw).map_err(|err| format!("decode TurnDocV1 failed: {err}"))
}

/// Extracts non-empty translations from `process` (response + items) and `parts`,
/// clears them from `process`, and returns `(SHA256(source_text), translated_text)` pairs.
pub fn extract_and_strip_translations(
    process: Option<&mut TurnProcess>,
    response: Option<&str>,
    parts: &[TriadPart],
) -> Vec<([u8; 32], String)> {
    let mut out = Vec::new();
    if let Some(proc_val) = process {
        if let Some(translated) = proc_val.response_translated_text.take() {
            let trimmed = translated.trim();
            if !trimmed.is_empty() {
                if let Some(src) = response.filter(|s| !s.trim().is_empty()) {
                    out.push((super::id::translation_content_hash(src), translated));
                }
            }
        }
        for item in &mut proc_val.items {
            if let Some(translated) = item.translated_text.take() {
                let trimmed = translated.trim();
                if !trimmed.is_empty() {
                    if let Some(src) = item
                        .content
                        .as_deref()
                        .or(item.summary.as_deref())
                        .filter(|s| !s.trim().is_empty())
                    {
                        out.push((super::id::translation_content_hash(src), translated));
                    }
                }
            }
        }
    }
    for part in parts {
        if let Some(ref translated) = part.translated_text {
            if !translated.trim().is_empty() {
                if let Some(src) = part.content.as_deref().filter(|s| !s.trim().is_empty()) {
                    out.push((super::id::translation_content_hash(src), translated.clone()));
                }
            }
        }
    }
    out
}

/// Computes `activity_flags` bitmask for substantive activity checks without parsing cold docs.
pub fn compute_turn_activity_flags(process: Option<&TurnProcess>, parts: &[StoredTurnPart]) -> i64 {
    let mut flags = 0i64;
    if let Some(proc_val) = process {
        for item in &proc_val.items {
            if item.kind == "subagent" || item.kind.ends_with(".subagent") {
                flags |= TURN_ACTIVITY_SUBAGENT;
            } else {
                flags |= TURN_ACTIVITY_COMMAND;
            }
        }
    }
    for part in parts {
        let lower = part.kind.to_ascii_lowercase();
        let semantic = part
            .attrs_json
            .as_deref()
            .and_then(|raw| serde_json::from_str::<serde_json::Value>(raw).ok())
            .and_then(|val| {
                val.get("semantic_role")
                    .and_then(serde_json::Value::as_str)
                    .map(crate::search::types::normalize_conversation_semantic_key)
            });
        if semantic.as_deref() == Some("subagent")
            || lower == "subagent"
            || lower.ends_with(".subagent")
        {
            flags |= TURN_ACTIVITY_SUBAGENT;
        } else if semantic.as_deref() == Some("file-change")
            || lower == "file_change"
            || lower == "file-change"
            || lower.ends_with(".file_change")
            || lower.ends_with(".file-change")
        {
            flags |= TURN_ACTIVITY_FILE_CHANGE;
        } else if semantic.as_deref() == Some("command") || lower == "command" {
            flags |= TURN_ACTIVITY_COMMAND;
        } else if semantic.as_deref() == Some("tool") || lower == "tool" || lower.ends_with(".tool")
        {
            flags |= TURN_ACTIVITY_TOOL;
        }
    }
    flags
}

/// Resolves the canonical `part_index` assigned to a turn's final response using
/// the exact same rule as `merge_turn_triad`.
pub fn resolve_answer_part_index(
    process: Option<&TurnProcess>,
    response: Option<&str>,
    parts: &[StoredTurnPart],
) -> Option<i64> {
    let resp = response?;
    if resp.trim().is_empty() {
        return None;
    }
    if let Some(seq) = process.and_then(|p| p.response_seq) {
        return Some(seq);
    }
    let max_item_seq = process
        .into_iter()
        .flat_map(|p| p.items.iter().map(|i| i.seq))
        .max();
    let max_part_seq = parts.iter().map(|p| p.part_index).max();
    let max_existing = match (max_item_seq, max_part_seq) {
        (Some(a), Some(b)) => a.max(b),
        (Some(a), None) => a,
        (None, Some(b)) => b,
        (None, None) => -1,
    };
    Some(max_existing + 1)
}

/// Computes all hot turn metrics stored in `*_turns`.
pub fn compute_turn_metrics(
    prompt: &str,
    response: Option<&str>,
    process: Option<&TurnProcess>,
    parts: &[StoredTurnPart],
) -> TurnHotMetrics {
    let qa_chars = (prompt.chars().count() + response.map_or(0, |r| r.chars().count())) as i64;
    let answer_part_idx = resolve_answer_part_index(process, response, parts);
    let mut detail_chars = 0usize;
    let mut cards_count = usize::from(answer_part_idx.is_some());

    if let Some(proc_val) = process {
        for item in &proc_val.items {
            if item.kind == "subagent" {
                continue;
            }
            cards_count += 1;
            if let Some(text) = item.content.as_deref().or(item.summary.as_deref()) {
                detail_chars += text.chars().count();
            }
        }
    }
    for part in parts {
        cards_count += 1;
        if let Some(text) = part.content.as_deref() {
            detail_chars += text.chars().count();
        }
    }
    TurnHotMetrics {
        qa_chars,
        detail_chars: detail_chars as i64,
        cards_count: cards_count as i64,
        activity_flags: compute_turn_activity_flags(process, parts),
        answer_part_idx,
    }
}

#[cfg(test)]
#[path = "turn_doc_tests.rs"]
mod tests;

use crate::model::id::{format_canonical_session_id, SessionIdBytes, SessionIdTail};
use crate::model::ConversationRecordKind;
use crate::model::ConversationSession;
use crate::model::ConversationStream;
use crate::model::NormalizedConversationSession;
use asset_core::db::StoreError;
use asset_core::db::StoreResult;
use sha2::{Digest, Sha256};
use sqlx::FromRow;

#[derive(Debug, FromRow)]
pub struct WebRecordSessionListItemRow {
    pub session_id: Vec<u8>,
    pub id_hash_tail: Vec<u8>,
    pub source_id: String,
    pub adapter_id: String,
    pub external_id: String,
    pub title: String,
    pub project_path: Option<String>,
    pub started_at: Option<String>,
    pub updated_at: Option<String>,
    pub source_locator: Option<String>,
    pub source_fingerprint: Option<String>,
    pub missing: i64,
    pub created_at: String,
    pub imported_at: String,
    pub turn_count: i64,
    #[sqlx(default)]
    pub latest_prompt: Option<String>,
}

impl WebRecordSessionListItemRow {
    pub fn canonical_id(&self) -> StoreResult<String> {
        let head = SessionIdBytes::try_from(self.session_id.as_slice())
            .map_err(|_| StoreError::external("invalid web session_id blob length"))?;
        let tail = SessionIdTail::try_from(self.id_hash_tail.as_slice())
            .map_err(|_| StoreError::external("invalid web id_hash_tail blob length"))?;
        Ok(format_canonical_session_id(
            ConversationRecordKind::Web,
            &head,
            &tail,
        ))
    }
}

#[derive(Debug, FromRow)]
#[allow(dead_code)]
pub struct ExistingWebRecordSessionRow {
    pub title: String,
    pub started_at: Option<String>,
    pub updated_at: Option<String>,
    pub source_locator: Option<String>,
    pub source_fingerprint: Option<String>,
    pub missing: i64,
}

pub fn web_record_session_from_normalized(
    source: &ConversationStream,
    normalized: &NormalizedConversationSession,
    now: &str,
) -> ConversationSession {
    ConversationSession {
        id: stable_id("web-record-session", &[&source.id, &normalized.external_id]),
        source_id: source.id.clone(),
        adapter_id: source.adapter_id.clone(),
        external_id: normalized.external_id.clone(),
        title: normalized
            .title
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .unwrap_or("Untitled web conversation")
            .to_string(),
        project_path: None,
        started_at: normalized.started_at.clone(),
        updated_at: normalized.updated_at.clone(),
        source_locator: normalized.source_locator.clone(),
        source_fingerprint: normalized.source_fingerprint.clone(),
        missing: false,
        created_at: now.to_string(),
        imported_at: now.to_string(),
        execution_origin: "user".to_string(),
        execution_purpose: None,
        user_visible: true,
        last_cwd: None,
    }
}

pub fn normalize_query(query: Option<&str>) -> Option<String> {
    query
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_lowercase)
}

#[allow(dead_code)]
pub fn first_line(text: &str) -> String {
    let line = text
        .lines()
        .find(|line| !line.trim().is_empty())
        .unwrap_or("Untitled question");
    let trimmed = line.trim();
    if trimmed.chars().count() > 96 {
        trimmed.chars().take(96).collect()
    } else {
        trimmed.to_string()
    }
}

pub fn stable_id(prefix: &str, parts: &[&str]) -> String {
    let mut hasher = Sha256::new();
    for part in parts {
        hasher.update(part.as_bytes());
        hasher.update(b"\0");
    }
    format!("{prefix}-{:x}", hasher.finalize())
}

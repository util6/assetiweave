use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutboxEnvelope {
    pub event_id: String,
    pub event_type: String,
    pub source_id: Option<String>,
    pub revision_start: Option<i64>,
    pub revision_end: Option<i64>,
    pub payload: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutboxRecord {
    pub seq: i64,
    pub event_id: String,
    pub event_type: String,
    pub source_id: Option<String>,
    pub revision_start: Option<i64>,
    pub revision_end: Option<i64>,
    pub payload: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "event_type", rename_all = "snake_case")]
pub enum DomainEvent {
    ConversationSourceCommitted {
        event_id: String,
        sync_run_id: String,
        source_id: String,
        revision_start: i64,
        revision_end: i64,
        changed_session_ids: Option<Vec<String>>,
    },
}

impl DomainEvent {
    pub fn conversation_source_committed(
        sync_run_id: &str,
        source_id: &str,
        revision: i64,
        changed_session_ids: impl IntoIterator<Item = String>,
    ) -> Self {
        Self::ConversationSourceCommitted {
            event_id: format!("evt-{}", Uuid::new_v4().simple()),
            sync_run_id: sync_run_id.to_string(),
            source_id: source_id.to_string(),
            revision_start: revision,
            revision_end: revision,
            changed_session_ids: cap_changed_session_ids(changed_session_ids),
        }
    }

    pub fn metadata(&self) -> (&str, Option<&str>, Option<i64>, Option<i64>) {
        match self {
            Self::ConversationSourceCommitted {
                source_id,
                revision_start,
                revision_end,
                ..
            } => (
                "conversation_source_committed",
                Some(source_id),
                Some(*revision_start),
                Some(*revision_end),
            ),
        }
    }

    pub fn to_outbox_envelope(&self) -> Result<OutboxEnvelope, serde_json::Error> {
        let (event_type, source_id, revision_start, revision_end) = self.metadata();
        let payload = serde_json::to_string(self)?;
        let event_id = match self {
            Self::ConversationSourceCommitted { event_id, .. } => event_id.clone(),
        };
        Ok(OutboxEnvelope {
            event_id,
            event_type: event_type.to_string(),
            source_id: source_id.map(ToString::to_string),
            revision_start,
            revision_end,
            payload,
        })
    }

    pub fn from_outbox_record(record: &OutboxRecord) -> Result<Self, serde_json::Error> {
        serde_json::from_str(&record.payload)
    }
}

pub fn cap_changed_session_ids(ids: impl IntoIterator<Item = String>) -> Option<Vec<String>> {
    let mut ids = ids.into_iter().collect::<Vec<_>>();
    ids.sort();
    ids.dedup();
    (ids.len() <= 256).then_some(ids)
}

#[cfg(test)]
#[path = "events_tests.rs"]
mod tests;

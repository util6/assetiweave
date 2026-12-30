use crate::model::ConversationRecordKind;

/// Canonical table names and ID prefixes for one record family in the 3-tier schema.
#[derive(Debug, Clone, Copy)]
pub struct ThreeTierTables {
    pub kind: ConversationRecordKind,
    pub sessions: &'static str,
    pub turns: &'static str,
    pub qa: &'static str,
    pub docs: &'static str,
    pub part_index: &'static str,
    pub translations: &'static str,
    pub session_id_prefix: &'static str,
    pub turn_id_prefix: &'static str,
    pub part_id_prefix: &'static str,
    pub has_usage: bool,
    pub is_web: bool,
}

impl ThreeTierTables {
    pub fn for_kind(kind: ConversationRecordKind) -> Self {
        match kind {
            ConversationRecordKind::Session => Self {
                kind,
                sessions: "conversation_sessions",
                turns: "conversation_turns",
                qa: "conversation_turn_qa",
                docs: "conversation_turn_docs",
                part_index: "conversation_part_index",
                translations: "conversation_translations",
                session_id_prefix: "conversation-session",
                turn_id_prefix: "conversation-turn",
                part_id_prefix: "conversation-part",
                has_usage: true,
                is_web: false,
            },
            ConversationRecordKind::Web => Self {
                kind,
                sessions: "web_record_sessions",
                turns: "web_record_turns",
                qa: "web_record_turn_qa",
                docs: "web_record_turn_docs",
                part_index: "web_record_part_index",
                translations: "web_record_translations",
                session_id_prefix: "web-record-session",
                turn_id_prefix: "web-record-turn",
                part_id_prefix: "web-record-part",
                has_usage: false,
                is_web: true,
            },
        }
    }
}

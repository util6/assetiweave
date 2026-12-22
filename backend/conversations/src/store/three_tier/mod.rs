//! 3-tier conversation & web-record storage engine (#492).

use crate::domain::ConversationRecordKind;

pub mod merge;
pub mod migration;
#[cfg(any(test, feature = "test-support"))]
pub mod test_seed;
pub mod translations;
pub mod turn_io;
pub mod turn_write;

pub use merge::{
    merge_conversation_database_sqlx, ConversationDatabaseMergeStoreReport,
    ConversationMergeFamilyCounts,
};

#[allow(unused_imports)]
pub use migration::SourceIdRebindHook;
pub(crate) use migration::{converge_legacy_conversation_tables, maybe_create_pre_492_backup};
#[allow(unused_imports)]
pub use translations::{
    hydrate_parts_with_translations, load_session_translations_map_sqlx,
    update_part_translation_sqlx, upsert_translation_sqlx_tx,
};
#[allow(unused_imports)]
pub use turn_io::{
    build_session_canonical_id, decode_turn_doc_row, decode_turn_qa_row,
    load_session_outline_qa_sqlx, load_session_turns_hydrated_sqlx, load_single_card_detail_sqlx,
    load_single_turn_detail_sqlx, resolve_session_row_by_canonical_id, resolve_turn_id_by_key_sqlx,
    resolve_turn_prompt_sqlx, SessionOutlineQaTurn,
};
pub(crate) use turn_write::prepare_three_tier_turn;
#[allow(unused_imports)]
pub use turn_write::{
    compute_turn_content_hash, extract_part_index_entries, insert_three_tier_turn_tx,
    refresh_session_hot_stats_tx, update_reprojected_turn_doc_tx, PartIndexEntry,
    PreparedThreeTierTurn, ThreeTierTurnMeta,
};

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

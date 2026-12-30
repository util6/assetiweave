//! 3-tier conversation & web-record storage engine (#492).

mod tables;
#[cfg(any(test, feature = "test-support"))]
pub mod test_seed;
pub mod turn_io;
pub mod turn_write;

pub use tables::ThreeTierTables;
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

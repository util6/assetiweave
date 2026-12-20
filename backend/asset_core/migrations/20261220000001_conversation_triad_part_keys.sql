-- #488 [T04]: Purely derived transitional lookup index eliminating full-table
-- JSON scans in `triad_locator.rs` and `triad_update.rs`.
-- Zero foreign keys and zero triggers so older binaries remain compatible and
-- T09 (#492) can cleanly retire this table during three-tier convergence.
CREATE TABLE IF NOT EXISTS conversation_triad_part_keys (
    record_kind TEXT    NOT NULL,
    id_key      BLOB    NOT NULL,
    session_id  TEXT    NOT NULL,
    turn_id     TEXT    NOT NULL,
    part_index  INTEGER NOT NULL,
    is_response INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (record_kind, id_key, turn_id, part_index)
) WITHOUT ROWID;

CREATE INDEX IF NOT EXISTS idx_conversation_triad_part_keys_session
    ON conversation_triad_part_keys (record_kind, session_id);

CREATE INDEX IF NOT EXISTS idx_conversation_triad_part_keys_turn
    ON conversation_triad_part_keys (record_kind, turn_id);

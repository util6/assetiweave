-- Migration: 20261226000001_conversation_skill_invocations.sql
-- Issue #534 / #535 [T01]:
-- Single fact link table recording deterministic Prompt skill mentions extracted
-- from visible main-session human turns. Prompt text in `conversation_turn_qa`
-- stays untouched so content hashes, cross-machine merge, and FTS remain pure.

CREATE TABLE conversation_skill_invocations (
    session_id       BLOB    NOT NULL,
    turn_index       INTEGER NOT NULL,
    occurrence_index INTEGER NOT NULL,
    char_start       INTEGER,
    char_end         INTEGER,
    skill_slug       TEXT    NOT NULL,
    syntax_kind      TEXT    NOT NULL,
    raw_token        TEXT    NOT NULL,
    raw_skill_path   TEXT,
    PRIMARY KEY (session_id, turn_index, occurrence_index),
    FOREIGN KEY (session_id, turn_index)
        REFERENCES conversation_turns(session_id, turn_index)
        ON DELETE CASCADE
) WITHOUT ROWID;

CREATE INDEX idx_conversation_skill_invocations_slug
    ON conversation_skill_invocations (skill_slug, session_id, turn_index);

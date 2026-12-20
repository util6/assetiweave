-- Migration: 20261221000001_conversation_three_tier_schema_convergence.sql
-- Issue #492 [T09]:
-- Converge `conversation_*` and symmetric `web_record_*` tables into the
-- 3-tier storage architecture (hot WITHOUT ROWID metadata, warm rowid QA blob,
-- cold rowid compressed process docs, slim WITHOUT ROWID part_index, and
-- content-addressed WITHOUT ROWID translations sidecar) with global 128-bit
-- deterministic binary `session_id BLOB(16)` primary keys.
--
-- Data backfill, Zstd compression, `chatgpt-web-export` normalization, legacy
-- table cleanup, FK checks, and VACUUM execute in Rust immediately after this
-- migration (`store::conversations::three_tier::migration`).

ALTER TABLE conversation_sessions RENAME TO _legacy_v1_conversation_sessions;
ALTER TABLE conversation_turns RENAME TO _legacy_v1_conversation_turns;
ALTER TABLE conversation_parts RENAME TO _legacy_v1_conversation_parts;
ALTER TABLE web_record_sessions RENAME TO _legacy_v1_web_record_sessions;
ALTER TABLE web_record_turns RENAME TO _legacy_v1_web_record_turns;
ALTER TABLE web_record_parts RENAME TO _legacy_v1_web_record_parts;

DROP TABLE IF EXISTS conversation_triad_part_keys;

-- Only drop session indexes whose names collide with the new schema; keep
-- legacy turn/part indexes alive so Rust's chunked backfill stays indexed.
-- SQLite automatically drops them when `_legacy_v1_*` tables are dropped.
DROP INDEX IF EXISTS idx_conversation_sessions_adapter;
DROP INDEX IF EXISTS idx_conversation_sessions_source;
DROP INDEX IF EXISTS idx_web_record_sessions_adapter;
DROP INDEX IF EXISTS idx_web_record_sessions_source;

-- ============================================================================
-- Conversation family (6 tables)
-- ============================================================================

CREATE TABLE conversation_sessions (
    session_id            BLOB    PRIMARY KEY,
    id_hash_tail          BLOB    NOT NULL,
    parent_session_id     BLOB    REFERENCES conversation_sessions(session_id) ON DELETE SET NULL,
    source_id             TEXT    NOT NULL,
    adapter_id            TEXT    NOT NULL,
    external_id           TEXT    NOT NULL,
    title                 TEXT    NOT NULL,
    project_path          TEXT,
    started_at            TEXT,
    updated_at            TEXT,
    source_locator        TEXT,
    source_fingerprint    TEXT,
    missing               INTEGER NOT NULL DEFAULT 0,
    created_at            TEXT    NOT NULL,
    imported_at           TEXT    NOT NULL,
    execution_origin      TEXT    NOT NULL DEFAULT 'user',
    execution_purpose     TEXT,
    user_visible          INTEGER NOT NULL DEFAULT 1,
    last_cwd              TEXT,
    turn_count            INTEGER NOT NULL DEFAULT 0,
    qa_chars              INTEGER NOT NULL DEFAULT 0,
    detail_chars          INTEGER NOT NULL DEFAULT 0,
    latest_prompt_preview TEXT    NOT NULL DEFAULT '',
    UNIQUE (source_id, external_id)
) WITHOUT ROWID;

CREATE INDEX idx_conversation_sessions_list
    ON conversation_sessions (user_visible, missing, updated_at DESC);
CREATE INDEX idx_conversation_sessions_source
    ON conversation_sessions (source_id, missing);
CREATE INDEX idx_conversation_sessions_adapter
    ON conversation_sessions (adapter_id);
CREATE INDEX idx_conversation_sessions_parent
    ON conversation_sessions (parent_session_id)
    WHERE parent_session_id IS NOT NULL;

CREATE TABLE conversation_turns (
    session_id      BLOB    NOT NULL REFERENCES conversation_sessions(session_id) ON DELETE CASCADE,
    turn_index      INTEGER NOT NULL,
    id_key          BLOB    NOT NULL,
    parent_turn_idx INTEGER,
    prompt_kind     TEXT,
    prompt_tag      TEXT,
    turn_kind       TEXT,
    agent_role      TEXT,
    title           TEXT,
    started_at      TEXT    NOT NULL,
    ended_at        TEXT,
    imported_at     TEXT    NOT NULL,
    model           TEXT,
    usage_json      TEXT,
    qa_chars        INTEGER NOT NULL DEFAULT 0,
    detail_chars    INTEGER NOT NULL DEFAULT 0,
    cards_count     INTEGER NOT NULL DEFAULT 0,
    activity_flags  INTEGER NOT NULL DEFAULT 0,
    answer_part_idx INTEGER,
    content_hash    BLOB    NOT NULL,
    PRIMARY KEY (session_id, turn_index)
) WITHOUT ROWID;

CREATE INDEX idx_conversation_turns_id_key
    ON conversation_turns (id_key);
CREATE INDEX idx_conversation_turns_started_at
    ON conversation_turns (started_at)
    WHERE usage_json IS NOT NULL;

-- Warm and cold BLOB tables MUST remain normal rowid tables (never WITHOUT ROWID).
CREATE TABLE conversation_turn_qa (
    session_id BLOB    NOT NULL,
    turn_index INTEGER NOT NULL,
    codec      INTEGER NOT NULL DEFAULT 0,
    qa_blob    BLOB    NOT NULL,
    PRIMARY KEY (session_id, turn_index),
    FOREIGN KEY (session_id, turn_index) REFERENCES conversation_turns(session_id, turn_index) ON DELETE CASCADE
);

CREATE TABLE conversation_turn_docs (
    session_id BLOB    NOT NULL,
    turn_index INTEGER NOT NULL,
    schema_ver INTEGER NOT NULL DEFAULT 1,
    codec      INTEGER NOT NULL DEFAULT 0,
    doc_blob   BLOB    NOT NULL,
    PRIMARY KEY (session_id, turn_index),
    FOREIGN KEY (session_id, turn_index) REFERENCES conversation_turns(session_id, turn_index) ON DELETE CASCADE
);

CREATE TABLE conversation_part_index (
    id_key     BLOB    NOT NULL,
    session_id BLOB    NOT NULL,
    turn_index INTEGER NOT NULL,
    part_index INTEGER NOT NULL,
    PRIMARY KEY (id_key, session_id, turn_index, part_index),
    FOREIGN KEY (session_id, turn_index) REFERENCES conversation_turns(session_id, turn_index) ON DELETE CASCADE
) WITHOUT ROWID;

CREATE INDEX idx_conversation_part_index_turn
    ON conversation_part_index (session_id, turn_index);

CREATE TABLE conversation_translations (
    session_id      BLOB NOT NULL REFERENCES conversation_sessions(session_id) ON DELETE CASCADE,
    content_hash    BLOB NOT NULL,
    translated_text TEXT NOT NULL,
    updated_at      TEXT NOT NULL,
    PRIMARY KEY (session_id, content_hash)
) WITHOUT ROWID;

-- ============================================================================
-- Web record family (6 symmetric tables)
-- ============================================================================

CREATE TABLE web_record_sessions (
    session_id            BLOB    PRIMARY KEY,
    id_hash_tail          BLOB    NOT NULL,
    source_id             TEXT    NOT NULL,
    adapter_id            TEXT    NOT NULL,
    external_id           TEXT    NOT NULL,
    title                 TEXT    NOT NULL,
    started_at            TEXT,
    updated_at            TEXT,
    source_locator        TEXT,
    source_fingerprint    TEXT,
    missing               INTEGER NOT NULL DEFAULT 0,
    created_at            TEXT    NOT NULL,
    imported_at           TEXT    NOT NULL,
    turn_count            INTEGER NOT NULL DEFAULT 0,
    qa_chars              INTEGER NOT NULL DEFAULT 0,
    detail_chars          INTEGER NOT NULL DEFAULT 0,
    latest_prompt_preview TEXT    NOT NULL DEFAULT '',
    UNIQUE (source_id, external_id)
) WITHOUT ROWID;

CREATE INDEX idx_web_record_sessions_adapter
    ON web_record_sessions (adapter_id);
CREATE INDEX idx_web_record_sessions_source
    ON web_record_sessions (source_id, missing);

CREATE TABLE web_record_turns (
    session_id      BLOB    NOT NULL REFERENCES web_record_sessions(session_id) ON DELETE CASCADE,
    turn_index      INTEGER NOT NULL,
    id_key          BLOB    NOT NULL,
    parent_turn_idx INTEGER,
    prompt_kind     TEXT,
    prompt_tag      TEXT,
    turn_kind       TEXT,
    agent_role      TEXT,
    title           TEXT,
    started_at      TEXT    NOT NULL,
    ended_at        TEXT,
    imported_at     TEXT    NOT NULL,
    model           TEXT,
    qa_chars        INTEGER NOT NULL DEFAULT 0,
    detail_chars    INTEGER NOT NULL DEFAULT 0,
    cards_count     INTEGER NOT NULL DEFAULT 0,
    activity_flags  INTEGER NOT NULL DEFAULT 0,
    answer_part_idx INTEGER,
    content_hash    BLOB    NOT NULL,
    PRIMARY KEY (session_id, turn_index)
) WITHOUT ROWID;

CREATE INDEX idx_web_record_turns_id_key
    ON web_record_turns (id_key);

CREATE TABLE web_record_turn_qa (
    session_id BLOB    NOT NULL,
    turn_index INTEGER NOT NULL,
    codec      INTEGER NOT NULL DEFAULT 0,
    qa_blob    BLOB    NOT NULL,
    PRIMARY KEY (session_id, turn_index),
    FOREIGN KEY (session_id, turn_index) REFERENCES web_record_turns(session_id, turn_index) ON DELETE CASCADE
);

CREATE TABLE web_record_turn_docs (
    session_id BLOB    NOT NULL,
    turn_index INTEGER NOT NULL,
    schema_ver INTEGER NOT NULL DEFAULT 1,
    codec      INTEGER NOT NULL DEFAULT 0,
    doc_blob   BLOB    NOT NULL,
    PRIMARY KEY (session_id, turn_index),
    FOREIGN KEY (session_id, turn_index) REFERENCES web_record_turns(session_id, turn_index) ON DELETE CASCADE
);

CREATE TABLE web_record_part_index (
    id_key     BLOB    NOT NULL,
    session_id BLOB    NOT NULL,
    turn_index INTEGER NOT NULL,
    part_index INTEGER NOT NULL,
    PRIMARY KEY (id_key, session_id, turn_index, part_index),
    FOREIGN KEY (session_id, turn_index) REFERENCES web_record_turns(session_id, turn_index) ON DELETE CASCADE
) WITHOUT ROWID;

CREATE INDEX idx_web_record_part_index_turn
    ON web_record_part_index (session_id, turn_index);

CREATE TABLE web_record_translations (
    session_id      BLOB NOT NULL REFERENCES web_record_sessions(session_id) ON DELETE CASCADE,
    content_hash    BLOB NOT NULL,
    translated_text TEXT NOT NULL,
    updated_at      TEXT NOT NULL,
    PRIMARY KEY (session_id, content_hash)
) WITHOUT ROWID;

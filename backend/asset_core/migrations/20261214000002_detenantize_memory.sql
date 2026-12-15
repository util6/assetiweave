-- Migration: 20261214000002_detenantize_memory.sql
-- Issue #435 (T02): De-tenantize memory domain tables (`memory_recall_sessions`, `memory_recall_turns`, `memory_usage_events`).
--
-- 1. Idempotent pre-migration guard: converge any non-active tenant rows in these 3 tables
--    to the single active tenant before dropping `tenant_id` so UNIQUE/PRIMARY KEY constraints
--    never collide. On standard single-tenant databases ('default'), these DELETEs match 0 rows.
-- 2. Rebuild each of the 3 tables without `tenant_id`, without FKs to `tenants`, and with
--    tenantless primary keys, unique constraints, and indexes.

-- ============================================================================
-- Step 1: Pre-migration single-source active-tenant convergence guard
-- ============================================================================

DELETE FROM memory_recall_turns
WHERE tenant_id != COALESCE(
    (SELECT active_tenant_id FROM tenant_state ORDER BY updated_at DESC LIMIT 1),
    (SELECT id FROM tenants ORDER BY CASE WHEN id = 'default' THEN 0 ELSE 1 END, rowid LIMIT 1),
    'default'
);

DELETE FROM memory_recall_sessions
WHERE tenant_id != COALESCE(
    (SELECT active_tenant_id FROM tenant_state ORDER BY updated_at DESC LIMIT 1),
    (SELECT id FROM tenants ORDER BY CASE WHEN id = 'default' THEN 0 ELSE 1 END, rowid LIMIT 1),
    'default'
);

DELETE FROM memory_usage_events
WHERE tenant_id != COALESCE(
    (SELECT active_tenant_id FROM tenant_state ORDER BY updated_at DESC LIMIT 1),
    (SELECT id FROM tenants ORDER BY CASE WHEN id = 'default' THEN 0 ELSE 1 END, rowid LIMIT 1),
    'default'
);

-- ============================================================================
-- Step 2: Rebuild memory tables without `tenant_id`
-- ============================================================================

-- 1. memory_recall_sessions
CREATE TABLE memory_recall_sessions_new (
    id TEXT NOT NULL PRIMARY KEY,
    status TEXT NOT NULL CHECK (status IN ('active', 'completed', 'failed', 'cancelled', 'resume_unavailable')),
    scope_json TEXT NOT NULL CHECK (json_valid(scope_json) AND json_type(scope_json) = 'object'),
    execution_context_key TEXT NOT NULL UNIQUE,
    agent_id TEXT NOT NULL,
    model TEXT,
    turn_count INTEGER NOT NULL DEFAULT 0 CHECK (turn_count >= 0),
    active_turn_id TEXT,
    last_error TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

INSERT INTO memory_recall_sessions_new (
    id, status, scope_json, execution_context_key, agent_id, model,
    turn_count, active_turn_id, last_error, created_at, updated_at
)
SELECT
    id, status, scope_json, execution_context_key, agent_id, model,
    turn_count, active_turn_id, last_error, created_at, updated_at
FROM memory_recall_sessions;

-- 2. memory_recall_turns (references memory_recall_sessions)
CREATE TABLE memory_recall_turns_new (
    id TEXT NOT NULL PRIMARY KEY,
    session_id TEXT NOT NULL,
    sequence INTEGER NOT NULL CHECK (sequence >= 0),
    conversation_session_id TEXT NOT NULL,
    conversation_turn_id TEXT NOT NULL,
    status TEXT NOT NULL CHECK (status IN ('queued', 'running', 'completed', 'failed', 'cancelled', 'resume_unavailable')),
    structured_output_json TEXT CHECK (structured_output_json IS NULL OR json_valid(structured_output_json)),
    last_error TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    UNIQUE (session_id, sequence),
    UNIQUE (session_id, conversation_turn_id),
    FOREIGN KEY (session_id)
        REFERENCES memory_recall_sessions_new(id) ON DELETE CASCADE
);

INSERT INTO memory_recall_turns_new (
    id, session_id, sequence, conversation_session_id, conversation_turn_id,
    status, structured_output_json, last_error, created_at, updated_at
)
SELECT
    id, session_id, sequence, conversation_session_id, conversation_turn_id,
    status, structured_output_json, last_error, created_at, updated_at
FROM memory_recall_turns;

DROP TABLE memory_recall_turns;
DROP TABLE memory_recall_sessions;

ALTER TABLE memory_recall_sessions_new RENAME TO memory_recall_sessions;
ALTER TABLE memory_recall_turns_new RENAME TO memory_recall_turns;

CREATE INDEX idx_memory_recall_sessions_status
    ON memory_recall_sessions(status, updated_at DESC);

CREATE INDEX idx_memory_recall_turns_session
    ON memory_recall_turns(session_id, sequence ASC);

CREATE INDEX idx_memory_recall_turns_active
    ON memory_recall_turns(status, updated_at ASC);

-- 3. memory_usage_events
CREATE TABLE memory_usage_events_new (
    memory_kind TEXT NOT NULL,
    memory_id TEXT NOT NULL,
    use_kind TEXT NOT NULL,
    use_id TEXT NOT NULL,
    used_at TEXT NOT NULL,
    PRIMARY KEY (memory_kind, memory_id, use_kind, use_id)
);

INSERT INTO memory_usage_events_new (
    memory_kind, memory_id, use_kind, use_id, used_at
)
SELECT
    memory_kind, memory_id, use_kind, use_id, used_at
FROM memory_usage_events;

DROP TABLE memory_usage_events;
ALTER TABLE memory_usage_events_new RENAME TO memory_usage_events;

CREATE INDEX idx_memory_usage_events_recent
    ON memory_usage_events (memory_kind, memory_id, used_at DESC);

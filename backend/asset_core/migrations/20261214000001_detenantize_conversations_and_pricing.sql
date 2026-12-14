-- Migration: 20261214000001_detenantize_conversations_and_pricing.sql
-- Issue #434 (T01): De-tenantize conversation domain, web record domain, and local model pricing/binding tables.
--
-- 1. Idempotent pre-migration guard: converge any non-active tenant rows in these 16 tables
--    to the single active tenant before dropping `tenant_id` so UNIQUE/PRIMARY KEY constraints
--    never collide. On standard single-tenant databases ('default'), these DELETEs match 0 rows.
-- 2. Rebuild each of the 16 tables without `tenant_id`, without FKs to `tenants`, and with
--    tenantless primary keys, unique constraints, and indexes.

-- ============================================================================
-- Step 1: Pre-migration single-source active-tenant convergence guard
-- ============================================================================

DELETE FROM conversation_adapters
WHERE tenant_id != COALESCE(
    (SELECT active_tenant_id FROM tenant_state ORDER BY updated_at DESC LIMIT 1),
    (SELECT id FROM tenants ORDER BY CASE WHEN id = 'default' THEN 0 ELSE 1 END, rowid LIMIT 1),
    'default'
);

DELETE FROM conversation_cleanup_tombstones
WHERE tenant_id != COALESCE(
    (SELECT active_tenant_id FROM tenant_state ORDER BY updated_at DESC LIMIT 1),
    (SELECT id FROM tenants ORDER BY CASE WHEN id = 'default' THEN 0 ELSE 1 END, rowid LIMIT 1),
    'default'
);

DELETE FROM conversation_data_audit_issues
WHERE tenant_id != COALESCE(
    (SELECT active_tenant_id FROM tenant_state ORDER BY updated_at DESC LIMIT 1),
    (SELECT id FROM tenants ORDER BY CASE WHEN id = 'default' THEN 0 ELSE 1 END, rowid LIMIT 1),
    'default'
);

DELETE FROM conversation_parts
WHERE tenant_id != COALESCE(
    (SELECT active_tenant_id FROM tenant_state ORDER BY updated_at DESC LIMIT 1),
    (SELECT id FROM tenants ORDER BY CASE WHEN id = 'default' THEN 0 ELSE 1 END, rowid LIMIT 1),
    'default'
);

DELETE FROM conversation_payload_policy_state
WHERE tenant_id != COALESCE(
    (SELECT active_tenant_id FROM tenant_state ORDER BY updated_at DESC LIMIT 1),
    (SELECT id FROM tenants ORDER BY CASE WHEN id = 'default' THEN 0 ELSE 1 END, rowid LIMIT 1),
    'default'
);

DELETE FROM conversation_search_index_state
WHERE tenant_id != COALESCE(
    (SELECT active_tenant_id FROM tenant_state ORDER BY updated_at DESC LIMIT 1),
    (SELECT id FROM tenants ORDER BY CASE WHEN id = 'default' THEN 0 ELSE 1 END, rowid LIMIT 1),
    'default'
);

DELETE FROM conversation_sessions
WHERE tenant_id != COALESCE(
    (SELECT active_tenant_id FROM tenant_state ORDER BY updated_at DESC LIMIT 1),
    (SELECT id FROM tenants ORDER BY CASE WHEN id = 'default' THEN 0 ELSE 1 END, rowid LIMIT 1),
    'default'
);

DELETE FROM conversation_streams
WHERE tenant_id != COALESCE(
    (SELECT active_tenant_id FROM tenant_state ORDER BY updated_at DESC LIMIT 1),
    (SELECT id FROM tenants ORDER BY CASE WHEN id = 'default' THEN 0 ELSE 1 END, rowid LIMIT 1),
    'default'
);

DELETE FROM conversation_sync_cursors
WHERE tenant_id != COALESCE(
    (SELECT active_tenant_id FROM tenant_state ORDER BY updated_at DESC LIMIT 1),
    (SELECT id FROM tenants ORDER BY CASE WHEN id = 'default' THEN 0 ELSE 1 END, rowid LIMIT 1),
    'default'
);

DELETE FROM conversation_turns
WHERE tenant_id != COALESCE(
    (SELECT active_tenant_id FROM tenant_state ORDER BY updated_at DESC LIMIT 1),
    (SELECT id FROM tenants ORDER BY CASE WHEN id = 'default' THEN 0 ELSE 1 END, rowid LIMIT 1),
    'default'
);

DELETE FROM local_model_bindings
WHERE tenant_id != COALESCE(
    (SELECT active_tenant_id FROM tenant_state ORDER BY updated_at DESC LIMIT 1),
    (SELECT id FROM tenants ORDER BY CASE WHEN id = 'default' THEN 0 ELSE 1 END, rowid LIMIT 1),
    'default'
);

DELETE FROM local_model_pricing
WHERE tenant_id != COALESCE(
    (SELECT active_tenant_id FROM tenant_state ORDER BY updated_at DESC LIMIT 1),
    (SELECT id FROM tenants ORDER BY CASE WHEN id = 'default' THEN 0 ELSE 1 END, rowid LIMIT 1),
    'default'
);

DELETE FROM model_pricing_metadata
WHERE tenant_id != COALESCE(
    (SELECT active_tenant_id FROM tenant_state ORDER BY updated_at DESC LIMIT 1),
    (SELECT id FROM tenants ORDER BY CASE WHEN id = 'default' THEN 0 ELSE 1 END, rowid LIMIT 1),
    'default'
);

DELETE FROM web_record_parts
WHERE tenant_id != COALESCE(
    (SELECT active_tenant_id FROM tenant_state ORDER BY updated_at DESC LIMIT 1),
    (SELECT id FROM tenants ORDER BY CASE WHEN id = 'default' THEN 0 ELSE 1 END, rowid LIMIT 1),
    'default'
);

DELETE FROM web_record_sessions
WHERE tenant_id != COALESCE(
    (SELECT active_tenant_id FROM tenant_state ORDER BY updated_at DESC LIMIT 1),
    (SELECT id FROM tenants ORDER BY CASE WHEN id = 'default' THEN 0 ELSE 1 END, rowid LIMIT 1),
    'default'
);

DELETE FROM web_record_turns
WHERE tenant_id != COALESCE(
    (SELECT active_tenant_id FROM tenant_state ORDER BY updated_at DESC LIMIT 1),
    (SELECT id FROM tenants ORDER BY CASE WHEN id = 'default' THEN 0 ELSE 1 END, rowid LIMIT 1),
    'default'
);

-- ============================================================================
-- Step 2: Rebuild tables without tenant_id and recreate indexes
-- ============================================================================

-- 1. conversation_adapters
CREATE TABLE conversation_adapters_new (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    kind TEXT NOT NULL,
    version TEXT NOT NULL,
    enabled INTEGER NOT NULL,
    manifest_path TEXT,
    executable_path TEXT,
    content_hash TEXT,
    trusted_hash TEXT,
    trust_state TEXT NOT NULL,
    protocol_version INTEGER,
    capabilities TEXT NOT NULL,
    input_kinds TEXT NOT NULL,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    card_contract_version INTEGER,
    card_kinds_json TEXT NOT NULL DEFAULT '[]',
    projection_version INTEGER,
    app_kind TEXT
);

INSERT INTO conversation_adapters_new (
    id, name, kind, version, enabled, manifest_path, executable_path,
    content_hash, trusted_hash, trust_state, protocol_version, capabilities,
    input_kinds, created_at, updated_at, card_contract_version,
    card_kinds_json, projection_version, app_kind
)
SELECT
    id, name, kind, version, enabled, manifest_path, executable_path,
    content_hash, trusted_hash, trust_state, protocol_version, capabilities,
    input_kinds, created_at, updated_at, card_contract_version,
    card_kinds_json, projection_version, app_kind
FROM conversation_adapters;

DROP TABLE conversation_adapters;
ALTER TABLE conversation_adapters_new RENAME TO conversation_adapters;
CREATE INDEX idx_conversation_adapters_order
    ON conversation_adapters(kind, name);

-- 2. conversation_cleanup_tombstones
CREATE TABLE conversation_cleanup_tombstones_new (
    source_id TEXT NOT NULL,
    external_id TEXT NOT NULL,
    session_id TEXT NOT NULL,
    category TEXT,
    reason TEXT,
    cleaned_at TEXT NOT NULL,
    PRIMARY KEY (source_id, external_id)
);

INSERT INTO conversation_cleanup_tombstones_new (
    source_id, external_id, session_id, category, reason, cleaned_at
)
SELECT
    source_id, external_id, session_id, category, reason, cleaned_at
FROM conversation_cleanup_tombstones;

DROP TABLE conversation_cleanup_tombstones;
ALTER TABLE conversation_cleanup_tombstones_new RENAME TO conversation_cleanup_tombstones;
CREATE INDEX idx_conversation_cleanup_tombstones_cleaned
    ON conversation_cleanup_tombstones (cleaned_at);

-- 3. conversation_data_audit_issues
CREATE TABLE conversation_data_audit_issues_new (
    id TEXT PRIMARY KEY,
    category TEXT NOT NULL,
    fingerprint TEXT NOT NULL,
    severity TEXT NOT NULL CHECK (severity IN ('warning', 'error')),
    auto_repairable INTEGER NOT NULL DEFAULT 0 CHECK (auto_repairable IN (0, 1)),
    status TEXT NOT NULL DEFAULT 'open' CHECK (status IN ('open', 'resolved', 'ignored')),
    affected_count INTEGER NOT NULL DEFAULT 0 CHECK (affected_count >= 0),
    sample_ids_json TEXT NOT NULL DEFAULT '[]',
    details_json TEXT NOT NULL DEFAULT '{}',
    first_seen_at TEXT NOT NULL,
    last_seen_at TEXT NOT NULL,
    resolved_at TEXT,
    UNIQUE (fingerprint, status)
);

INSERT INTO conversation_data_audit_issues_new (
    id, category, fingerprint, severity, auto_repairable, status,
    affected_count, sample_ids_json, details_json, first_seen_at,
    last_seen_at, resolved_at
)
SELECT
    id, category, fingerprint, severity, auto_repairable, status,
    affected_count, sample_ids_json, details_json, first_seen_at,
    last_seen_at, resolved_at
FROM conversation_data_audit_issues;

DROP TABLE conversation_data_audit_issues;
ALTER TABLE conversation_data_audit_issues_new RENAME TO conversation_data_audit_issues;
CREATE INDEX idx_conversation_data_audit_issues_status
    ON conversation_data_audit_issues (status, category);

-- 4. conversation_parts
CREATE TABLE conversation_parts_new (
    turn_id         TEXT NOT NULL,
    part_index      INTEGER NOT NULL,
    id_key          BLOB NOT NULL,
    kind            TEXT NOT NULL,
    content         TEXT,
    attrs_json      TEXT,
    translated_text TEXT,
    UNIQUE (turn_id, part_index)
);

INSERT INTO conversation_parts_new (
    turn_id, part_index, id_key, kind, content, attrs_json, translated_text
)
SELECT
    turn_id, part_index, id_key, kind, content, attrs_json, translated_text
FROM conversation_parts;

DROP TABLE conversation_parts;
ALTER TABLE conversation_parts_new RENAME TO conversation_parts;
CREATE INDEX idx_conversation_parts_id_key
    ON conversation_parts (id_key);

-- 5. conversation_payload_policy_state
CREATE TABLE conversation_payload_policy_state_new (
    id INTEGER PRIMARY KEY DEFAULT 1 CHECK (id = 1),
    applied_version INTEGER NOT NULL,
    updated_at TEXT NOT NULL
);

INSERT INTO conversation_payload_policy_state_new (
    id, applied_version, updated_at
)
SELECT
    1, applied_version, updated_at
FROM conversation_payload_policy_state
LIMIT 1;

DROP TABLE conversation_payload_policy_state;
ALTER TABLE conversation_payload_policy_state_new RENAME TO conversation_payload_policy_state;

-- 6. conversation_search_index_state
CREATE TABLE conversation_search_index_state_new (
    id INTEGER PRIMARY KEY DEFAULT 1 CHECK (id = 1),
    index_instance_id TEXT NOT NULL,
    schema_version INTEGER NOT NULL,
    tokenizer_version TEXT NOT NULL,
    source_revision INTEGER NOT NULL DEFAULT 0,
    indexed_revision INTEGER,
    active_generation TEXT,
    health TEXT NOT NULL DEFAULT 'missing'
        CHECK (health IN ('missing', 'ready', 'stale', 'failed', 'disabled')),
    document_count INTEGER NOT NULL DEFAULT 0,
    size_bytes INTEGER NOT NULL DEFAULT 0,
    last_built_at TEXT,
    last_error TEXT,
    lease_owner TEXT,
    lease_expires_at TEXT,
    updated_at TEXT NOT NULL,
    corpus_policy_version INTEGER NOT NULL DEFAULT 0,
    active_size_bytes INTEGER NOT NULL DEFAULT 0,
    total_disk_bytes INTEGER NOT NULL DEFAULT 0,
    orphan_generation_count INTEGER NOT NULL DEFAULT 0
);

INSERT INTO conversation_search_index_state_new (
    id, index_instance_id, schema_version, tokenizer_version,
    source_revision, indexed_revision, active_generation, health,
    document_count, size_bytes, last_built_at, last_error, lease_owner,
    lease_expires_at, updated_at, corpus_policy_version, active_size_bytes,
    total_disk_bytes, orphan_generation_count
)
SELECT
    1, index_instance_id, schema_version, tokenizer_version,
    source_revision, indexed_revision, active_generation, health,
    document_count, size_bytes, last_built_at, last_error, lease_owner,
    lease_expires_at, updated_at, corpus_policy_version, active_size_bytes,
    total_disk_bytes, orphan_generation_count
FROM conversation_search_index_state
LIMIT 1;

DROP TABLE conversation_search_index_state;
ALTER TABLE conversation_search_index_state_new RENAME TO conversation_search_index_state;

-- 7. conversation_sessions
CREATE TABLE conversation_sessions_new (
    id TEXT PRIMARY KEY,
    source_id TEXT NOT NULL,
    adapter_id TEXT NOT NULL,
    external_id TEXT NOT NULL,
    title TEXT NOT NULL,
    project_path TEXT,
    started_at TEXT,
    updated_at TEXT,
    source_locator TEXT,
    source_fingerprint TEXT,
    missing INTEGER NOT NULL,
    created_at TEXT NOT NULL,
    imported_at TEXT NOT NULL,
    execution_origin TEXT NOT NULL DEFAULT 'user',
    execution_purpose TEXT,
    user_visible INTEGER NOT NULL DEFAULT 1,
    last_cwd TEXT,
    UNIQUE(source_id, external_id)
);

INSERT INTO conversation_sessions_new (
    id, source_id, adapter_id, external_id, title, project_path,
    started_at, updated_at, source_locator, source_fingerprint, missing,
    created_at, imported_at, execution_origin, execution_purpose,
    user_visible, last_cwd
)
SELECT
    id, source_id, adapter_id, external_id, title, project_path,
    started_at, updated_at, source_locator, source_fingerprint, missing,
    created_at, imported_at, execution_origin, execution_purpose,
    user_visible, last_cwd
FROM conversation_sessions;

DROP TABLE conversation_sessions;
ALTER TABLE conversation_sessions_new RENAME TO conversation_sessions;
CREATE INDEX idx_conversation_sessions_adapter
    ON conversation_sessions(adapter_id);
CREATE INDEX idx_conversation_sessions_source
    ON conversation_sessions(source_id, missing);
CREATE INDEX idx_conversation_sessions_visibility
    ON conversation_sessions(user_visible, execution_origin);

-- 8. conversation_streams
CREATE TABLE conversation_streams_new (
    id TEXT PRIMARY KEY,
    adapter_id TEXT NOT NULL,
    name TEXT NOT NULL,
    kind TEXT NOT NULL,
    location TEXT NOT NULL,
    config_json TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

INSERT INTO conversation_streams_new (
    id, adapter_id, name, kind, location, config_json, created_at, updated_at
)
SELECT
    id, adapter_id, name, kind, location, config_json, created_at, updated_at
FROM conversation_streams;

DROP TABLE conversation_streams;
ALTER TABLE conversation_streams_new RENAME TO conversation_streams;

-- 9. conversation_sync_cursors
CREATE TABLE conversation_sync_cursors_new (
    stream_key TEXT PRIMARY KEY,
    adapter_id TEXT NOT NULL,
    last_synced_at TEXT,
    last_sync_status TEXT,
    synced_adapter_hash TEXT,
    synced_card_contract_version INTEGER,
    synced_payload_policy_version INTEGER,
    synced_projection_version INTEGER,
    updated_at TEXT NOT NULL
);

INSERT INTO conversation_sync_cursors_new (
    stream_key, adapter_id, last_synced_at, last_sync_status,
    synced_adapter_hash, synced_card_contract_version,
    synced_payload_policy_version, synced_projection_version, updated_at
)
SELECT
    stream_key, adapter_id, last_synced_at, last_sync_status,
    synced_adapter_hash, synced_card_contract_version,
    synced_payload_policy_version, synced_projection_version, updated_at
FROM conversation_sync_cursors;

DROP TABLE conversation_sync_cursors;
ALTER TABLE conversation_sync_cursors_new RENAME TO conversation_sync_cursors;

-- 10. conversation_turns
CREATE TABLE conversation_turns_new (
    id              TEXT PRIMARY KEY,
    session_id      TEXT NOT NULL,
    turn_index      INTEGER NOT NULL,
    prompt          TEXT NOT NULL DEFAULT '',
    process         TEXT,
    response        TEXT,
    started_at      TEXT NOT NULL,
    ended_at        TEXT,
    model           TEXT,
    imported_at     TEXT NOT NULL,
    usage_json      TEXT,
    UNIQUE (session_id, turn_index)
);

INSERT INTO conversation_turns_new (
    id, session_id, turn_index, prompt, process, response,
    started_at, ended_at, model, imported_at, usage_json
)
SELECT
    id, session_id, turn_index, prompt, process, response,
    started_at, ended_at, model, imported_at, usage_json
FROM conversation_turns;

DROP TABLE conversation_turns;
ALTER TABLE conversation_turns_new RENAME TO conversation_turns;
CREATE INDEX idx_conversation_turns_session
    ON conversation_turns (session_id);
CREATE INDEX idx_conversation_turns_session_model
    ON conversation_turns (session_id, model)
    WHERE model IS NOT NULL AND TRIM(model) != '';
CREATE INDEX idx_conversation_turns_usage
    ON conversation_turns (started_at, session_id, model, usage_json)
    WHERE usage_json IS NOT NULL;

-- 11. local_model_bindings
CREATE TABLE local_model_bindings_new (
    raw_model_norm       TEXT PRIMARY KEY,
    raw_model            TEXT NOT NULL,
    provider             TEXT NOT NULL DEFAULT '',
    action               TEXT NOT NULL CHECK (action IN ('auto', 'rebind', 'ignore')),
    target_base_model_id TEXT,
    created_at           TEXT NOT NULL,
    updated_at           TEXT NOT NULL
);

INSERT INTO local_model_bindings_new (
    raw_model_norm, raw_model, provider, action,
    target_base_model_id, created_at, updated_at
)
SELECT
    raw_model_norm, raw_model, provider, action,
    target_base_model_id, created_at, updated_at
FROM local_model_bindings;

DROP TABLE local_model_bindings;
ALTER TABLE local_model_bindings_new RENAME TO local_model_bindings;

-- 12. local_model_pricing
CREATE TABLE local_model_pricing_new (
    base_model_id                     TEXT PRIMARY KEY,
    provider                          TEXT NOT NULL DEFAULT '',

    ref_source_channel                TEXT,
    ref_raw_currency                  TEXT,
    ref_raw_input_per_million         REAL,
    ref_raw_cache_read_per_million    REAL,
    ref_raw_cache_write_per_million   REAL,
    ref_raw_reasoning_per_million     REAL,
    ref_raw_output_per_million        REAL,
    ref_synced_at                     TEXT,

    price_locked                      INTEGER NOT NULL DEFAULT 0,
    override_currency                 TEXT,
    override_input_per_million        REAL,
    override_cache_read_per_million   REAL,
    override_cache_write_per_million  REAL,
    override_reasoning_per_million    REAL,
    override_output_per_million       REAL,

    created_at                        TEXT NOT NULL,
    updated_at                        TEXT NOT NULL,
    tag_ids_json                      TEXT
);

INSERT INTO local_model_pricing_new (
    base_model_id, provider,
    ref_source_channel, ref_raw_currency, ref_raw_input_per_million,
    ref_raw_cache_read_per_million, ref_raw_cache_write_per_million,
    ref_raw_reasoning_per_million, ref_raw_output_per_million, ref_synced_at,
    price_locked, override_currency, override_input_per_million,
    override_cache_read_per_million, override_cache_write_per_million,
    override_reasoning_per_million, override_output_per_million,
    created_at, updated_at, tag_ids_json
)
SELECT
    base_model_id, provider,
    ref_source_channel, ref_raw_currency, ref_raw_input_per_million,
    ref_raw_cache_read_per_million, ref_raw_cache_write_per_million,
    ref_raw_reasoning_per_million, ref_raw_output_per_million, ref_synced_at,
    price_locked, override_currency, override_input_per_million,
    override_cache_read_per_million, override_cache_write_per_million,
    override_reasoning_per_million, override_output_per_million,
    created_at, updated_at, tag_ids_json
FROM local_model_pricing;

DROP TABLE local_model_pricing;
ALTER TABLE local_model_pricing_new RENAME TO local_model_pricing;

-- 13. model_pricing_metadata
CREATE TABLE model_pricing_metadata_new (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

INSERT INTO model_pricing_metadata_new (key, value, updated_at)
SELECT key, value, updated_at FROM model_pricing_metadata;

DROP TABLE model_pricing_metadata;
ALTER TABLE model_pricing_metadata_new RENAME TO model_pricing_metadata;

-- 14. web_record_parts
CREATE TABLE web_record_parts_new (
    turn_id         TEXT NOT NULL,
    part_index      INTEGER NOT NULL,
    id_key          BLOB NOT NULL,
    kind            TEXT NOT NULL CHECK (kind IN ('answer', 'process')),
    content         TEXT NOT NULL DEFAULT '',
    translated_text TEXT,
    UNIQUE (turn_id, part_index)
);

INSERT INTO web_record_parts_new (
    turn_id, part_index, id_key, kind, content, translated_text
)
SELECT
    turn_id, part_index, id_key, kind, content, translated_text
FROM web_record_parts;

DROP TABLE web_record_parts;
ALTER TABLE web_record_parts_new RENAME TO web_record_parts;
CREATE INDEX idx_web_record_parts_id_key
    ON web_record_parts (id_key);

-- 15. web_record_sessions
CREATE TABLE web_record_sessions_new (
    id TEXT PRIMARY KEY,
    source_id TEXT NOT NULL,
    adapter_id TEXT NOT NULL,
    external_id TEXT NOT NULL,
    title TEXT NOT NULL,
    started_at TEXT,
    updated_at TEXT,
    source_locator TEXT,
    source_fingerprint TEXT,
    missing INTEGER NOT NULL,
    created_at TEXT NOT NULL,
    imported_at TEXT NOT NULL,
    UNIQUE(source_id, external_id)
);

INSERT INTO web_record_sessions_new (
    id, source_id, adapter_id, external_id, title,
    started_at, updated_at, source_locator, source_fingerprint,
    missing, created_at, imported_at
)
SELECT
    id, source_id, adapter_id, external_id, title,
    started_at, updated_at, source_locator, source_fingerprint,
    missing, created_at, imported_at
FROM web_record_sessions;

DROP TABLE web_record_sessions;
ALTER TABLE web_record_sessions_new RENAME TO web_record_sessions;
CREATE INDEX idx_web_record_sessions_adapter
    ON web_record_sessions(adapter_id);
CREATE INDEX idx_web_record_sessions_source
    ON web_record_sessions(source_id, missing);

-- 16. web_record_turns
CREATE TABLE web_record_turns_new (
    id              TEXT PRIMARY KEY,
    session_id      TEXT NOT NULL,
    turn_index      INTEGER NOT NULL,
    prompt          TEXT NOT NULL DEFAULT '',
    process         TEXT,
    response        TEXT,
    started_at      TEXT NOT NULL,
    ended_at        TEXT,
    model           TEXT,
    imported_at     TEXT NOT NULL,
    UNIQUE (session_id, turn_index)
);

INSERT INTO web_record_turns_new (
    id, session_id, turn_index, prompt, process, response,
    started_at, ended_at, model, imported_at
)
SELECT
    id, session_id, turn_index, prompt, process, response,
    started_at, ended_at, model, imported_at
FROM web_record_turns;

DROP TABLE web_record_turns;
ALTER TABLE web_record_turns_new RENAME TO web_record_turns;
CREATE INDEX idx_web_record_turns_session
    ON web_record_turns (session_id);
CREATE INDEX idx_web_record_turns_session_model
    ON web_record_turns (session_id, model)
    WHERE model IS NOT NULL AND TRIM(model) != '';

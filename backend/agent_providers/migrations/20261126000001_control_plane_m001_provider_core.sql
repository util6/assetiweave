-- M001: control-plane provider core (owned by `agent_providers`).
--
-- This database is physically isolated from the asset/conversation database
-- (`assetiweave.db`). Cross-database foreign keys are forbidden; all references
-- to asset-core entities are logical IDs resolved by the orchestration layer.
--
-- All directory and binary columns store ADR-0020 portable anchors.

CREATE TABLE provider_runtimes (
    driver_kind TEXT PRIMARY KEY NOT NULL,
    source TEXT NOT NULL CHECK (source IN ('system_path', 'managed')),
    binary_path TEXT,
    managed_dir TEXT,
    version TEXT,
    updated_at TEXT NOT NULL
);

CREATE TABLE provider_instances (
    instance_id TEXT PRIMARY KEY NOT NULL,
    driver_kind TEXT NOT NULL,
    display_name TEXT,
    enabled INTEGER NOT NULL DEFAULT 1 CHECK (enabled IN (0, 1)),
    storage_layout TEXT NOT NULL DEFAULT 't3_isolated'
        CHECK (storage_layout IN ('t3_isolated', 'native_primary')),
    auth_method TEXT,
    account_identifier TEXT,
    isolated_dir TEXT,
    shared_home_dir TEXT,
    binary_override_path TEXT,
    launch_args_json TEXT NOT NULL DEFAULT '[]',
    env_overrides_json TEXT NOT NULL DEFAULT '[]',
    default_model TEXT,
    credential_ref TEXT,
    accent_color TEXT,
    driver_config_json TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE INDEX provider_instances_driver_kind_idx
    ON provider_instances (driver_kind);

CREATE TABLE provider_status_cache (
    instance_id TEXT PRIMARY KEY NOT NULL
        REFERENCES provider_instances (instance_id) ON DELETE CASCADE,
    snapshot_json TEXT NOT NULL,
    state TEXT NOT NULL,
    auth_status TEXT NOT NULL,
    account_identifier TEXT,
    version TEXT,
    checked_at TEXT NOT NULL,
    error_code TEXT,
    error_message TEXT
);

CREATE INDEX provider_status_cache_state_idx
    ON provider_status_cache (state);

-- Supporting table for user-configured HTTP quota endpoints bound to an
-- instance. It is deliberately part of M001 because usage aggregation is a
-- first-class S05 capability even though only three tables are "core".
CREATE TABLE provider_quota_sources (
    instance_id TEXT PRIMARY KEY NOT NULL
        REFERENCES provider_instances (instance_id) ON DELETE CASCADE,
    endpoint TEXT NOT NULL,
    label TEXT NOT NULL DEFAULT '',
    updated_at TEXT NOT NULL
);

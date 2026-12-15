-- Migration: 20261214000003_detenantize_remaining_domains.sql
-- Issue #436 (T03): De-tenantize remaining business tables (catalog, mounts, accounts,
-- brand icons, teams, and domain event outbox/offsets).
--
-- 1. Idempotent pre-migration guard: converge any non-active tenant rows to the single
--    active tenant before dropping `tenant_id`.
-- 2. Rebuild each table without `tenant_id`, without FKs to `tenants`, and with
--    tenantless primary keys, unique constraints, foreign keys, and indexes.

-- ============================================================================
-- Step 1: Pre-migration single-source active-tenant convergence guard
-- ============================================================================

DELETE FROM web_sync_account_configs
WHERE tenant_id != COALESCE(
    (SELECT active_tenant_id FROM tenant_state ORDER BY updated_at DESC LIMIT 1),
    (SELECT id FROM tenants ORDER BY CASE WHEN id = 'default' THEN 0 ELSE 1 END, rowid LIMIT 1),
    'default'
);

DELETE FROM accounts
WHERE tenant_id != COALESCE(
    (SELECT active_tenant_id FROM tenant_state ORDER BY updated_at DESC LIMIT 1),
    (SELECT id FROM tenants ORDER BY CASE WHEN id = 'default' THEN 0 ELSE 1 END, rowid LIMIT 1),
    'default'
);

DELETE FROM team_tool_credentials
WHERE tenant_id != COALESCE(
    (SELECT active_tenant_id FROM tenant_state ORDER BY updated_at DESC LIMIT 1),
    (SELECT id FROM tenants ORDER BY CASE WHEN id = 'default' THEN 0 ELSE 1 END, rowid LIMIT 1),
    'default'
);

DELETE FROM team_task_claims
WHERE tenant_id != COALESCE(
    (SELECT active_tenant_id FROM tenant_state ORDER BY updated_at DESC LIMIT 1),
    (SELECT id FROM tenants ORDER BY CASE WHEN id = 'default' THEN 0 ELSE 1 END, rowid LIMIT 1),
    'default'
);

DELETE FROM team_mailbox_messages
WHERE tenant_id != COALESCE(
    (SELECT active_tenant_id FROM tenant_state ORDER BY updated_at DESC LIMIT 1),
    (SELECT id FROM tenants ORDER BY CASE WHEN id = 'default' THEN 0 ELSE 1 END, rowid LIMIT 1),
    'default'
);

DELETE FROM team_tasks
WHERE tenant_id != COALESCE(
    (SELECT active_tenant_id FROM tenant_state ORDER BY updated_at DESC LIMIT 1),
    (SELECT id FROM tenants ORDER BY CASE WHEN id = 'default' THEN 0 ELSE 1 END, rowid LIMIT 1),
    'default'
);

DELETE FROM team_runs
WHERE tenant_id != COALESCE(
    (SELECT active_tenant_id FROM tenant_state ORDER BY updated_at DESC LIMIT 1),
    (SELECT id FROM tenants ORDER BY CASE WHEN id = 'default' THEN 0 ELSE 1 END, rowid LIMIT 1),
    'default'
);

DELETE FROM team_members
WHERE tenant_id != COALESCE(
    (SELECT active_tenant_id FROM tenant_state ORDER BY updated_at DESC LIMIT 1),
    (SELECT id FROM tenants ORDER BY CASE WHEN id = 'default' THEN 0 ELSE 1 END, rowid LIMIT 1),
    'default'
);

DELETE FROM teams
WHERE tenant_id != COALESCE(
    (SELECT active_tenant_id FROM tenant_state ORDER BY updated_at DESC LIMIT 1),
    (SELECT id FROM tenants ORDER BY CASE WHEN id = 'default' THEN 0 ELSE 1 END, rowid LIMIT 1),
    'default'
);

DELETE FROM brand_icon_overrides
WHERE tenant_id != COALESCE(
    (SELECT active_tenant_id FROM tenant_state ORDER BY updated_at DESC LIMIT 1),
    (SELECT id FROM tenants ORDER BY CASE WHEN id = 'default' THEN 0 ELSE 1 END, rowid LIMIT 1),
    'default'
);

DELETE FROM brand_icon_migrations
WHERE tenant_id != COALESCE(
    (SELECT active_tenant_id FROM tenant_state ORDER BY updated_at DESC LIMIT 1),
    (SELECT id FROM tenants ORDER BY CASE WHEN id = 'default' THEN 0 ELSE 1 END, rowid LIMIT 1),
    'default'
);

DELETE FROM sources
WHERE tenant_id != COALESCE(
    (SELECT active_tenant_id FROM tenant_state ORDER BY updated_at DESC LIMIT 1),
    (SELECT id FROM tenants ORDER BY CASE WHEN id = 'default' THEN 0 ELSE 1 END, rowid LIMIT 1),
    'default'
);

DELETE FROM assets
WHERE tenant_id != COALESCE(
    (SELECT active_tenant_id FROM tenant_state ORDER BY updated_at DESC LIMIT 1),
    (SELECT id FROM tenants ORDER BY CASE WHEN id = 'default' THEN 0 ELSE 1 END, rowid LIMIT 1),
    'default'
);

DELETE FROM profiles
WHERE tenant_id != COALESCE(
    (SELECT active_tenant_id FROM tenant_state ORDER BY updated_at DESC LIMIT 1),
    (SELECT id FROM tenants ORDER BY CASE WHEN id = 'default' THEN 0 ELSE 1 END, rowid LIMIT 1),
    'default'
);

DELETE FROM navigation_state
WHERE tenant_id != COALESCE(
    (SELECT active_tenant_id FROM tenant_state ORDER BY updated_at DESC LIMIT 1),
    (SELECT id FROM tenants ORDER BY CASE WHEN id = 'default' THEN 0 ELSE 1 END, rowid LIMIT 1),
    'default'
);

DELETE FROM app_shortcut_items
WHERE tenant_id != COALESCE(
    (SELECT active_tenant_id FROM tenant_state ORDER BY updated_at DESC LIMIT 1),
    (SELECT id FROM tenants ORDER BY CASE WHEN id = 'default' THEN 0 ELSE 1 END, rowid LIMIT 1),
    'default'
);

DELETE FROM asset_mounts
WHERE tenant_id != COALESCE(
    (SELECT active_tenant_id FROM tenant_state ORDER BY updated_at DESC LIMIT 1),
    (SELECT id FROM tenants ORDER BY CASE WHEN id = 'default' THEN 0 ELSE 1 END, rowid LIMIT 1),
    'default'
);

DELETE FROM asset_groups
WHERE tenant_id != COALESCE(
    (SELECT active_tenant_id FROM tenant_state ORDER BY updated_at DESC LIMIT 1),
    (SELECT id FROM tenants ORDER BY CASE WHEN id = 'default' THEN 0 ELSE 1 END, rowid LIMIT 1),
    'default'
);

DELETE FROM asset_group_members
WHERE tenant_id != COALESCE(
    (SELECT active_tenant_id FROM tenant_state ORDER BY updated_at DESC LIMIT 1),
    (SELECT id FROM tenants ORDER BY CASE WHEN id = 'default' THEN 0 ELSE 1 END, rowid LIMIT 1),
    'default'
);

DELETE FROM skill_remote_sources
WHERE tenant_id != COALESCE(
    (SELECT active_tenant_id FROM tenant_state ORDER BY updated_at DESC LIMIT 1),
    (SELECT id FROM tenants ORDER BY CASE WHEN id = 'default' THEN 0 ELSE 1 END, rowid LIMIT 1),
    'default'
);

DELETE FROM domain_event_outbox
WHERE tenant_id != COALESCE(
    (SELECT active_tenant_id FROM tenant_state ORDER BY updated_at DESC LIMIT 1),
    (SELECT id FROM tenants ORDER BY CASE WHEN id = 'default' THEN 0 ELSE 1 END, rowid LIMIT 1),
    'default'
);

DELETE FROM domain_event_consumer_offsets
WHERE tenant_id != COALESCE(
    (SELECT active_tenant_id FROM tenant_state ORDER BY updated_at DESC LIMIT 1),
    (SELECT id FROM tenants ORDER BY CASE WHEN id = 'default' THEN 0 ELSE 1 END, rowid LIMIT 1),
    'default'
);

-- ============================================================================
-- Step 2: Rebuild catalog, mount, profile, and navigation tables
-- ============================================================================

-- 1. sources
CREATE TABLE sources_new (
    id TEXT NOT NULL PRIMARY KEY,
    name TEXT NOT NULL,
    kind TEXT NOT NULL,
    root_path TEXT NOT NULL,
    scanner_kind TEXT NOT NULL DEFAULT 'mixed',
    source_origin TEXT NOT NULL DEFAULT 'local_folder',
    repo_root TEXT,
    scan_root TEXT NOT NULL DEFAULT '',
    origin_app_kind TEXT,
    include_globs TEXT NOT NULL,
    exclude_globs TEXT NOT NULL,
    default_kind TEXT,
    enabled INTEGER NOT NULL,
    priority INTEGER NOT NULL,
    last_scanned_at TEXT,
    last_scan_status TEXT,
    origin_provider_id TEXT
);

INSERT INTO sources_new (
    id, name, kind, root_path, scanner_kind, source_origin, repo_root, scan_root,
    origin_app_kind, include_globs, exclude_globs, default_kind, enabled, priority,
    last_scanned_at, last_scan_status, origin_provider_id
)
SELECT
    id, name, kind, root_path, scanner_kind, source_origin, repo_root, scan_root,
    origin_app_kind, include_globs, exclude_globs, default_kind, enabled, priority,
    last_scanned_at, last_scan_status, origin_provider_id
FROM sources;

DROP TABLE sources;
ALTER TABLE sources_new RENAME TO sources;

CREATE INDEX idx_sources_order ON sources(priority, name);
CREATE INDEX idx_sources_scanner ON sources(scanner_kind);

-- 2. assets
CREATE TABLE assets_new (
    id TEXT NOT NULL PRIMARY KEY,
    source_id TEXT NOT NULL,
    name TEXT NOT NULL,
    kind TEXT NOT NULL,
    format TEXT NOT NULL,
    relative_path TEXT NOT NULL,
    stored_path TEXT NOT NULL,
    entry_file TEXT,
    description TEXT,
    content_hash TEXT,
    discovered_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    detector_id TEXT NOT NULL DEFAULT 'legacy.classifier',
    detector_version INTEGER NOT NULL DEFAULT 1
);

INSERT INTO assets_new (
    id, source_id, name, kind, format, relative_path, stored_path, entry_file,
    description, content_hash, discovered_at, updated_at, detector_id, detector_version
)
SELECT
    id, source_id, name, kind, format, relative_path, stored_path, entry_file,
    description, content_hash, discovered_at, updated_at, detector_id, detector_version
FROM assets;

DROP TABLE assets;
ALTER TABLE assets_new RENAME TO assets;

CREATE INDEX idx_assets_kind ON assets(kind, name);
CREATE INDEX idx_assets_source ON assets(source_id);

-- 3. profiles
CREATE TABLE profiles_new (
    id TEXT NOT NULL PRIMARY KEY,
    payload TEXT NOT NULL
);

INSERT INTO profiles_new (id, payload)
SELECT id, payload FROM profiles;

DROP TABLE profiles;
ALTER TABLE profiles_new RENAME TO profiles;

-- 5. navigation_state
CREATE TABLE navigation_state_new (
    id TEXT NOT NULL PRIMARY KEY,
    active_rail_id TEXT NOT NULL,
    active_header_tab_id TEXT NOT NULL,
    active_sub_nav_id TEXT NOT NULL
);

INSERT INTO navigation_state_new (
    id, active_rail_id, active_header_tab_id, active_sub_nav_id
)
SELECT id, active_rail_id, active_header_tab_id, active_sub_nav_id
FROM navigation_state;

DROP TABLE navigation_state;
ALTER TABLE navigation_state_new RENAME TO navigation_state;

-- 6. app_shortcut_items
CREATE TABLE app_shortcut_items_new (
    profile_id TEXT NOT NULL PRIMARY KEY,
    display_icon TEXT NOT NULL,
    icon_svg TEXT,
    accent_color TEXT NOT NULL,
    enabled INTEGER NOT NULL,
    sort_order INTEGER NOT NULL
);

INSERT INTO app_shortcut_items_new (
    profile_id, display_icon, icon_svg, accent_color, enabled, sort_order
)
SELECT profile_id, display_icon, icon_svg, accent_color, enabled, sort_order
FROM app_shortcut_items;

DROP TABLE app_shortcut_items;
ALTER TABLE app_shortcut_items_new RENAME TO app_shortcut_items;

-- 7. asset_mounts
CREATE TABLE asset_mounts_new (
    asset_id TEXT NOT NULL,
    profile_id TEXT NOT NULL,
    enabled INTEGER NOT NULL,
    strategy TEXT NOT NULL,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    PRIMARY KEY (asset_id, profile_id)
);

INSERT INTO asset_mounts_new (
    asset_id, profile_id, enabled, strategy, created_at, updated_at
)
SELECT asset_id, profile_id, enabled, strategy, created_at, updated_at
FROM asset_mounts;

DROP TABLE asset_mounts;
ALTER TABLE asset_mounts_new RENAME TO asset_mounts;

CREATE INDEX idx_asset_mounts_profile ON asset_mounts(profile_id);

-- 9. asset_groups
CREATE TABLE asset_groups_new (
    id TEXT NOT NULL PRIMARY KEY,
    name TEXT NOT NULL,
    description TEXT,
    color TEXT NOT NULL,
    asset_kind TEXT NOT NULL,
    display_icon TEXT,
    icon_svg TEXT,
    enabled INTEGER NOT NULL,
    sort_order INTEGER NOT NULL,
    rules_payload TEXT NOT NULL,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

INSERT INTO asset_groups_new (
    id, name, description, color, asset_kind, display_icon, icon_svg, enabled,
    sort_order, rules_payload, created_at, updated_at
)
SELECT
    id, name, description, color, asset_kind, display_icon, icon_svg, enabled,
    sort_order, rules_payload, created_at, updated_at
FROM asset_groups;

DROP TABLE asset_groups;
ALTER TABLE asset_groups_new RENAME TO asset_groups;

CREATE INDEX idx_asset_groups_kind ON asset_groups(asset_kind, sort_order, name);

-- 10. asset_group_members
CREATE TABLE asset_group_members_new (
    group_id TEXT NOT NULL,
    asset_id TEXT NOT NULL,
    created_at TEXT NOT NULL,
    PRIMARY KEY (group_id, asset_id)
);

INSERT INTO asset_group_members_new (group_id, asset_id, created_at)
SELECT group_id, asset_id, created_at FROM asset_group_members;

DROP TABLE asset_group_members;
ALTER TABLE asset_group_members_new RENAME TO asset_group_members;

CREATE INDEX idx_asset_group_members_asset ON asset_group_members(asset_id);

-- 11. skill_remote_sources
CREATE TABLE skill_remote_sources_new (
    asset_id TEXT NOT NULL PRIMARY KEY,
    provider TEXT NOT NULL,
    source_url TEXT NOT NULL,
    repo_url TEXT NOT NULL,
    branch TEXT NOT NULL,
    path TEXT,
    acquired_at TEXT NOT NULL,
    acquired_tree_sha TEXT,
    local_content_hash TEXT,
    last_checked_at TEXT,
    latest_tree_sha TEXT,
    status TEXT NOT NULL,
    message TEXT
);

INSERT INTO skill_remote_sources_new (
    asset_id, provider, source_url, repo_url, branch, path, acquired_at,
    acquired_tree_sha, local_content_hash, last_checked_at, latest_tree_sha, status, message
)
SELECT
    asset_id, provider, source_url, repo_url, branch, path, acquired_at,
    acquired_tree_sha, local_content_hash, last_checked_at, latest_tree_sha, status, message
FROM skill_remote_sources;

DROP TABLE skill_remote_sources;
ALTER TABLE skill_remote_sources_new RENAME TO skill_remote_sources;

-- ============================================================================
-- Step 3: Rebuild accounts and brand icon tables
-- ============================================================================

-- 12. accounts & 13. web_sync_account_configs
CREATE TABLE accounts_new (
    id TEXT NOT NULL PRIMARY KEY,
    domain TEXT NOT NULL,
    provider TEXT NOT NULL,
    auth_type TEXT NOT NULL,
    display_name TEXT NOT NULL,
    account_identifier TEXT,
    avatar_url TEXT,
    status TEXT NOT NULL,
    last_verified_at TEXT,
    expires_at TEXT,
    last_error_code TEXT,
    last_error_message TEXT,
    metadata_json TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

INSERT INTO accounts_new (
    id, domain, provider, auth_type, display_name, account_identifier, avatar_url,
    status, last_verified_at, expires_at, last_error_code, last_error_message,
    metadata_json, created_at, updated_at
)
SELECT
    id, domain, provider, auth_type, display_name, account_identifier, avatar_url,
    status, last_verified_at, expires_at, last_error_code, last_error_message,
    metadata_json, created_at, updated_at
FROM accounts;

CREATE TABLE web_sync_account_configs_new (
    account_id TEXT NOT NULL PRIMARY KEY,
    site_id TEXT NOT NULL,
    browser_engine TEXT,
    browser_binary_stored_path TEXT,
    profile_stored_path TEXT NOT NULL,
    source_id TEXT NOT NULL,
    keep_alive_enabled INTEGER NOT NULL DEFAULT 0,
    keep_alive_interval_hours INTEGER NOT NULL DEFAULT 24,
    last_synced_at TEXT,
    FOREIGN KEY (account_id) REFERENCES accounts_new(id) ON DELETE CASCADE
);

INSERT INTO web_sync_account_configs_new (
    account_id, site_id, browser_engine, browser_binary_stored_path,
    profile_stored_path, source_id, keep_alive_enabled, keep_alive_interval_hours, last_synced_at
)
SELECT
    account_id, site_id, browser_engine, browser_binary_stored_path,
    profile_stored_path, source_id, keep_alive_enabled, keep_alive_interval_hours, last_synced_at
FROM web_sync_account_configs;

DROP TABLE web_sync_account_configs;
DROP TABLE accounts;

ALTER TABLE accounts_new RENAME TO accounts;
ALTER TABLE web_sync_account_configs_new RENAME TO web_sync_account_configs;

CREATE INDEX idx_accounts_domain_provider ON accounts(domain, provider);
CREATE INDEX idx_accounts_status ON accounts(status);
CREATE UNIQUE INDEX idx_web_sync_account_configs_source ON web_sync_account_configs(source_id);
CREATE INDEX idx_web_sync_account_configs_site ON web_sync_account_configs(site_id);

-- 14. brand_icon_overrides
CREATE TABLE brand_icon_overrides_new (
    brand_key TEXT NOT NULL PRIMARY KEY,
    display_icon TEXT,
    svg_content TEXT,
    accent_color TEXT,
    updated_at TEXT NOT NULL
);

INSERT INTO brand_icon_overrides_new (
    brand_key, display_icon, svg_content, accent_color, updated_at
)
SELECT
    brand_key, display_icon, svg_content, accent_color, updated_at
FROM brand_icon_overrides;

DROP TABLE brand_icon_overrides;
ALTER TABLE brand_icon_overrides_new RENAME TO brand_icon_overrides;

-- 15. brand_icon_migrations
CREATE TABLE brand_icon_migrations_new (
    id TEXT NOT NULL PRIMARY KEY,
    migrated_at TEXT NOT NULL
);

INSERT INTO brand_icon_migrations_new (id, migrated_at)
SELECT 'default', migrated_at
FROM brand_icon_migrations
LIMIT 1;

DROP TABLE brand_icon_migrations;
ALTER TABLE brand_icon_migrations_new RENAME TO brand_icon_migrations;

-- ============================================================================
-- Step 4: Rebuild team tables and agent execution bindings
-- ============================================================================

-- 16. teams, 17. team_members, 19. team_runs, 20. team_tasks, 21. team_mailbox_messages
CREATE TABLE teams_new (
    id TEXT NOT NULL PRIMARY KEY,
    name TEXT NOT NULL,
    description TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

INSERT INTO teams_new (id, name, description, created_at, updated_at)
SELECT id, name, description, created_at, updated_at FROM teams;

CREATE TABLE team_members_new (
    team_id TEXT NOT NULL,
    id TEXT NOT NULL,
    role TEXT NOT NULL CHECK (role IN ('leader', 'teammate')),
    sort_order INTEGER NOT NULL,
    agent_id TEXT NOT NULL,
    model TEXT,
    execution_context_key TEXT NOT NULL UNIQUE,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    PRIMARY KEY (team_id, id),
    FOREIGN KEY (team_id) REFERENCES teams_new(id) ON DELETE CASCADE
);

INSERT INTO team_members_new (
    team_id, id, role, sort_order, agent_id, model, execution_context_key, created_at, updated_at
)
SELECT
    team_id, id, role, sort_order, agent_id, model, execution_context_key, created_at, updated_at
FROM team_members;

CREATE TABLE team_runs_new (
    id TEXT NOT NULL PRIMARY KEY,
    team_id TEXT NOT NULL,
    state TEXT NOT NULL CHECK (state IN ('drafting', 'awaiting_review', 'executing', 'terminal')),
    revision INTEGER NOT NULL DEFAULT 1,
    leader_member_id TEXT NOT NULL,
    roster_snapshot_json TEXT NOT NULL,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    finished_at TEXT,
    error_code TEXT,
    FOREIGN KEY (team_id) REFERENCES teams_new(id) ON DELETE CASCADE
);

INSERT INTO team_runs_new (
    id, team_id, state, revision, leader_member_id, roster_snapshot_json,
    created_at, updated_at, finished_at, error_code
)
SELECT
    id, team_id, state, revision, leader_member_id, roster_snapshot_json,
    created_at, updated_at, finished_at, error_code
FROM team_runs;

CREATE TABLE team_tasks_new (
    id TEXT NOT NULL PRIMARY KEY,
    run_id TEXT NOT NULL,
    team_id TEXT NOT NULL,
    title TEXT NOT NULL,
    description TEXT NOT NULL,
    sort_order INTEGER NOT NULL,
    recommended_member_id TEXT NOT NULL,
    owner_member_id TEXT,
    state TEXT NOT NULL CHECK (state IN ('draft', 'queued', 'running', 'succeeded', 'failed', 'canceled')),
    revision INTEGER NOT NULL DEFAULT 1,
    result TEXT,
    error_code TEXT,
    dispatch_key TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    FOREIGN KEY (run_id) REFERENCES team_runs_new(id) ON DELETE CASCADE
);

INSERT INTO team_tasks_new (
    id, run_id, team_id, title, description, sort_order, recommended_member_id,
    owner_member_id, state, revision, result, error_code, dispatch_key, created_at, updated_at
)
SELECT
    id, run_id, team_id, title, description, sort_order, recommended_member_id,
    owner_member_id, state, revision, result, error_code, dispatch_key, created_at, updated_at
FROM team_tasks;

CREATE TABLE team_mailbox_messages_new (
    id TEXT NOT NULL PRIMARY KEY,
    team_id TEXT NOT NULL,
    run_id TEXT NOT NULL,
    task_id TEXT,
    sender_member_id TEXT NOT NULL,
    recipient_member_id TEXT NOT NULL,
    message_type TEXT NOT NULL,
    body TEXT NOT NULL,
    idempotency_key TEXT NOT NULL UNIQUE,
    created_at TEXT NOT NULL,
    read_at TEXT,
    acked_at TEXT,
    FOREIGN KEY (run_id) REFERENCES team_runs_new(id) ON DELETE CASCADE
);

INSERT INTO team_mailbox_messages_new (
    id, team_id, run_id, task_id, sender_member_id, recipient_member_id,
    message_type, body, idempotency_key, created_at, read_at, acked_at
)
SELECT
    id, team_id, run_id, task_id, sender_member_id, recipient_member_id,
    message_type, body, idempotency_key, created_at, read_at, acked_at
FROM team_mailbox_messages;

DROP TABLE team_mailbox_messages;
DROP TABLE team_tasks;
DROP TABLE team_runs;
DROP TABLE team_members;
DROP TABLE teams;

ALTER TABLE teams_new RENAME TO teams;
ALTER TABLE team_members_new RENAME TO team_members;
ALTER TABLE team_runs_new RENAME TO team_runs;
ALTER TABLE team_tasks_new RENAME TO team_tasks;
ALTER TABLE team_mailbox_messages_new RENAME TO team_mailbox_messages;

CREATE INDEX idx_teams_created ON teams(created_at DESC);
CREATE INDEX idx_team_members_team_order ON team_members(team_id, sort_order ASC);
CREATE INDEX idx_team_runs_active ON team_runs(team_id, state, updated_at DESC);
CREATE INDEX idx_team_tasks_run_order ON team_tasks(run_id, sort_order ASC, created_at ASC);
CREATE UNIQUE INDEX idx_team_tasks_dispatch ON team_tasks(dispatch_key) WHERE dispatch_key IS NOT NULL;
CREATE INDEX idx_team_mailbox_unread ON team_mailbox_messages(run_id, recipient_member_id, acked_at, created_at ASC);

-- 22. team_task_claims
CREATE TABLE team_task_claims_new (
    task_id TEXT NOT NULL PRIMARY KEY,
    dispatch_key TEXT NOT NULL UNIQUE,
    claimed_at TEXT NOT NULL
);

INSERT INTO team_task_claims_new (task_id, dispatch_key, claimed_at)
SELECT task_id, dispatch_key, claimed_at FROM team_task_claims;

DROP TABLE team_task_claims;
ALTER TABLE team_task_claims_new RENAME TO team_task_claims;

-- 23. team_tool_credentials
CREATE TABLE team_tool_credentials_new (
    credential_hash TEXT NOT NULL PRIMARY KEY,
    team_id TEXT NOT NULL,
    run_id TEXT NOT NULL,
    member_id TEXT NOT NULL,
    expires_at TEXT NOT NULL,
    created_at TEXT NOT NULL
);

INSERT INTO team_tool_credentials_new (
    credential_hash, team_id, run_id, member_id, expires_at, created_at
)
SELECT
    credential_hash, team_id, run_id, member_id, expires_at, created_at
FROM team_tool_credentials;

DROP TABLE team_tool_credentials;
ALTER TABLE team_tool_credentials_new RENAME TO team_tool_credentials;

CREATE INDEX idx_team_tool_credentials_expiry
    ON team_tool_credentials(team_id, run_id, member_id, expires_at);

-- ============================================================================
-- Step 5: Rebuild domain_event_outbox and domain_event_consumer_offsets
-- ============================================================================

-- 24. domain_event_outbox
CREATE TABLE domain_event_outbox_new (
    seq            INTEGER PRIMARY KEY AUTOINCREMENT,
    event_id       TEXT NOT NULL UNIQUE,
    event_type     TEXT NOT NULL,
    source_id      TEXT,
    revision_start INTEGER,
    revision_end   INTEGER,
    payload        TEXT NOT NULL,
    created_at     TEXT NOT NULL
);

INSERT INTO domain_event_outbox_new (
    seq, event_id, event_type, source_id, revision_start, revision_end, payload, created_at
)
SELECT
    seq, event_id, event_type, source_id, revision_start, revision_end, payload, created_at
FROM domain_event_outbox;

DROP TABLE domain_event_outbox;
ALTER TABLE domain_event_outbox_new RENAME TO domain_event_outbox;

CREATE INDEX idx_outbox_seq ON domain_event_outbox(seq);

-- 25. domain_event_consumer_offsets
CREATE TABLE domain_event_consumer_offsets_new (
    consumer_id TEXT NOT NULL PRIMARY KEY,
    last_seq INTEGER NOT NULL DEFAULT 0,
    updated_at TEXT NOT NULL
);

INSERT INTO domain_event_consumer_offsets_new (consumer_id, last_seq, updated_at)
SELECT consumer_id, last_seq, updated_at FROM domain_event_consumer_offsets;

DROP TABLE domain_event_consumer_offsets;
ALTER TABLE domain_event_consumer_offsets_new RENAME TO domain_event_consumer_offsets;

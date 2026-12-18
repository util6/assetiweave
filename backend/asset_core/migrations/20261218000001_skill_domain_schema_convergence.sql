-- Migration: 20261218000001_skill_domain_schema_convergence.sql
-- Issue #475 / #476 (T01, ADR-0028):
-- 1. Converge legacy catalog/mounting tables (sources, assets, profiles,
--    app_shortcut_items, asset_mounts, asset_groups, asset_group_members,
--    skill_remote_sources) into 7 strongly-typed `skill_*` tables with
--    `ON DELETE CASCADE` foreign keys.
-- 2. Unpack `profiles.payload` JSON into structured `skill_mount_targets`
--    columns and merge `app_shortcut_items` 1:1.
-- 3. Guard `assetiweave-library-skills` against OS temp-dir path pollution.
-- 4. Rename `state_revisions` domain `asset_sources` -> `skills`.

-- ============================================================================
-- Step 1: Create the 7 `skill_*` tables
-- ============================================================================

CREATE TABLE skill_sources (
    id                  TEXT NOT NULL PRIMARY KEY,
    name                TEXT NOT NULL,
    origin_type         TEXT NOT NULL CHECK (
                            origin_type IN ('git_repo', 'local_folder', 'library', 'system', 'app_import')
                        ),
    provider_id         TEXT,
    root_path           TEXT NOT NULL,
    repo_root           TEXT,
    scan_subpath        TEXT NOT NULL DEFAULT '',
    git_remote_url      TEXT,
    git_branch          TEXT,
    git_commit_sha      TEXT,
    git_last_fetched_at TEXT,
    git_sync_status     TEXT CHECK (
                            git_sync_status IS NULL OR git_sync_status IN (
                                'clean', 'dirty', 'ahead', 'behind', 'diverged', 'unreachable', 'missing_local'
                            )
                        ),
    include_globs_json  TEXT NOT NULL DEFAULT '["**/SKILL.md"]',
    exclude_globs_json  TEXT NOT NULL DEFAULT '["**/.git/**","**/node_modules/**","**/target/**","**/dist/**"]',
    enabled             INTEGER NOT NULL DEFAULT 1,
    priority            INTEGER NOT NULL DEFAULT 0,
    last_scanned_at     TEXT,
    last_scan_status    TEXT,
    created_at          TEXT NOT NULL,
    updated_at          TEXT NOT NULL
);

CREATE INDEX idx_skill_sources_order ON skill_sources(priority, name);
CREATE INDEX idx_skill_sources_origin ON skill_sources(origin_type, enabled);

CREATE TABLE skills (
    id              TEXT NOT NULL PRIMARY KEY,
    source_id       TEXT NOT NULL REFERENCES skill_sources(id) ON DELETE CASCADE,
    slug            TEXT NOT NULL,
    name            TEXT NOT NULL,
    relative_path   TEXT NOT NULL,
    stored_path     TEXT NOT NULL,
    entry_file      TEXT NOT NULL DEFAULT 'SKILL.md',
    description     TEXT,
    invocation_mode TEXT NOT NULL DEFAULT 'auto' CHECK (
                        invocation_mode IN ('auto', 'manual_only', 'model_only')
                    ),
    content_hash    TEXT,
    metadata_json   TEXT NOT NULL DEFAULT '{}',
    discovered_at   TEXT NOT NULL,
    updated_at      TEXT NOT NULL,
    UNIQUE (source_id, relative_path)
);

CREATE INDEX idx_skills_source ON skills(source_id);
CREATE INDEX idx_skills_slug ON skills(slug);

CREATE TABLE skill_upstreams (
    skill_id           TEXT NOT NULL PRIMARY KEY REFERENCES skills(id) ON DELETE CASCADE,
    provider           TEXT NOT NULL,
    source_url         TEXT NOT NULL,
    repo_url           TEXT NOT NULL,
    branch             TEXT NOT NULL,
    subpath            TEXT,
    acquired_at        TEXT NOT NULL,
    acquired_tree_sha  TEXT,
    local_content_hash TEXT,
    last_checked_at    TEXT,
    latest_tree_sha    TEXT,
    status             TEXT NOT NULL,
    message            TEXT
);

CREATE TABLE skill_mount_targets (
    id                    TEXT NOT NULL PRIMARY KEY,
    name                  TEXT NOT NULL,
    provider_id           TEXT NOT NULL,
    scope                 TEXT NOT NULL DEFAULT 'global' CHECK (scope IN ('global', 'workspace')),
    workspace_root        TEXT,
    strategy              TEXT NOT NULL CHECK (
                              strategy IN ('manifest_reference', 'symlink_to_source', 'copy_to_target')
                          ),
    target_dir            TEXT NOT NULL,
    manifest_path         TEXT,
    projection_path       TEXT,
    enabled               INTEGER NOT NULL DEFAULT 1,
    allow_remove          INTEGER NOT NULL DEFAULT 1,
    allow_overwrite       INTEGER NOT NULL DEFAULT 0,
    shortcut_enabled      INTEGER NOT NULL DEFAULT 0,
    shortcut_sort_order   INTEGER NOT NULL DEFAULT 9999,
    display_icon          TEXT NOT NULL DEFAULT '',
    icon_svg              TEXT,
    accent_color          TEXT NOT NULL DEFAULT '',
    last_reconciled_at    TEXT,
    last_reconcile_status TEXT,
    config_json           TEXT NOT NULL DEFAULT '{}',
    created_at            TEXT NOT NULL,
    updated_at            TEXT NOT NULL
);

CREATE INDEX idx_skill_mount_targets_provider ON skill_mount_targets(provider_id);
CREATE INDEX idx_skill_mount_targets_shortcut ON skill_mount_targets(shortcut_enabled, shortcut_sort_order);

CREATE TABLE skill_mounts (
    skill_id   TEXT NOT NULL REFERENCES skills(id) ON DELETE CASCADE,
    target_id  TEXT NOT NULL REFERENCES skill_mount_targets(id) ON DELETE CASCADE,
    enabled    INTEGER NOT NULL DEFAULT 1,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    PRIMARY KEY (skill_id, target_id)
);

CREATE INDEX idx_skill_mounts_target_enabled ON skill_mounts(target_id, enabled);

CREATE TABLE skill_groups (
    id           TEXT NOT NULL PRIMARY KEY,
    name         TEXT NOT NULL,
    description  TEXT,
    color        TEXT NOT NULL,
    display_icon TEXT,
    icon_svg     TEXT,
    enabled      INTEGER NOT NULL DEFAULT 1,
    sort_order   INTEGER NOT NULL DEFAULT 0,
    rules_json   TEXT NOT NULL DEFAULT '{}',
    created_at   TEXT NOT NULL,
    updated_at   TEXT NOT NULL
);

CREATE INDEX idx_skill_groups_order ON skill_groups(sort_order, name);

CREATE TABLE skill_group_members (
    group_id   TEXT NOT NULL REFERENCES skill_groups(id) ON DELETE CASCADE,
    skill_id   TEXT NOT NULL REFERENCES skills(id) ON DELETE CASCADE,
    created_at TEXT NOT NULL,
    PRIMARY KEY (group_id, skill_id)
);

CREATE INDEX idx_skill_group_members_skill ON skill_group_members(skill_id);

-- ============================================================================
-- Step 2: Lossless data migration in parent -> child order
-- ============================================================================

INSERT INTO skill_sources (
    id, name, origin_type, provider_id, root_path, repo_root, scan_subpath,
    git_remote_url, git_branch, git_commit_sha, git_last_fetched_at, git_sync_status,
    include_globs_json, exclude_globs_json, enabled, priority,
    last_scanned_at, last_scan_status, created_at, updated_at
)
SELECT
    id,
    name,
    CASE source_origin
        WHEN 'git_repo' THEN 'git_repo'
        WHEN 'assetiweave_library' THEN 'library'
        WHEN 'assetiweave_system' THEN 'system'
        WHEN 'app_target' THEN 'app_import'
        WHEN 'app_local' THEN 'app_import'
        ELSE 'local_folder'
    END,
    COALESCE(NULLIF(origin_provider_id, ''), NULLIF(origin_app_kind, '')),
    CASE
        WHEN (id = 'assetiweave-library-skills' OR source_origin = 'assetiweave_library')
             AND (
                 root_path LIKE '/var/folders/%'
                 OR root_path LIKE '/tmp/%'
                 OR root_path LIKE '/private/tmp/%'
                 OR root_path LIKE '%/AppData/Local/Temp/%'
                 OR root_path LIKE '%\AppData\Local\Temp\%'
             )
        THEN '~/.assetiweave/skills'
        ELSE root_path
    END,
    repo_root,
    COALESCE(scan_root, ''),
    NULL,
    NULL,
    NULL,
    NULL,
    NULL,
    COALESCE(NULLIF(include_globs, ''), '["**/SKILL.md"]'),
    COALESCE(NULLIF(exclude_globs, ''), '["**/.git/**","**/node_modules/**","**/target/**","**/dist/**"]'),
    enabled,
    priority,
    last_scanned_at,
    last_scan_status,
    COALESCE(NULLIF(last_scanned_at, ''), '1970-01-01T00:00:00Z'),
    COALESCE(NULLIF(last_scanned_at, ''), '1970-01-01T00:00:00Z')
FROM sources;

INSERT INTO skills (
    id, source_id, slug, name, relative_path, stored_path, entry_file,
    description, invocation_mode, content_hash, metadata_json, discovered_at, updated_at
)
SELECT
    id,
    source_id,
    name,
    name,
    relative_path,
    stored_path,
    COALESCE(NULLIF(entry_file, ''), 'SKILL.md'),
    description,
    'auto',
    content_hash,
    '{}',
    discovered_at,
    updated_at
FROM assets
WHERE kind = 'skill'
  AND source_id IN (SELECT id FROM skill_sources);

INSERT INTO skill_upstreams (
    skill_id, provider, source_url, repo_url, branch, subpath,
    acquired_at, acquired_tree_sha, local_content_hash,
    last_checked_at, latest_tree_sha, status, message
)
SELECT
    asset_id,
    provider,
    source_url,
    repo_url,
    branch,
    path,
    acquired_at,
    acquired_tree_sha,
    local_content_hash,
    last_checked_at,
    latest_tree_sha,
    status,
    message
FROM skill_remote_sources
WHERE asset_id IN (SELECT id FROM skills);

INSERT INTO skill_mount_targets (
    id, name, provider_id, scope, workspace_root, strategy,
    target_dir, manifest_path, projection_path,
    enabled, allow_remove, allow_overwrite,
    shortcut_enabled, shortcut_sort_order, display_icon, icon_svg, accent_color,
    last_reconciled_at, last_reconcile_status, config_json, created_at, updated_at
)
SELECT
    p.id,
    COALESCE(
        CASE WHEN json_valid(p.payload) THEN NULLIF(json_extract(p.payload, '$.name'), '') END,
        p.id
    ),
    COALESCE(
        CASE WHEN json_valid(p.payload) THEN NULLIF(json_extract(p.payload, '$.target_provider_id'), '') END,
        CASE WHEN json_valid(p.payload) THEN NULLIF(json_extract(p.payload, '$.app_kind'), '') END,
        p.id
    ),
    'global',
    NULL,
    CASE
        WHEN json_valid(p.payload) AND json_extract(p.payload, '$.deployment_strategy') IN ('copy_to_target', 'copy')
            THEN 'copy_to_target'
        WHEN json_valid(p.payload) AND json_extract(p.payload, '$.deployment_strategy') IN ('config_merge', 'manifest_reference')
            THEN 'manifest_reference'
        ELSE 'symlink_to_source'
    END,
    COALESCE(
        CASE WHEN json_valid(p.payload) THEN json_extract(p.payload, '$.target_paths[0]') END,
        ''
    ),
    NULL,
    NULL,
    CASE
        WHEN json_valid(p.payload) AND json_extract(p.payload, '$.enabled') = 0 THEN 0
        ELSE 1
    END,
    CASE
        WHEN json_valid(p.payload) AND json_extract(p.payload, '$.safety.allow_remove') = 0 THEN 0
        ELSE 1
    END,
    CASE
        WHEN json_valid(p.payload) AND json_extract(p.payload, '$.safety.allow_overwrite') = 1 THEN 1
        ELSE 0
    END,
    COALESCE(s.enabled, 0),
    COALESCE(s.sort_order, 9999),
    COALESCE(s.display_icon, ''),
    s.icon_svg,
    COALESCE(s.accent_color, ''),
    NULL,
    NULL,
    p.payload,
    '1970-01-01T00:00:00Z',
    '1970-01-01T00:00:00Z'
FROM profiles p
LEFT JOIN app_shortcut_items s ON s.profile_id = p.id;

INSERT INTO skill_mounts (skill_id, target_id, enabled, created_at, updated_at)
SELECT
    asset_id,
    profile_id,
    enabled,
    created_at,
    updated_at
FROM asset_mounts
WHERE asset_id IN (SELECT id FROM skills)
  AND profile_id IN (SELECT id FROM skill_mount_targets);

INSERT INTO skill_groups (
    id, name, description, color, display_icon, icon_svg,
    enabled, sort_order, rules_json, created_at, updated_at
)
SELECT
    id,
    name,
    description,
    color,
    display_icon,
    icon_svg,
    enabled,
    sort_order,
    rules_payload,
    created_at,
    updated_at
FROM asset_groups
WHERE asset_kind = 'skill';

INSERT INTO skill_group_members (group_id, skill_id, created_at)
SELECT
    group_id,
    asset_id,
    created_at
FROM asset_group_members
WHERE group_id IN (SELECT id FROM skill_groups)
  AND asset_id IN (SELECT id FROM skills);

-- ============================================================================
-- Step 3: Drop legacy tables in child -> parent order
-- ============================================================================

DROP TABLE skill_remote_sources;
DROP TABLE asset_group_members;
DROP TABLE asset_groups;
DROP TABLE asset_mounts;
DROP TABLE app_shortcut_items;
DROP TABLE profiles;
DROP TABLE assets;
DROP TABLE sources;

-- ============================================================================
-- Step 4: Rename `state_revisions` domain `asset_sources` -> `skills`
-- ============================================================================

INSERT INTO state_revisions (domain, revision, updated_at)
SELECT
    'skills',
    revision,
    COALESCE(NULLIF(updated_at, ''), '1970-01-01T00:00:00Z')
FROM state_revisions
WHERE domain = 'asset_sources'
ON CONFLICT(domain) DO UPDATE SET
    revision = MAX(state_revisions.revision, excluded.revision),
    updated_at = CASE
        WHEN excluded.revision >= state_revisions.revision THEN excluded.updated_at
        ELSE state_revisions.updated_at
    END;

DELETE FROM state_revisions WHERE domain = 'asset_sources';

INSERT OR IGNORE INTO state_revisions (domain, revision, updated_at)
VALUES ('skills', 0, '1970-01-01T00:00:00Z');

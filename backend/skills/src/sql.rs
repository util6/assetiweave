pub const LIST_SOURCES: &str = r#"
SELECT id, name, origin_type, provider_id, root_path, repo_root, scan_subpath,
       git_remote_url, git_branch, git_commit_sha, git_last_fetched_at, git_sync_status,
       include_globs_json, exclude_globs_json, enabled, priority,
       last_scanned_at, last_scan_status
FROM skill_sources
ORDER BY priority ASC, name ASC
"#;

pub const LIST_SKILL_SOURCES: &str = LIST_SOURCES;

pub const LOAD_SOURCE: &str = r#"
SELECT id, name, origin_type, provider_id, root_path, repo_root, scan_subpath,
       git_remote_url, git_branch, git_commit_sha, git_last_fetched_at, git_sync_status,
       include_globs_json, exclude_globs_json, enabled, priority,
       last_scanned_at, last_scan_status
FROM skill_sources
WHERE id = ?1
"#;

pub const LIST_ASSETS: &str = r#"
SELECT id, source_id, slug, name, relative_path, stored_path,
       entry_file, description, invocation_mode, content_hash, metadata_json,
       discovered_at, updated_at
FROM skills
ORDER BY name ASC
"#;

pub const LOAD_ASSET: &str = r#"
SELECT id, source_id, slug, name, relative_path, stored_path,
       entry_file, description, invocation_mode, content_hash, metadata_json,
       discovered_at, updated_at
FROM skills
WHERE id = ?1
"#;

pub const LIST_SKILL_IDS_BY_SOURCE: &str = "SELECT id FROM skills WHERE source_id = ?1";

pub const DELETE_SKILL_BY_ID: &str = "DELETE FROM skills WHERE id = ?1";

pub const UPSERT_SKILL: &str = r#"
INSERT INTO skills (
    id, source_id, slug, name, relative_path, stored_path,
    entry_file, description, invocation_mode, content_hash, metadata_json,
    discovered_at, updated_at
) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)
ON CONFLICT(id) DO UPDATE SET
    source_id = excluded.source_id,
    slug = excluded.slug,
    name = excluded.name,
    relative_path = excluded.relative_path,
    stored_path = excluded.stored_path,
    entry_file = excluded.entry_file,
    description = excluded.description,
    invocation_mode = excluded.invocation_mode,
    content_hash = excluded.content_hash,
    metadata_json = excluded.metadata_json,
    updated_at = excluded.updated_at
"#;

pub const LIST_PROFILES: &str = r#"
SELECT id, name, provider_id, scope, workspace_root, strategy, target_dir,
       manifest_path, projection_path, enabled, allow_remove, allow_overwrite,
       last_reconciled_at, last_reconcile_status, config_json
FROM skill_mount_targets
ORDER BY id ASC
"#;

pub const LOAD_PROFILE: &str = r#"
SELECT id, name, provider_id, scope, workspace_root, strategy, target_dir,
       manifest_path, projection_path, enabled, allow_remove, allow_overwrite,
       last_reconciled_at, last_reconcile_status, config_json
FROM skill_mount_targets
WHERE id = ?1
"#;

pub const LIST_ASSET_MOUNTS: &str = r#"
SELECT m.skill_id, m.target_id, m.enabled, t.strategy, m.created_at, m.updated_at
FROM skill_mounts m
JOIN skill_mount_targets t ON t.id = m.target_id
WHERE (?1 IS NULL OR m.skill_id = ?1)
ORDER BY m.skill_id ASC, m.target_id ASC
"#;

pub const LIST_ENABLED_ASSET_MOUNTS: &str = r#"
SELECT m.skill_id, m.target_id, m.enabled, t.strategy, m.created_at, m.updated_at
FROM skill_mounts m
JOIN skill_mount_targets t ON t.id = m.target_id
WHERE m.enabled = 1 AND (?1 IS NULL OR m.target_id = ?1)
ORDER BY m.target_id ASC, m.skill_id ASC
"#;

pub const GET_ASSET_MOUNT: &str = r#"
SELECT m.skill_id, m.target_id, m.enabled, t.strategy, m.created_at, m.updated_at
FROM skill_mounts m
JOIN skill_mount_targets t ON t.id = m.target_id
WHERE m.skill_id = ?1 AND m.target_id = ?2
"#;

pub const GET_ASSET_MOUNT_CREATED_AT: &str = r#"
SELECT created_at
FROM skill_mounts
WHERE skill_id = ?1 AND target_id = ?2
"#;

pub const UPSERT_ASSET_MOUNT: &str = r#"
INSERT INTO skill_mounts (
    skill_id, target_id, enabled, created_at, updated_at
) VALUES (?1, ?2, ?3, ?4, ?5)
ON CONFLICT(skill_id, target_id) DO UPDATE SET
    enabled = excluded.enabled,
    updated_at = excluded.updated_at
"#;

pub const DISABLE_ASSET_MOUNT_IF_ENABLED: &str = r#"
UPDATE skill_mounts
SET enabled = 0, updated_at = ?3
WHERE skill_id = ?1 AND target_id = ?2 AND enabled = 1
"#;

pub const LIST_ASSET_GROUPS: &str = r#"
SELECT id, name, description, color, display_icon, icon_svg, enabled, sort_order, rules_json,
       created_at, updated_at
FROM skill_groups
ORDER BY sort_order ASC, name ASC
"#;

pub const GET_ASSET_GROUP: &str = r#"
SELECT id, name, description, color, display_icon, icon_svg, enabled, sort_order, rules_json,
       created_at, updated_at
FROM skill_groups
WHERE id = ?1
"#;

pub const UPSERT_ASSET_GROUP: &str = r#"
INSERT INTO skill_groups (
    id, name, description, color, display_icon, icon_svg, enabled,
    sort_order, rules_json, created_at, updated_at
) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
ON CONFLICT(id) DO UPDATE SET
    name = excluded.name,
    description = excluded.description,
    color = excluded.color,
    display_icon = excluded.display_icon,
    icon_svg = excluded.icon_svg,
    enabled = excluded.enabled,
    sort_order = excluded.sort_order,
    rules_json = excluded.rules_json,
    updated_at = excluded.updated_at
"#;

pub const DELETE_ASSET_GROUP: &str = "DELETE FROM skill_groups WHERE id = ?1";

pub const DELETE_ASSET_GROUP_MEMBERS: &str = "DELETE FROM skill_group_members WHERE group_id = ?1";

pub const INSERT_ASSET_GROUP_MEMBER: &str = r#"
INSERT INTO skill_group_members (group_id, skill_id, created_at)
VALUES (?1, ?2, ?3)
ON CONFLICT(group_id, skill_id) DO NOTHING
"#;

pub const LIST_ASSET_GROUP_MEMBERS: &str = r#"
SELECT group_id, skill_id
FROM skill_group_members
ORDER BY group_id ASC, skill_id ASC
"#;

pub const UPSERT_SOURCE: &str = r#"
INSERT INTO skill_sources (
    id, name, origin_type, provider_id, root_path, repo_root, scan_subpath,
    git_remote_url, git_branch, git_commit_sha, git_last_fetched_at, git_sync_status,
    include_globs_json, exclude_globs_json, enabled, priority,
    last_scanned_at, last_scan_status, created_at, updated_at
) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20)
ON CONFLICT(id) DO UPDATE SET
    name = excluded.name,
    origin_type = excluded.origin_type,
    provider_id = excluded.provider_id,
    root_path = excluded.root_path,
    repo_root = excluded.repo_root,
    scan_subpath = excluded.scan_subpath,
    git_remote_url = excluded.git_remote_url,
    git_branch = excluded.git_branch,
    git_commit_sha = excluded.git_commit_sha,
    git_last_fetched_at = excluded.git_last_fetched_at,
    git_sync_status = excluded.git_sync_status,
    include_globs_json = excluded.include_globs_json,
    exclude_globs_json = excluded.exclude_globs_json,
    enabled = excluded.enabled,
    priority = excluded.priority,
    last_scanned_at = excluded.last_scanned_at,
    last_scan_status = excluded.last_scan_status,
    updated_at = excluded.updated_at
"#;

pub const DELETE_SOURCE: &str = "DELETE FROM skill_sources WHERE id = ?1";

pub const UPSERT_PROFILE: &str = r#"
INSERT INTO skill_mount_targets (
    id, name, provider_id, scope, workspace_root, strategy, target_dir,
    manifest_path, projection_path, enabled, allow_remove, allow_overwrite,
    config_json, created_at, updated_at
) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)
ON CONFLICT(id) DO UPDATE SET
    name = excluded.name,
    provider_id = excluded.provider_id,
    scope = excluded.scope,
    workspace_root = excluded.workspace_root,
    strategy = excluded.strategy,
    target_dir = excluded.target_dir,
    manifest_path = excluded.manifest_path,
    projection_path = excluded.projection_path,
    enabled = excluded.enabled,
    allow_remove = excluded.allow_remove,
    allow_overwrite = excluded.allow_overwrite,
    config_json = excluded.config_json,
    updated_at = excluded.updated_at
"#;

pub const UPDATE_TARGET_RECONCILE_STATUS: &str = r#"
UPDATE skill_mount_targets
SET last_reconciled_at = ?2,
    last_reconcile_status = ?3,
    updated_at = ?2
WHERE id = ?1
"#;

pub const DELETE_PROFILE: &str = "DELETE FROM skill_mount_targets WHERE id = ?1";

pub const LIST_SKILL_REMOTE_SOURCES: &str = r#"
SELECT skill_id, provider, source_url, repo_url, branch, subpath, acquired_at,
       acquired_tree_sha, local_content_hash, last_checked_at, latest_tree_sha,
       status, message
FROM skill_upstreams
ORDER BY acquired_at DESC, skill_id ASC
"#;

pub const GET_SKILL_REMOTE_SOURCE: &str = r#"
SELECT skill_id, provider, source_url, repo_url, branch, subpath, acquired_at,
       acquired_tree_sha, local_content_hash, last_checked_at, latest_tree_sha,
       status, message
FROM skill_upstreams
WHERE skill_id = ?1
"#;

pub const UPSERT_SKILL_REMOTE_SOURCE: &str = r#"
INSERT INTO skill_upstreams (
    skill_id, provider, source_url, repo_url, branch, subpath, acquired_at,
    acquired_tree_sha, local_content_hash, last_checked_at, latest_tree_sha,
    status, message
) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)
ON CONFLICT(skill_id) DO UPDATE SET
    provider = excluded.provider,
    source_url = excluded.source_url,
    repo_url = excluded.repo_url,
    branch = excluded.branch,
    subpath = excluded.subpath,
    acquired_at = excluded.acquired_at,
    acquired_tree_sha = excluded.acquired_tree_sha,
    local_content_hash = excluded.local_content_hash,
    last_checked_at = excluded.last_checked_at,
    latest_tree_sha = excluded.latest_tree_sha,
    status = excluded.status,
    message = excluded.message
"#;

pub const UPDATE_SKILL_REMOTE_CHECK: &str = r#"
UPDATE skill_upstreams
SET last_checked_at = ?2,
    latest_tree_sha = ?3,
    status = ?4,
    message = ?5
WHERE skill_id = ?1
"#;

pub const UPDATE_ASSET_DESCRIPTION: &str = r#"
UPDATE skills
SET description = ?1, updated_at = ?2
WHERE id = ?3
"#;

pub const LIST_ENABLED_SKILL_MOUNT_PROVIDERS: &str = r#"
SELECT m.skill_id, t.provider_id
FROM skill_mounts m
INNER JOIN skill_mount_targets t ON t.id = m.target_id
WHERE m.enabled = 1 AND t.enabled = 1
"#;

pub const LIST_TRACKED_SKILLS: &str = r#"
SELECT s.id, s.slug, s.name, s.source_id, src.name AS source_name,
       src.origin_type, s.relative_path, s.stored_path, s.entry_file,
       src.git_remote_url
FROM skills s
INNER JOIN skill_sources src ON src.id = s.source_id
WHERE src.enabled = 1
ORDER BY src.priority ASC, src.name ASC, s.id ASC
"#;

pub const CHECK_ENABLED_SKILL_EXISTS: &str = r#"
SELECT 1
FROM skills s
INNER JOIN skill_sources src ON src.id = s.source_id
WHERE s.id = ?1 AND src.enabled = 1
LIMIT 1
"#;

pub const LIST_SKILL_LOCAL_PATH_REMAPPINGS: &str = r#"
SELECT r.raw_path_key, r.target_skill_id
FROM skill_local_path_remappings r
INNER JOIN skills s ON s.id = r.target_skill_id
INNER JOIN skill_sources src ON src.id = s.source_id
WHERE src.enabled = 1
ORDER BY r.raw_path_key ASC
"#;

pub const UPSERT_SKILL_LOCAL_PATH_REMAPPING: &str = r#"
INSERT INTO skill_local_path_remappings (raw_path_key, target_skill_id, created_at, updated_at)
VALUES (?1, ?2, ?3, ?4)
ON CONFLICT(raw_path_key) DO UPDATE SET
    target_skill_id = excluded.target_skill_id,
    updated_at = excluded.updated_at
"#;

pub const DELETE_SKILL_LOCAL_PATH_REMAPPING: &str = r#"
DELETE FROM skill_local_path_remappings
WHERE raw_path_key = ?1
"#;

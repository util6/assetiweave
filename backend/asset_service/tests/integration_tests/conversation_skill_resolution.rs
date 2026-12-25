//! #537 [T02]: End-to-end `AppService` cross-slice tests for read-time Skill resolution,
//! symlink dereferencing, 3-tier disambiguation, disabled/library source filtering,
//! cross-machine path degradation, and dynamic Markdown link export.

#![cfg(unix)]

use std::ffi::OsString;
use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

use asset_core::contracts::skill_invocation_ports::SkillInvocationResolutionStatus;
use asset_service::conversations::{
    derive_session_id_parts, ConversationAdapterLocalRegisterParams,
    ConversationAdapterPackageOrigin, ConversationRecordKind, ConversationSessionExportParams,
    ConversationSessionGetParams, ConversationSourceKind, ConversationStream, ConversationSyncMode,
    ConversationSyncParams, ConversationTurnListParams,
};
use asset_service::{AppService, RuntimeRole};
use sqlx::Row;
use uuid::Uuid;

static HOME_LOCK: Mutex<()> = Mutex::new(());

struct TempHome {
    root: PathBuf,
    previous_home: Option<OsString>,
    previous_state: Option<OsString>,
    previous_res_state: Option<OsString>,
    _guard: MutexGuard<'static, ()>,
}

impl TempHome {
    fn new(prefix: &str) -> Self {
        let guard = HOME_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let root = std::env::temp_dir().join(format!("{prefix}-{}", Uuid::new_v4()));
        fs::create_dir_all(&root).expect("create temp home");
        let previous_home = std::env::var_os("ASSETIWEAVE_HOME");
        let previous_state = std::env::var_os("ASSETIWEAVE_DB_PATH");
        let previous_res_state = std::env::var_os("SKILL_RES_STATE");
        std::env::set_var("ASSETIWEAVE_HOME", &root);
        std::env::set_var("ASSETIWEAVE_DB_PATH", root.join("test.sqlite"));
        Self {
            root,
            previous_home,
            previous_state,
            previous_res_state,
            _guard: guard,
        }
    }

    fn root(&self) -> &Path {
        &self.root
    }
}

impl Drop for TempHome {
    fn drop(&mut self) {
        match &self.previous_home {
            Some(v) => std::env::set_var("ASSETIWEAVE_HOME", v),
            None => std::env::remove_var("ASSETIWEAVE_HOME"),
        }
        match &self.previous_state {
            Some(v) => std::env::set_var("ASSETIWEAVE_DB_PATH", v),
            None => std::env::remove_var("ASSETIWEAVE_DB_PATH"),
        }
        match &self.previous_res_state {
            Some(v) => std::env::set_var("SKILL_RES_STATE", v),
            None => std::env::remove_var("SKILL_RES_STATE"),
        }
        let _ = fs::remove_dir_all(&self.root);
    }
}

const PACKAGE_ID: &str = "com.assetiweave.test-skill-res";
const ADAPTER_ID: &str = "skill-res-fixture";

const ADAPTER_SCRIPT: &str = r#"#!/usr/bin/env node
import fs from "node:fs";
const reqRaw = fs.readFileSync(0, "utf8").trim();
const req = reqRaw ? JSON.parse(reqRaw) : {};
const method = req.method || "";
const params = req.params || {};
const statePath = process.env.SKILL_RES_STATE;
const state = statePath && fs.existsSync(statePath) ? JSON.parse(fs.readFileSync(statePath, "utf8")) : { sessions: [] };
if (method === "probe") {
  process.stdout.write(JSON.stringify({ type: "complete", item: { revision: 1 } }) + "\n");
} else if (method === "list_sessions") {
  const sessions = state.sessions ?? [];
  for (const s of sessions) {
    process.stdout.write(JSON.stringify({
      type: "item",
      item: {
        kind: "session_descriptor",
        external_id: s.external_id,
        title: s.title,
        version_token: s.source_fingerprint ?? "v1",
      },
    }) + "\n");
  }
  process.stdout.write(JSON.stringify({ type: "complete", item: { session_count: sessions.length, snapshot_complete: true } }) + "\n");
} else if (method === "read_session") {
  const wanted = params.session_id ?? null;
  const matched = (state.sessions ?? []).filter((s) => !wanted || s.external_id === wanted);
  for (const s of matched) {
    process.stdout.write(JSON.stringify({ type: "item", item: { kind: "session", session: s } }) + "\n");
  }
  process.stdout.write(JSON.stringify({ type: "complete", item: { session_count: matched.length } }) + "\n");
} else {
  process.stdout.write(JSON.stringify({ type: "complete", item: {} }) + "\n");
}
"#;

fn write_adapter_package(package_dir: &Path) {
    use std::os::unix::fs::PermissionsExt;

    fs::create_dir_all(package_dir).expect("create package dir");
    fs::write(
        package_dir.join("conversation-adapter-package.json"),
        format!(
            r#"{{
  "schema_version": 1,
  "package_id": "{PACKAGE_ID}",
  "name": "Skill Resolution Fixture",
  "version": "1.0.0",
  "min_core_version": "0.1.0",
  "record_kind": "session",
  "adapter_manifest": "conversation-adapter.json",
  "capabilities": ["probe", "list_sessions", "read_session"],
  "runtime": {{ "protocol": "stdio-ndjson-v1" }},
  "changelog": []
}}"#
        ),
    )
    .expect("write package manifest");
    fs::write(
        package_dir.join("conversation-adapter.json"),
        format!(
            r#"{{
  "schema_version": 1,
  "id": "{ADAPTER_ID}",
  "name": "Codex",
  "version": "1.0.0",
  "protocol_version": 1,
  "projection_version": 1,
  "command": ["adapter.mjs"],
  "capabilities": ["probe", "list_sessions", "read_session"],
  "input_kinds": ["directory"]
}}"#
        ),
    )
    .expect("write adapter manifest");
    let executable = package_dir.join("adapter.mjs");
    fs::write(&executable, ADAPTER_SCRIPT).expect("write adapter script");
    let mut perms = fs::metadata(&executable).unwrap().permissions();
    perms.set_mode(0o755);
    fs::set_permissions(&executable, perms).expect("chmod adapter");
}

fn canonical_session_id(source_id: &str, external_id: &str) -> String {
    let (head, tail) = derive_session_id_parts(source_id, external_id);
    asset_service::conversations::format_canonical_session_id(
        ConversationRecordKind::Session,
        &head,
        &tail,
    )
}

async fn setup_app(temp: &TempHome) -> (AppService, PathBuf, String) {
    let db_path = temp.root().join("test.sqlite");
    let package_dir = temp.root().join("pkg");
    let source_dir = temp.root().join("src");
    let state_path = temp.root().join("state.json");
    fs::create_dir_all(&source_dir).expect("create source dir");
    write_adapter_package(&package_dir);
    std::env::set_var("SKILL_RES_STATE", &state_path);

    let host = AppService::bootstrap_runtime(db_path.clone(), RuntimeRole::Cli)
        .await
        .expect("bootstrap runtime");
    let service = AppService::from_runtime(&host);
    service
        .conversations()
        .register_conversation_adapter_local(ConversationAdapterLocalRegisterParams {
            package_dir: package_dir.to_string_lossy().to_string(),
            origin: ConversationAdapterPackageOrigin::LocalDirectory,
            source_url: None,
            git_ref: None,
            git_commit: None,
            dry_run: false,
            yes: true,
        })
        .await
        .expect("register adapter");

    let source_id = "codex-res-src".to_string();
    let stream = ConversationStream {
        id: source_id.clone(),
        adapter_id: ADAPTER_ID.to_string(),
        name: "Codex Resolution Fixture".to_string(),
        kind: ConversationSourceKind::Directory,
        location: source_dir.to_string_lossy().to_string(),
        config_json: None,
        created_at: "2026-12-26T00:00:00Z".to_string(),
        updated_at: "2026-12-26T00:00:00Z".to_string(),
    };
    service
        .conversations()
        .save_conversation_stream(&stream)
        .await
        .expect("save stream");

    (service, state_path, source_id)
}

#[allow(clippy::too_many_arguments)]
async fn insert_skill_source_and_skill_with_entry(
    pool: &sqlx::SqlitePool,
    source_id: &str,
    source_name: &str,
    origin_type: &str,
    enabled: bool,
    git_remote_url: Option<&str>,
    skill_id: &str,
    slug: &str,
    relative_path: &str,
    stored_path: &str,
    entry_file: &str,
) {
    let mut tx = asset_core::db::begin_immediate(pool).await.unwrap();
    sqlx::query(
        "INSERT OR IGNORE INTO skill_sources (\
            id, name, origin_type, root_path, git_remote_url, enabled, priority, created_at, updated_at\
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, 0, '2026-12-26T00:00:00Z', '2026-12-26T00:00:00Z')",
    )
    .bind(source_id)
    .bind(source_name)
    .bind(origin_type)
    .bind("/tmp/root")
    .bind(git_remote_url)
    .bind(i64::from(enabled))
    .execute(&mut *tx)
    .await
    .unwrap();
    sqlx::query(
        "INSERT OR REPLACE INTO skills (\
            id, source_id, slug, name, relative_path, stored_path, entry_file, discovered_at, updated_at\
         ) VALUES (?1, ?2, ?3, ?3, ?4, ?5, ?6, '2026-12-26T00:00:00Z', '2026-12-26T00:00:00Z')",
    )
    .bind(skill_id)
    .bind(source_id)
    .bind(slug)
    .bind(relative_path)
    .bind(stored_path)
    .bind(entry_file)
    .execute(&mut *tx)
    .await
    .unwrap();
    tx.commit().await.unwrap();
}

#[allow(clippy::too_many_arguments)]
async fn insert_skill_source_and_skill(
    pool: &sqlx::SqlitePool,
    source_id: &str,
    source_name: &str,
    origin_type: &str,
    enabled: bool,
    skill_id: &str,
    slug: &str,
    relative_path: &str,
    stored_path: &str,
) {
    let git_remote_url =
        (origin_type == "git_repo").then(|| format!("https://github.com/util6/{source_id}.git"));
    insert_skill_source_and_skill_with_entry(
        pool,
        source_id,
        source_name,
        origin_type,
        enabled,
        git_remote_url.as_deref(),
        skill_id,
        slug,
        relative_path,
        stored_path,
        &format!("{relative_path}/SKILL.md"),
    )
    .await;
}

async fn insert_mount(pool: &sqlx::SqlitePool, target_id: &str, provider_id: &str, skill_id: &str) {
    let mut tx = asset_core::db::begin_immediate(pool).await.unwrap();
    sqlx::query(
        "INSERT OR REPLACE INTO skill_mount_targets (\
            id, name, provider_id, scope, strategy, target_dir, enabled, created_at, updated_at\
         ) VALUES (?1, ?2, ?2, 'global', 'symlink_to_source', '/tmp/target', 1, '2026-12-26T00:00:00Z', '2026-12-26T00:00:00Z')",
    )
    .bind(target_id)
    .bind(provider_id)
    .execute(&mut *tx)
    .await
    .unwrap();
    sqlx::query(
        "INSERT OR REPLACE INTO skill_mounts (skill_id, target_id, enabled, created_at, updated_at) \
         VALUES (?1, ?2, 1, '2026-12-26T00:00:00Z', '2026-12-26T00:00:00Z')",
    )
    .bind(skill_id)
    .bind(target_id)
    .execute(&mut *tx)
    .await
    .unwrap();
    tx.commit().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn app_service_resolves_chat_before_import_symlinks_disambiguation_and_exports_markdown() {
    let temp = TempHome::new("assetiweave-skill-res-e2e");
    let (service, state_path, source_id) = setup_app(&temp).await;

    // Create a real repo skill directory and symlink it into a mock Codex host mount directory.
    let repo_skill_dir = temp.root().join("git-a").join("skills").join("tdd");
    let repo_skill_file = repo_skill_dir.join("SKILL.md");
    let codex_link_parent = temp.root().join("codex-home").join("skills");
    let codex_link_dir = codex_link_parent.join("tdd");
    fs::create_dir_all(&repo_skill_dir).unwrap();
    fs::create_dir_all(&codex_link_parent).unwrap();
    fs::write(&repo_skill_file, "# tdd\n").unwrap();
    symlink(&repo_skill_dir, &codex_link_dir).unwrap();
    let symlink_skill_path = codex_link_dir
        .join("SKILL.md")
        .to_string_lossy()
        .to_string();

    // Create a real disabled source skill file on disk so we verify an explicit local path to a
    // disabled source NEVER falls back by slug to another enabled skill.
    let disabled_tdd_dir = temp.root().join("disabled-src").join("tdd");
    let disabled_tdd_file = disabled_tdd_dir.join("SKILL.md");
    fs::create_dir_all(&disabled_tdd_dir).unwrap();
    fs::write(&disabled_tdd_file, "# disabled tdd\n").unwrap();
    let disabled_tdd_path = disabled_tdd_file.to_string_lossy().to_string();

    // Create a dangling symlink so we verify graceful degradation to NeedsRemapping.
    let dangling_link = temp
        .root()
        .join("codex-home")
        .join("skills")
        .join("dangling");
    symlink(temp.root().join("deleted-skill-target"), &dangling_link).unwrap();
    let dangling_skill_path = dangling_link.join("SKILL.md").to_string_lossy().to_string();

    let prompt = "用 $to-spec 拆单，再用 $tdd、$dup-host、$dup-global、$teach、$local-lib、$sys-skill、$folder-skill、$missing-local、$dangling、$tdd 和 /compact";
    let utf16_span = |needle: &str| -> (i64, i64) {
        let byte_start = prompt.find(needle).expect("needle present");
        let start = prompt[..byte_start].encode_utf16().count() as i64;
        let end = start + needle.encode_utf16().count() as i64;
        (start, end)
    };
    let utf16_span_last = |needle: &str| -> (i64, i64) {
        let byte_start = prompt.rfind(needle).expect("needle present");
        let start = prompt[..byte_start].encode_utf16().count() as i64;
        let end = start + needle.encode_utf16().count() as i64;
        (start, end)
    };
    let (p_spec, p_spec_end) = utf16_span("$to-spec");
    let (p_tdd, p_tdd_end) = utf16_span("$tdd");
    let (p_dup_host, p_dup_host_end) = utf16_span("$dup-host");
    let (p_dup_global, p_dup_global_end) = utf16_span("$dup-global");
    let (p_teach, p_teach_end) = utf16_span("$teach");
    let (p_lib, p_lib_end) = utf16_span("$local-lib");
    let (p_sys, p_sys_end) = utf16_span("$sys-skill");
    let (p_folder, p_folder_end) = utf16_span("$folder-skill");
    let (p_missing, p_missing_end) = utf16_span("$missing-local");
    let (p_dangling, p_dangling_end) = utf16_span("$dangling");
    let (p_disabled_tdd, p_disabled_tdd_end) = utf16_span_last("$tdd");
    let (p_compact, p_compact_end) = utf16_span("/compact");

    let state = serde_json::json!({
        "sessions": [{
            "external_id": "res-1",
            "title": "Resolution E2E",
            "source_fingerprint": "fp-1",
            "user_visible": true,
            "turns": [{
                "external_id": "t0",
                "turn_index": 0,
                "user_text": prompt,
                "parts": [{ "role": "assistant", "kind": "text", "text": "完成。" }],
                "skill_mentions": [
                    { "slug": "to-spec", "syntax_kind": "dollar", "raw_token": "$to-spec", "char_start": p_spec, "char_end": p_spec_end, "explicit_path": null },
                    { "slug": "tdd", "syntax_kind": "codex_link", "raw_token": "$tdd", "char_start": p_tdd, "char_end": p_tdd_end, "explicit_path": symlink_skill_path },
                    { "slug": "dup-host", "syntax_kind": "dollar", "raw_token": "$dup-host", "char_start": p_dup_host, "char_end": p_dup_host_end, "explicit_path": null },
                    { "slug": "dup-global", "syntax_kind": "dollar", "raw_token": "$dup-global", "char_start": p_dup_global, "char_end": p_dup_global_end, "explicit_path": null },
                    { "slug": "teach", "syntax_kind": "dollar", "raw_token": "$teach", "char_start": p_teach, "char_end": p_teach_end, "explicit_path": null },
                    { "slug": "local-lib", "syntax_kind": "dollar", "raw_token": "$local-lib", "char_start": p_lib, "char_end": p_lib_end, "explicit_path": null },
                    { "slug": "sys-skill", "syntax_kind": "dollar", "raw_token": "$sys-skill", "char_start": p_sys, "char_end": p_sys_end, "explicit_path": null },
                    { "slug": "folder-skill", "syntax_kind": "dollar", "raw_token": "$folder-skill", "char_start": p_folder, "char_end": p_folder_end, "explicit_path": null },
                    { "slug": "missing-local", "syntax_kind": "codex_link", "raw_token": "$missing-local", "char_start": p_missing, "char_end": p_missing_end, "explicit_path": "/other-pc/custom/missing-local/SKILL.md" },
                    { "slug": "dangling", "syntax_kind": "codex_link", "raw_token": "$dangling", "char_start": p_dangling, "char_end": p_dangling_end, "explicit_path": dangling_skill_path },
                    { "slug": "tdd", "syntax_kind": "codex_link", "raw_token": "$tdd", "char_start": p_disabled_tdd, "char_end": p_disabled_tdd_end, "explicit_path": disabled_tdd_path },
                    { "slug": "compact", "syntax_kind": "slash", "raw_token": "/compact", "char_start": p_compact, "char_end": p_compact_end, "explicit_path": null }
                ]
            }]
        }]
    });
    fs::write(&state_path, serde_json::to_string(&state).unwrap()).unwrap();
    service
        .conversations()
        .sync_conversations(ConversationSyncParams {
            source_id: Some(source_id.clone()),
            adapter_id: None,
            record_kind: Some("session".to_string()),
            mode: ConversationSyncMode::Incremental,
            dry_run: false,
        })
        .await
        .expect("sync session before skills exist");

    let session_id = canonical_session_id(&source_id, "res-1");
    let before = service
        .conversations()
        .get_conversation_session(ConversationSessionGetParams {
            session_id: session_id.clone(),
            roles: None,
        })
        .await
        .unwrap();
    // Before importing any Git source, only the two missing local paths appear (NeedsRemapping).
    assert_eq!(before.turns[0].resolved_skill_mentions.len(), 2);
    assert!(before.turns[0]
        .resolved_skill_mentions
        .iter()
        .all(|m| m.status == SkillInvocationResolutionStatus::NeedsRemapping));

    // Import skills AFTER chat (zero resync required!):
    let pool = service.kernel().pool();
    insert_skill_source_and_skill(
        pool,
        "src-git-a",
        "Repo A",
        "git_repo",
        true,
        "skill-to-spec",
        "to-spec",
        "skills/to-spec",
        "/repos/a/skills/to-spec/SKILL.md",
    )
    .await;
    insert_skill_source_and_skill(
        pool,
        "src-git-a",
        "Repo A",
        "git_repo",
        true,
        "skill-tdd-a",
        "tdd",
        "skills/tdd",
        &repo_skill_file.to_string_lossy(),
    )
    .await;
    insert_skill_source_and_skill(
        pool,
        "src-git-b",
        "Repo B",
        "git_repo",
        true,
        "skill-tdd-b",
        "tdd",
        "other/tdd",
        "/repos/b/other/tdd/SKILL.md",
    )
    .await;
    insert_skill_source_and_skill(
        pool,
        "src-git-a",
        "Repo A",
        "git_repo",
        true,
        "skill-dup-host-a",
        "dup-host",
        "dup-host",
        "/repos/a/dup-host/SKILL.md",
    )
    .await;
    insert_skill_source_and_skill(
        pool,
        "src-git-b",
        "Repo B",
        "git_repo",
        true,
        "skill-dup-host-b",
        "dup-host",
        "dup-host",
        "/repos/b/dup-host/SKILL.md",
    )
    .await;
    insert_skill_source_and_skill(
        pool,
        "src-git-a",
        "Repo A",
        "git_repo",
        true,
        "skill-dup-global-a",
        "dup-global",
        "dup-global",
        "/repos/a/dup-global/SKILL.md",
    )
    .await;
    insert_skill_source_and_skill(
        pool,
        "src-git-b",
        "Repo B",
        "git_repo",
        true,
        "skill-dup-global-b",
        "dup-global",
        "dup-global",
        "/repos/b/dup-global/SKILL.md",
    )
    .await;
    // Duplicate `teach` across two enabled sources, neither mounted -> AmbiguousMultiSource.
    insert_skill_source_and_skill(
        pool,
        "src-git-a",
        "Repo A",
        "git_repo",
        true,
        "skill-teach-a",
        "teach",
        "teach-a",
        "/repos/a/teach-a/SKILL.md",
    )
    .await;
    insert_skill_source_and_skill(
        pool,
        "src-git-b",
        "Repo B",
        "git_repo",
        true,
        "skill-teach-b",
        "teach",
        "teach-b",
        "/repos/b/teach-b/SKILL.md",
    )
    .await;
    // Enabled `library` skill (with scanner-style `entry_file`) is included.
    insert_skill_source_and_skill(
        pool,
        "src-lib",
        "Library",
        "library",
        true,
        "skill-local-lib",
        "local-lib",
        "local-lib",
        &temp.root().join("lib/local-lib").to_string_lossy(),
    )
    .await;
    // Enabled `system` and `local_folder` sources are included.
    insert_skill_source_and_skill(
        pool,
        "src-sys",
        "System",
        "system",
        true,
        "skill-sys",
        "sys-skill",
        "sys-skill",
        &temp.root().join("sys/sys-skill").to_string_lossy(),
    )
    .await;
    insert_skill_source_and_skill(
        pool,
        "src-folder",
        "Local Folder",
        "local_folder",
        true,
        "skill-folder",
        "folder-skill",
        "folder-skill",
        &temp.root().join("folder/folder-skill").to_string_lossy(),
    )
    .await;
    // Disabled `app_import` source with `compact` and locally existing `tdd` MUST be excluded.
    insert_skill_source_and_skill(
        pool,
        "src-disabled",
        "Disabled Import",
        "app_import",
        false,
        "skill-compact-disabled",
        "compact",
        "compact",
        "/disabled/compact/SKILL.md",
    )
    .await;
    insert_skill_source_and_skill(
        pool,
        "src-disabled",
        "Disabled Import",
        "app_import",
        false,
        "skill-tdd-disabled",
        "tdd",
        "tdd",
        &disabled_tdd_path,
    )
    .await;
    insert_mount(pool, "tgt-codex", "codex", "skill-tdd-b").await;
    insert_mount(pool, "tgt-host", ADAPTER_ID, "skill-dup-host-b").await;
    insert_mount(pool, "tgt-claude", "claude", "skill-dup-global-a").await;

    let after = service
        .conversations()
        .get_conversation_session(ConversationSessionGetParams {
            session_id: session_id.clone(),
            roles: None,
        })
        .await
        .unwrap();
    let mentions = &after.turns[0].resolved_skill_mentions;
    // `/compact` (disabled source) and the explicit disabled-source `$tdd` MUST be absent.
    assert!(!mentions.iter().any(|m| m.skill_slug == "compact"));
    assert!(!mentions
        .iter()
        .any(|m| m.raw_skill_path.as_deref() == Some(disabled_tdd_path.as_str())));

    let by_slug = |slug: &str| mentions.iter().find(|m| m.skill_slug == slug).unwrap();
    // Chat-before-import Git skill resolved with clean scanner entry path & normalized Git coord.
    assert_eq!(
        by_slug("to-spec").status,
        SkillInvocationResolutionStatus::Resolved
    );
    assert_eq!(
        by_slug("to-spec").display_path.as_deref(),
        Some("skills/to-spec/SKILL.md")
    );
    assert_eq!(
        by_slug("to-spec").git_remote_url.as_deref(),
        Some("github.com/util6/src-git-a")
    );
    // Symlink dereferencing beats mount disambiguation: symlink pointed to Repo A!
    assert_eq!(
        by_slug("tdd").status,
        SkillInvocationResolutionStatus::Resolved
    );
    assert_eq!(by_slug("tdd").skill_id.as_deref(), Some("skill-tdd-a"));
    // Tier 1: duplicate skill uniquely mounted on this session's host adapter.
    assert_eq!(
        by_slug("dup-host").status,
        SkillInvocationResolutionStatus::Resolved
    );
    assert_eq!(
        by_slug("dup-host").skill_id.as_deref(),
        Some("skill-dup-host-b")
    );
    // Tier 2: duplicate skill not mounted on session host, uniquely mounted globally on claude.
    assert_eq!(
        by_slug("dup-global").status,
        SkillInvocationResolutionStatus::Resolved
    );
    assert_eq!(
        by_slug("dup-global").skill_id.as_deref(),
        Some("skill-dup-global-a")
    );
    // Unmounted duplicate skill reports AmbiguousMultiSource with both candidates.
    assert_eq!(
        by_slug("teach").status,
        SkillInvocationResolutionStatus::AmbiguousMultiSource
    );
    assert_eq!(by_slug("teach").candidates.len(), 2);
    // Enabled library/system/local_folder sources are included without duplicated path segments.
    assert_eq!(
        by_slug("local-lib").status,
        SkillInvocationResolutionStatus::Resolved
    );
    assert!(by_slug("local-lib")
        .display_path
        .as_deref()
        .unwrap()
        .ends_with("/lib/local-lib/SKILL.md"));
    assert_eq!(
        by_slug("sys-skill").status,
        SkillInvocationResolutionStatus::Resolved
    );
    assert_eq!(
        by_slug("folder-skill").status,
        SkillInvocationResolutionStatus::Resolved
    );
    // Missing non-git local path and dangling symlink flag NeedsRemapping.
    assert_eq!(
        by_slug("missing-local").status,
        SkillInvocationResolutionStatus::NeedsRemapping
    );
    assert_eq!(
        by_slug("dangling").status,
        SkillInvocationResolutionStatus::NeedsRemapping
    );

    // Filtering out prompts via `roles` must omit resolved_skill_mentions.
    let answer_only = service
        .conversations()
        .get_conversation_session(ConversationSessionGetParams {
            session_id: session_id.clone(),
            roles: Some(vec!["answer".to_string()]),
        })
        .await
        .unwrap();
    assert!(answer_only.turns[0].turn.prompt.is_empty());
    assert!(answer_only.turns[0].resolved_skill_mentions.is_empty());

    // list_conversation_turns hydrates resolved_skill_mentions too.
    let turns = service
        .conversations()
        .list_conversation_turns(ConversationTurnListParams {
            session_id: session_id.clone(),
            query: None,
            limit: Some(10),
            offset: Some(0),
        })
        .await
        .unwrap();
    assert_eq!(turns[0].resolved_skill_mentions.len(), mentions.len());

    // Rendered Markdown export dynamically embeds resolved links while SQLite QA stays untouched.
    let export_root = temp.root().join("exports");
    let exported = service
        .conversations()
        .export_conversation_session(ConversationSessionExportParams {
            session_id: session_id.clone(),
            turn_ids: vec![after.turns[0].turn.id.clone()],
            output_root: export_root.to_string_lossy().to_string(),
            dry_run: false,
            format: Default::default(),
            content_filter: Default::default(),
        })
        .await
        .unwrap();
    let exported_path = exported["path"].as_str().unwrap();
    let markdown = fs::read_to_string(exported_path).unwrap();
    assert!(markdown.contains("[$to-spec](skills/to-spec/SKILL.md)"));
    assert!(markdown.contains("[$tdd](skills/tdd/SKILL.md)"));
    assert!(markdown.contains("/compact"));

    // Verify stored prompt in conversation_turn_qa remains completely unmodified.
    let row = sqlx::query("SELECT qa_blob FROM conversation_turn_qa LIMIT 1")
        .fetch_one(pool)
        .await
        .unwrap();
    let qa_blob: Vec<u8> = row.try_get("qa_blob").unwrap();
    let qa_text = String::from_utf8_lossy(&qa_blob);
    assert!(!qa_text.contains("skills/to-spec/SKILL.md"));
}

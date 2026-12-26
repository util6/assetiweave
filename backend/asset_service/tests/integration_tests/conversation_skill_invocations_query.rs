//! #539 [T03]: Cross-slice `AppService` integration tests for Skill invocation overview,
//! reverse session/turn lookup, duplicate-slug disambiguation, needs-remapping aggregation,
//! and true-paginated `skill_ids × model_tag_ids` AND filtering.

use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

use asset_core::contracts::skill_invocation_ports::SkillInvocationResolutionStatus;
use asset_service::conversations::{
    derive_session_id_parts, ConversationAdapterLocalRegisterParams,
    ConversationAdapterPackageOrigin, ConversationRecordKind, ConversationSessionListParams,
    ConversationSkillInvocationOverviewParams, ConversationSkillInvocationSessionsParams,
    ConversationSourceKind, ConversationStream, ConversationSyncMode, ConversationSyncParams,
    ModelTagTone, ModelTagUpsertInputDto,
};
use asset_service::{AppService, RuntimeRole};
use uuid::Uuid;

static HOME_LOCK: Mutex<()> = Mutex::new(());

struct TempHome {
    root: PathBuf,
    previous_home: Option<OsString>,
    previous_db: Option<OsString>,
    previous_state: Option<OsString>,
    _guard: MutexGuard<'static, ()>,
}

impl TempHome {
    fn new(prefix: &str) -> Self {
        let guard = HOME_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let root = std::env::temp_dir().join(format!("{prefix}-{}", Uuid::new_v4()));
        fs::create_dir_all(&root).expect("create temp home");
        let previous_home = std::env::var_os("ASSETIWEAVE_HOME");
        let previous_db = std::env::var_os("ASSETIWEAVE_DB_PATH");
        let previous_state = std::env::var_os("SKILL_T03_STATE");
        std::env::set_var("ASSETIWEAVE_HOME", &root);
        std::env::set_var("ASSETIWEAVE_DB_PATH", root.join("test.sqlite"));
        Self {
            root,
            previous_home,
            previous_db,
            previous_state,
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
        match &self.previous_db {
            Some(v) => std::env::set_var("ASSETIWEAVE_DB_PATH", v),
            None => std::env::remove_var("ASSETIWEAVE_DB_PATH"),
        }
        match &self.previous_state {
            Some(v) => std::env::set_var("SKILL_T03_STATE", v),
            None => std::env::remove_var("SKILL_T03_STATE"),
        }
        let _ = fs::remove_dir_all(&self.root);
    }
}

const PACKAGE_ID: &str = "com.assetiweave.test-skill-t03";
const ADAPTER_ID: &str = "skill-t03-fixture";

const ADAPTER_SCRIPT: &str = r#"#!/usr/bin/env node
import fs from "node:fs";
const reqRaw = fs.readFileSync(0, "utf8").trim();
const req = reqRaw ? JSON.parse(reqRaw) : {};
const method = req.method || "";
const params = req.params || {};
const statePath = process.env.SKILL_T03_STATE;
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
    #[cfg(unix)]
    use std::os::unix::fs::PermissionsExt;

    fs::create_dir_all(package_dir).expect("create package dir");
    fs::write(
        package_dir.join("conversation-adapter-package.json"),
        format!(
            r#"{{
  "schema_version": 1,
  "package_id": "{PACKAGE_ID}",
  "name": "Skill T03 Fixture",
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
    #[cfg(unix)]
    {
        let mut perms = fs::metadata(&executable).unwrap().permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&executable, perms).expect("chmod adapter");
    }
}

fn canonical_session_id(source_id: &str, external_id: &str) -> String {
    let (head, tail) = derive_session_id_parts(source_id, external_id);
    asset_service::conversations::format_canonical_session_id(
        ConversationRecordKind::Session,
        &head,
        &tail,
    )
}

#[allow(clippy::too_many_arguments)]
async fn insert_skill(
    pool: &sqlx::SqlitePool,
    source_id: &str,
    source_name: &str,
    origin_type: &str,
    enabled: bool,
    skill_id: &str,
    slug: &str,
    stored_path: &str,
) {
    let mut tx = asset_core::db::begin_immediate(pool).await.unwrap();
    sqlx::query(
        "INSERT OR IGNORE INTO skill_sources (\
            id, name, origin_type, root_path, enabled, priority, created_at, updated_at\
         ) VALUES (?1, ?2, ?3, '/tmp/root', ?4, 0, '2026-12-26T00:00:00Z', '2026-12-26T00:00:00Z')",
    )
    .bind(source_id)
    .bind(source_name)
    .bind(origin_type)
    .bind(i64::from(enabled))
    .execute(&mut *tx)
    .await
    .unwrap();
    sqlx::query(
        "INSERT OR REPLACE INTO skills (\
            id, source_id, slug, name, relative_path, stored_path, entry_file, discovered_at, updated_at\
         ) VALUES (?1, ?2, ?3, ?3, ?3, ?4, ?3 || '/SKILL.md', '2026-12-26T00:00:00Z', '2026-12-26T00:00:00Z')",
    )
    .bind(skill_id)
    .bind(source_id)
    .bind(slug)
    .bind(stored_path)
    .execute(&mut *tx)
    .await
    .unwrap();
    tx.commit().await.unwrap();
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

#[tokio::test]
async fn overview_reverse_lookup_dedup_ambiguity_and_skill_times_model_tag_and_filter() {
    let temp = TempHome::new("aiw-539-t03");
    let db_path = temp.root().join("test.sqlite");
    let package_dir = temp.root().join("pkg");
    let source_dir = temp.root().join("src");
    let state_path = temp.root().join("state.json");
    fs::create_dir_all(&source_dir).unwrap();
    write_adapter_package(&package_dir);
    std::env::set_var("SKILL_T03_STATE", &state_path);

    let host = AppService::bootstrap_runtime(db_path, RuntimeRole::Cli)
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

    let source_id = "t03-src".to_string();
    service
        .conversations()
        .save_conversation_stream(&ConversationStream {
            id: source_id.clone(),
            adapter_id: ADAPTER_ID.to_string(),
            name: "T03 Fixture".to_string(),
            kind: ConversationSourceKind::Directory,
            location: source_dir.to_string_lossy().to_string(),
            config_json: None,
            created_at: "2026-12-26T00:00:00Z".to_string(),
            updated_at: "2026-12-26T00:00:00Z".to_string(),
        })
        .await
        .unwrap();

    // Session 1 (flagship): mentions `$to-spec` TWICE in turn 0 (must count as 1 turn!) + `$teach` (ambiguous) + missing local path.
    // Session 2 (fast): mentions `$to-spec` once in turn 0.
    // Session 3 (flagship): no skills.
    // Session 4 (subagent, hidden): mentions `$to-spec` (MUST be excluded).
    let state = serde_json::json!({
        "sessions": [
            {
                "external_id": "s1",
                "title": "Flagship Spec",
                "source_fingerprint": "fp-1",
                "updated_at": "2026-12-26T03:00:00Z",
                "user_visible": true,
                "turns": [
                    {
                        "external_id": "s1-t0",
                        "turn_index": 0,
                        "model": "gpt-5-flagship",
                        "started_at": "2026-12-26T03:00:00Z",
                        "user_text": "用 $to-spec 先拆，再用 $to-spec 复核，然后 $teach 和 $missing",
                        "parts": [{ "role": "assistant", "kind": "text", "text": "ok" }],
                        "skill_mentions": [
                            { "slug": "to-spec", "syntax_kind": "dollar", "raw_token": "$to-spec", "char_start": 2, "char_end": 10, "explicit_path": null },
                            { "slug": "to-spec", "syntax_kind": "dollar", "raw_token": "$to-spec", "char_start": 18, "char_end": 26, "explicit_path": null },
                            { "slug": "teach", "syntax_kind": "dollar", "raw_token": "$teach", "char_start": 33, "char_end": 39, "explicit_path": null },
                            { "slug": "missing", "syntax_kind": "codex_link", "raw_token": "$missing", "char_start": 42, "char_end": 50, "explicit_path": "/other-pc/local/missing/SKILL.md" }
                        ]
                    },
                    {
                        "external_id": "s1-sys",
                        "turn_index": 1,
                        "prompt_kind": "system",
                        "model": "gpt-5-flagship",
                        "started_at": "2026-12-26T03:01:00Z",
                        "user_text": "system $unused-skill",
                        "parts": [{ "role": "assistant", "kind": "text", "text": "sys" }],
                        "skill_mentions": [
                            { "slug": "unused-skill", "syntax_kind": "dollar", "raw_token": "$unused-skill", "char_start": 7, "char_end": 20, "explicit_path": null }
                        ]
                    }
                ]
            },
            {
                "external_id": "s2",
                "title": "Fast Spec",
                "source_fingerprint": "fp-2",
                "updated_at": "2026-12-26T02:00:00Z",
                "user_visible": true,
                "turns": [
                    {
                        "external_id": "s2-t0",
                        "turn_index": 0,
                        "model": "gpt-4o-mini-fast",
                        "started_at": "2026-12-26T02:00:00Z",
                        "user_text": "用 $to-spec 速写",
                        "parts": [{ "role": "assistant", "kind": "text", "text": "ok" }],
                        "skill_mentions": [
                            { "slug": "to-spec", "syntax_kind": "dollar", "raw_token": "$to-spec", "char_start": 2, "char_end": 10, "explicit_path": null }
                        ]
                    }
                ]
            },
            {
                "external_id": "s3",
                "title": "Flagship Plain",
                "source_fingerprint": "fp-3",
                "updated_at": "2026-12-26T01:00:00Z",
                "user_visible": true,
                "turns": [
                    {
                        "external_id": "s3-t0",
                        "turn_index": 0,
                        "model": "gpt-5-flagship",
                        "started_at": "2026-12-26T01:00:00Z",
                        "user_text": "普通提问",
                        "parts": [{ "role": "assistant", "kind": "text", "text": "ok" }]
                    }
                ]
            },
            {
                "external_id": "s4-sub",
                "title": "Hidden Subagent",
                "source_fingerprint": "fp-4",
                "updated_at": "2026-12-26T04:00:00Z",
                "execution_origin": "subagent",
                "user_visible": false,
                "turns": [
                    {
                        "external_id": "s4-t0",
                        "turn_index": 0,
                        "model": "gpt-5-flagship",
                        "started_at": "2026-12-26T04:00:00Z",
                        "user_text": "subagent $to-spec",
                        "parts": [{ "role": "assistant", "kind": "text", "text": "ok" }],
                        "skill_mentions": [
                            { "slug": "to-spec", "syntax_kind": "dollar", "raw_token": "$to-spec", "char_start": 9, "char_end": 17, "explicit_path": null }
                        ]
                    }
                ]
            }
        ]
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
        .expect("sync sessions");

    let pool = service.kernel().pool();
    insert_skill(
        pool,
        "git-a",
        "Repo A",
        "git_repo",
        true,
        "sk-to-spec-a",
        "to-spec",
        "/repos/a/to-spec",
    )
    .await;
    insert_skill(
        pool,
        "git-b",
        "Repo B",
        "git_repo",
        true,
        "sk-to-spec-b",
        "to-spec",
        "/repos/b/to-spec",
    )
    .await;
    insert_mount(pool, "tgt-host", ADAPTER_ID, "sk-to-spec-a").await;
    insert_skill(
        pool,
        "git-a",
        "Repo A",
        "git_repo",
        true,
        "sk-teach-a",
        "teach",
        "/repos/a/teach",
    )
    .await;
    insert_skill(
        pool,
        "git-b",
        "Repo B",
        "git_repo",
        true,
        "sk-teach-b",
        "teach",
        "/repos/b/teach",
    )
    .await;
    insert_skill(
        pool,
        "git-a",
        "Repo A",
        "git_repo",
        true,
        "sk-unused",
        "unused-skill",
        "/repos/a/unused-skill",
    )
    .await;

    // 1. Overview deduplication, ambiguity, unused & needs_remapping checks.
    let overview = service
        .conversations()
        .list_conversation_skill_invocation_overview(ConversationSkillInvocationOverviewParams {
            query: None,
            filter: None,
        })
        .await
        .unwrap();
    assert_eq!(overview.total_turn_invocations, 2);
    let by_id = |id: &str| overview.skills.iter().find(|s| s.skill_id == id).unwrap();
    assert_eq!(by_id("sk-to-spec-a").turn_count, 2);
    assert_eq!(by_id("sk-to-spec-a").session_count, 2);
    assert_eq!(by_id("sk-to-spec-b").turn_count, 0);
    assert_eq!(by_id("sk-teach-a").ambiguous_turn_count, 1);
    assert_eq!(by_id("sk-teach-b").ambiguous_turn_count, 1);
    assert_eq!(by_id("sk-unused").turn_count, 0);
    assert_eq!(overview.needs_remapping.len(), 1);
    assert_eq!(overview.total_needs_remapping, 1);
    assert_eq!(overview.needs_remapping[0].turn_count, 1);

    // 2. Reverse lookup for `sk-to-spec-a` returns 2 sessions; s1 turn 0 has mention_count = 2.
    let hits_page = service
        .conversations()
        .list_conversation_skill_invocation_sessions(ConversationSkillInvocationSessionsParams {
            skill_id: Some("sk-to-spec-a".to_string()),
            raw_path_key: None,
            include_ambiguous: true,
            query: None,
            limit: Some(10),
            offset: Some(0),
        })
        .await
        .unwrap();
    let hits = hits_page.items;
    let s1_id = canonical_session_id(&source_id, "s1");
    let s2_id = canonical_session_id(&source_id, "s2");
    assert_eq!(hits_page.total_sessions, 2);
    assert!(!hits_page.has_more);
    assert_eq!(hits_page.next_offset, None);
    assert_eq!(hits.len(), 2);
    assert_eq!(hits[0].session_id, s1_id);
    assert_eq!(hits[0].matched_turns[0].mention_count, 2);
    assert_eq!(
        hits[0].matched_turns[0].attribution_status,
        SkillInvocationResolutionStatus::Resolved
    );
    assert!(hits[0].matched_turns[0].prompt_preview.contains("$to-spec"));
    assert_eq!(hits[1].session_id, s2_id);

    // Verify pagination metadata (`total_sessions`, `has_more`, `next_offset`).
    let first_page = service
        .conversations()
        .list_conversation_skill_invocation_sessions(ConversationSkillInvocationSessionsParams {
            skill_id: Some("sk-to-spec-a".to_string()),
            raw_path_key: None,
            include_ambiguous: true,
            query: None,
            limit: Some(1),
            offset: Some(0),
        })
        .await
        .unwrap();
    assert_eq!(first_page.total_sessions, 2);
    assert!(first_page.has_more);
    assert_eq!(first_page.next_offset, Some(1));
    assert_eq!(first_page.items.len(), 1);
    assert_eq!(first_page.items[0].session_id, s1_id);

    let second_page = service
        .conversations()
        .list_conversation_skill_invocation_sessions(ConversationSkillInvocationSessionsParams {
            skill_id: Some("sk-to-spec-a".to_string()),
            raw_path_key: None,
            include_ambiguous: true,
            query: None,
            limit: Some(1),
            offset: first_page.next_offset,
        })
        .await
        .unwrap();
    assert_eq!(second_page.total_sessions, 2);
    assert!(!second_page.has_more);
    assert_eq!(second_page.next_offset, None);
    assert_eq!(second_page.items.len(), 1);
    assert_eq!(second_page.items[0].session_id, s2_id);

    // 3. Configure flagship model tag and verify `skill_ids × model_tag_ids` AND pagination!
    let tags = service
        .conversations()
        .upsert_model_tag(ModelTagUpsertInputDto {
            id: None,
            name: "Flagship".to_string(),
            color_tone: ModelTagTone::Primary,
        })
        .await
        .unwrap();
    let flagship_id = tags[0].id.clone();
    service
        .conversations()
        .set_model_tags("gpt-5-flagship".to_string(), vec![flagship_id.clone()])
        .await
        .unwrap();

    // `sk-to-spec-a` AND `Flagship` matches ONLY `s1`.
    let both = service
        .conversations()
        .list_conversation_sessions(ConversationSessionListParams {
            skill_ids: Some(vec!["sk-to-spec-a".to_string()]),
            model_tag_ids: Some(vec![flagship_id.clone()]),
            limit: Some(10),
            offset: Some(0),
            ..Default::default()
        })
        .await
        .unwrap();
    assert_eq!(both.len(), 1);
    assert_eq!(both[0].session.id, s1_id);

    // `sk-to-spec-b` (same slug, different source!) must NOT match `s1` or `s2`!
    let wrong_repo = service
        .conversations()
        .list_conversation_sessions(ConversationSessionListParams {
            skill_ids: Some(vec!["sk-to-spec-b".to_string()]),
            limit: Some(10),
            offset: Some(0),
            ..Default::default()
        })
        .await
        .unwrap();
    assert!(wrong_repo.is_empty());

    // Pagination over `sk-to-spec-a`: offset=1, limit=1 returns only `s2`.
    let page2 = service
        .conversations()
        .list_conversation_sessions(ConversationSessionListParams {
            skill_ids: Some(vec!["sk-to-spec-a".to_string()]),
            limit: Some(1),
            offset: Some(1),
            ..Default::default()
        })
        .await
        .unwrap();
    assert_eq!(page2.len(), 1);
    assert_eq!(page2[0].session.id, s2_id);

    // Multi-select `skill_ids` uses OR semantics (`sk-to-spec-a` OR `sk-unused` matches s1 & s2).
    let multi = service
        .conversations()
        .list_conversation_sessions(ConversationSessionListParams {
            skill_ids: Some(vec!["sk-to-spec-a".to_string(), "sk-unused".to_string()]),
            limit: Some(10),
            offset: Some(0),
            ..Default::default()
        })
        .await
        .unwrap();
    assert_eq!(multi.len(), 2);

    // Overview filter modes and `raw_path_key` reverse lookup + `include_ambiguous: false`.
    let unused_only = service
        .conversations()
        .list_conversation_skill_invocation_overview(ConversationSkillInvocationOverviewParams {
            query: None,
            filter: Some("unused".to_string()),
        })
        .await
        .unwrap();
    assert!(unused_only.skills.iter().any(|s| s.skill_id == "sk-unused"));
    assert!(!unused_only
        .skills
        .iter()
        .any(|s| s.skill_id == "sk-to-spec-a"));
    assert_eq!(unused_only.total_needs_remapping, 1);

    let remap_hits = service
        .conversations()
        .list_conversation_skill_invocation_sessions(ConversationSkillInvocationSessionsParams {
            skill_id: None,
            raw_path_key: Some(overview.needs_remapping[0].raw_path_key.clone()),
            include_ambiguous: true,
            query: None,
            limit: Some(10),
            offset: Some(0),
        })
        .await
        .unwrap()
        .items;
    assert_eq!(remap_hits.len(), 1);
    assert_eq!(remap_hits[0].session_id, s1_id);

    let teach_strict = service
        .conversations()
        .list_conversation_skill_invocation_sessions(ConversationSkillInvocationSessionsParams {
            skill_id: Some("sk-teach-a".to_string()),
            raw_path_key: None,
            include_ambiguous: false,
            query: None,
            limit: Some(10),
            offset: Some(0),
        })
        .await
        .unwrap()
        .items;
    assert!(teach_strict.is_empty());
}

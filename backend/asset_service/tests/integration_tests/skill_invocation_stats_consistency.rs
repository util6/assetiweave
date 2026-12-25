//! #540 [T04]: Cross-slice consistency test verifying that `SkillsService::get_skill_invocation_stats`
//! and `ConversationsService::list_conversation_skill_invocation_overview` produce 100% identical
//! deduplicated counts across duplicate mentions, hidden/subagent/system turns, ambiguous slugs,
//! and disabled sources.

use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

use asset_service::conversations::{
    ConversationAdapterLocalRegisterParams, ConversationAdapterPackageOrigin,
    ConversationSkillInvocationOverviewParams, ConversationSourceKind, ConversationStream,
    ConversationSyncMode, ConversationSyncParams,
};
use asset_service::{AppService, RuntimeRole};
use uuid::Uuid;

static HOME_LOCK: Mutex<()> = Mutex::new(());

struct TempHome {
    root: PathBuf,
    prev_home: Option<OsString>,
    prev_db: Option<OsString>,
    prev_state: Option<OsString>,
    _guard: MutexGuard<'static, ()>,
}

impl TempHome {
    fn new(prefix: &str) -> Self {
        let guard = HOME_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let root = std::env::temp_dir().join(format!("{prefix}-{}", Uuid::new_v4()));
        fs::create_dir_all(&root).unwrap();
        let prev_home = std::env::var_os("ASSETIWEAVE_HOME");
        let prev_db = std::env::var_os("ASSETIWEAVE_DB_PATH");
        let prev_state = std::env::var_os("SKILL_T04_STATE");
        std::env::set_var("ASSETIWEAVE_HOME", &root);
        std::env::set_var("ASSETIWEAVE_DB_PATH", root.join("test.sqlite"));
        Self {
            root,
            prev_home,
            prev_db,
            prev_state,
            _guard: guard,
        }
    }
}

impl Drop for TempHome {
    fn drop(&mut self) {
        match &self.prev_home {
            Some(v) => std::env::set_var("ASSETIWEAVE_HOME", v),
            None => std::env::remove_var("ASSETIWEAVE_HOME"),
        }
        match &self.prev_db {
            Some(v) => std::env::set_var("ASSETIWEAVE_DB_PATH", v),
            None => std::env::remove_var("ASSETIWEAVE_DB_PATH"),
        }
        match &self.prev_state {
            Some(v) => std::env::set_var("SKILL_T04_STATE", v),
            None => std::env::remove_var("SKILL_T04_STATE"),
        }
        let _ = fs::remove_dir_all(&self.root);
    }
}

const PACKAGE_ID: &str = "com.assetiweave.test-skill-t04";
const ADAPTER_ID: &str = "skill-t04-fixture";
const ADAPTER_SCRIPT: &str = r#"#!/usr/bin/env node
import fs from "node:fs";
const reqRaw = fs.readFileSync(0, "utf8").trim();
const req = reqRaw ? JSON.parse(reqRaw) : {};
const method = req.method || "";
const params = req.params || {};
const statePath = process.env.SKILL_T04_STATE;
const state = statePath && fs.existsSync(statePath) ? JSON.parse(fs.readFileSync(statePath, "utf8")) : { sessions: [] };
if (method === "probe") {
  process.stdout.write(JSON.stringify({ type: "complete", item: { revision: 1 } }) + "\n");
} else if (method === "list_sessions") {
  for (const s of state.sessions ?? []) {
    process.stdout.write(JSON.stringify({ type: "item", item: { kind: "session_descriptor", external_id: s.external_id, title: s.title, version_token: s.source_fingerprint ?? "v1" } }) + "\n");
  }
  process.stdout.write(JSON.stringify({ type: "complete", item: { session_count: (state.sessions ?? []).length, snapshot_complete: true } }) + "\n");
} else if (method === "read_session") {
  const matched = (state.sessions ?? []).filter((s) => !params.session_id || s.external_id === params.session_id);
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

    fs::create_dir_all(package_dir).unwrap();
    fs::write(
        package_dir.join("conversation-adapter-package.json"),
        format!(
            r#"{{"schema_version":1,"package_id":"{PACKAGE_ID}","name":"Skill T04 Fixture","version":"1.0.0","min_core_version":"0.1.0","record_kind":"session","adapter_manifest":"conversation-adapter.json","capabilities":["probe","list_sessions","read_session"],"runtime":{{"protocol":"stdio-ndjson-v1"}},"changelog":[]}}"#
        ),
    )
    .unwrap();
    fs::write(
        package_dir.join("conversation-adapter.json"),
        format!(
            r#"{{"schema_version":1,"id":"{ADAPTER_ID}","name":"Codex","version":"1.0.0","protocol_version":1,"projection_version":1,"command":["adapter.mjs"],"capabilities":["probe","list_sessions","read_session"],"input_kinds":["directory"]}}"#
        ),
    )
    .unwrap();
    let executable = package_dir.join("adapter.mjs");
    fs::write(&executable, ADAPTER_SCRIPT).unwrap();
    #[cfg(unix)]
    {
        let mut perms = fs::metadata(&executable).unwrap().permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&executable, perms).unwrap();
    }
}

async fn insert_skill(
    pool: &sqlx::SqlitePool,
    source_id: &str,
    origin_type: &str,
    enabled: bool,
    skill_id: &str,
    slug: &str,
) {
    let mut tx = asset_core::db::begin_immediate(pool).await.unwrap();
    sqlx::query(
        "INSERT OR IGNORE INTO skill_sources (id, name, origin_type, root_path, enabled, priority, created_at, updated_at) \
         VALUES (?1, ?1, ?2, '/tmp/root', ?3, 0, '2026-12-26T00:00:00Z', '2026-12-26T00:00:00Z')",
    )
    .bind(source_id)
    .bind(origin_type)
    .bind(i64::from(enabled))
    .execute(&mut *tx)
    .await
    .unwrap();
    sqlx::query(
        "INSERT OR REPLACE INTO skills (id, source_id, slug, name, relative_path, stored_path, entry_file, discovered_at, updated_at) \
         VALUES (?1, ?2, ?3, ?3, ?3, '/repos/' || ?1, ?3 || '/SKILL.md', '2026-12-26T00:00:00Z', '2026-12-26T00:00:00Z')",
    )
    .bind(skill_id)
    .bind(source_id)
    .bind(slug)
    .execute(&mut *tx)
    .await
    .unwrap();
    tx.commit().await.unwrap();
}

#[tokio::test]
async fn skills_stats_port_matches_conversations_overview_exactly() {
    let temp = TempHome::new("aiw-540-t04");
    let db_path = temp.root.join("test.sqlite");
    let package_dir = temp.root.join("pkg");
    let source_dir = temp.root.join("src");
    let state_path = temp.root.join("state.json");
    fs::create_dir_all(&source_dir).unwrap();
    write_adapter_package(&package_dir);
    std::env::set_var("SKILL_T04_STATE", &state_path);

    let host = AppService::bootstrap_runtime(db_path, RuntimeRole::Cli)
        .await
        .unwrap();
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
        .unwrap();
    service
        .conversations()
        .save_conversation_stream(&ConversationStream {
            id: "t04-src".to_string(),
            adapter_id: ADAPTER_ID.to_string(),
            name: "T04 Fixture".to_string(),
            kind: ConversationSourceKind::Directory,
            location: source_dir.to_string_lossy().to_string(),
            config_json: None,
            created_at: "2026-12-26T00:00:00Z".to_string(),
            updated_at: "2026-12-26T00:00:00Z".to_string(),
        })
        .await
        .unwrap();

    let state = serde_json::json!({
        "sessions": [
            {
                "external_id": "s1",
                "title": "Main",
                "source_fingerprint": "fp-1",
                "user_visible": true,
                "turns": [
                    {
                        "external_id": "t0",
                        "turn_index": 0,
                        "started_at": "2026-12-26T03:00:00Z",
                        "user_text": "$to-spec and $to-spec plus $teach and /compact",
                        "parts": [{ "role": "assistant", "kind": "text", "text": "ok" }],
                        "skill_mentions": [
                            { "slug": "to-spec", "syntax_kind": "dollar", "raw_token": "$to-spec", "char_start": 0, "char_end": 8, "explicit_path": null },
                            { "slug": "to-spec", "syntax_kind": "dollar", "raw_token": "$to-spec", "char_start": 13, "char_end": 21, "explicit_path": null },
                            { "slug": "teach", "syntax_kind": "dollar", "raw_token": "$teach", "char_start": 27, "char_end": 33, "explicit_path": null },
                            { "slug": "compact", "syntax_kind": "slash", "raw_token": "/compact", "char_start": 38, "char_end": 46, "explicit_path": null }
                        ]
                    },
                    {
                        "external_id": "t-sys",
                        "turn_index": 1,
                        "prompt_kind": "system",
                        "started_at": "2026-12-26T03:01:00Z",
                        "user_text": "$unused",
                        "parts": [{ "role": "assistant", "kind": "text", "text": "sys" }],
                        "skill_mentions": [
                            { "slug": "unused", "syntax_kind": "dollar", "raw_token": "$unused", "char_start": 0, "char_end": 7, "explicit_path": null }
                        ]
                    }
                ]
            },
            {
                "external_id": "s-sub",
                "title": "Sub",
                "source_fingerprint": "fp-2",
                "execution_origin": "subagent",
                "user_visible": false,
                "turns": [
                    {
                        "external_id": "sub-t0",
                        "turn_index": 0,
                        "started_at": "2026-12-26T04:00:00Z",
                        "user_text": "$to-spec",
                        "parts": [{ "role": "assistant", "kind": "text", "text": "ok" }],
                        "skill_mentions": [
                            { "slug": "to-spec", "syntax_kind": "dollar", "raw_token": "$to-spec", "char_start": 0, "char_end": 8, "explicit_path": null }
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
            source_id: Some("t04-src".to_string()),
            adapter_id: None,
            record_kind: Some("session".to_string()),
            mode: ConversationSyncMode::Incremental,
            dry_run: false,
        })
        .await
        .unwrap();

    let pool = service.kernel().pool();
    insert_skill(pool, "git-a", "git_repo", true, "sk-to-spec", "to-spec").await;
    insert_skill(pool, "git-a", "git_repo", true, "sk-teach-a", "teach").await;
    insert_skill(pool, "git-b", "git_repo", true, "sk-teach-b", "teach").await;
    insert_skill(pool, "git-a", "git_repo", true, "sk-unused", "unused").await;
    insert_skill(
        pool,
        "disabled",
        "app_import",
        false,
        "sk-compact",
        "compact",
    )
    .await;

    let conv_overview = service
        .conversations()
        .list_conversation_skill_invocation_overview(ConversationSkillInvocationOverviewParams {
            query: None,
            filter: None,
        })
        .await
        .unwrap();
    let skill_stats = service.skills().get_skill_invocation_stats().await.unwrap();

    assert_eq!(
        skill_stats.total_turn_invocations,
        conv_overview.total_turn_invocations
    );
    assert_eq!(
        skill_stats.total_invoked_skills,
        conv_overview.total_invoked_skills
    );
    assert_eq!(skill_stats.by_skill_id.len(), conv_overview.skills.len());
    for row in &conv_overview.skills {
        let entry = skill_stats.by_skill_id.get(&row.skill_id).unwrap();
        assert_eq!(entry.turn_count, row.turn_count);
        assert_eq!(entry.session_count, row.session_count);
        assert_eq!(entry.ambiguous_turn_count, row.ambiguous_turn_count);
        assert_eq!(entry.last_invoked_at, row.last_invoked_at);
    }
    assert!(!skill_stats.by_skill_id.contains_key("sk-compact"));
    assert_eq!(skill_stats.by_skill_id["sk-to-spec"].turn_count, 1);
    assert_eq!(
        skill_stats.by_skill_id["sk-teach-a"].ambiguous_turn_count,
        1
    );
    assert_eq!(
        skill_stats.by_skill_id["sk-teach-b"].ambiguous_turn_count,
        1
    );
    assert_eq!(skill_stats.by_skill_id["sk-unused"].turn_count, 0);
}

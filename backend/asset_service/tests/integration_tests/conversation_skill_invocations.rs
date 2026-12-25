//! #535 [T01]: End-to-end `AppService` integration tests for `conversation_skill_invocations`.

#![cfg(unix)]

use asset_service::conversations::{
    derive_session_id_parts, import_web_record_sessions_sqlx, upsert_birth_certificate_sqlx_tx,
    ConversationAdapterLocalRegisterParams, ConversationAdapterPackageOrigin,
    ConversationBirthCertificate, ConversationRecordKind, ConversationSessionGetParams,
    ConversationSourceKind, ConversationStream, ConversationSyncMode, ConversationSyncParams,
    NormalizedConversationPart, NormalizedConversationSession, NormalizedConversationTurn,
    NormalizedSkillMention, BIRTH_DISPOSITION_HIDE,
};
use asset_service::{AppService, RuntimeRole};
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use uuid::Uuid;

static HOME_LOCK: Mutex<()> = Mutex::new(());

struct TempHome {
    root: PathBuf,
    previous_home: Option<OsString>,
    previous_state: Option<OsString>,
    previous_policy: Option<OsString>,
    _guard: MutexGuard<'static, ()>,
}

impl TempHome {
    fn new(label: &str) -> Self {
        let guard = HOME_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let root = std::env::temp_dir().join(format!("aiw-535-{label}-{}", Uuid::new_v4()));
        fs::create_dir_all(root.join("home")).expect("create temp home");
        let previous_home = std::env::var_os("ASSETIWEAVE_HOME");
        let previous_state = std::env::var_os("AIW_535_STATE");
        let previous_policy = std::env::var_os("AIW_535_POLICY_MODULE");
        std::env::set_var("ASSETIWEAVE_HOME", root.join("home"));
        Self {
            root,
            previous_home,
            previous_state,
            previous_policy,
            _guard: guard,
        }
    }

    fn root(&self) -> &Path {
        &self.root
    }

    fn set_env(&self, state_path: &Path) {
        let policy_path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../builtin-assets/adapters/common/payload-policy.mjs")
            .canonicalize()
            .expect("resolve common payload-policy.mjs");
        std::env::set_var("AIW_535_STATE", state_path);
        std::env::set_var("AIW_535_POLICY_MODULE", policy_path);
    }
}

impl Drop for TempHome {
    fn drop(&mut self) {
        restore_env("ASSETIWEAVE_HOME", self.previous_home.take());
        restore_env("AIW_535_STATE", self.previous_state.take());
        restore_env("AIW_535_POLICY_MODULE", self.previous_policy.take());
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn restore_env(key: &str, value: Option<OsString>) {
    match value {
        Some(v) => std::env::set_var(key, v),
        None => std::env::remove_var(key),
    }
}

const ADAPTER_ID: &str = "skill-invocations-fixture";
const PACKAGE_ID: &str = "com.util6.skill-invocations-fixture";

const ADAPTER_SCRIPT: &str = r#"#!/usr/bin/env node
import { readFileSync } from "node:fs";
import { pathToFileURL } from "node:url";

const reqRaw = readFileSync(0, "utf8").trim();
const req = reqRaw ? JSON.parse(reqRaw) : {};
const statePath = process.env.AIW_535_STATE;
const policyUrl = pathToFileURL(process.env.AIW_535_POLICY_MODULE).href;
const { normalizeSessionPayload } = await import(policyUrl);
const state = statePath ? JSON.parse(readFileSync(statePath, "utf8")) : { sessions: [] };

if (req.method === "probe") {
  process.stdout.write(JSON.stringify({ type: "complete", item: { revision: 1 } }) + "\n");
} else if (req.method === "list_sessions") {
  const sessions = state.sessions ?? [];
  for (const session of sessions) {
    process.stdout.write(JSON.stringify({
      type: "item",
      item: {
        kind: "session_descriptor",
        external_id: session.external_id,
        title: session.title,
        version_token: session.source_fingerprint ?? "v1",
      },
    }) + "\n");
  }
  process.stdout.write(JSON.stringify({
    type: "complete",
    item: { session_count: sessions.length, snapshot_complete: true },
  }) + "\n");
} else if (req.method === "read_session") {
  const wanted = req.params?.session_id ?? null;
  const matched = (state.sessions ?? []).filter((s) => !wanted || s.external_id === wanted);
  for (const rawSession of matched) {
    const session = structuredClone(rawSession);
    if (!state.skip_policy) {
      normalizeSessionPayload(session);
    }
    process.stdout.write(JSON.stringify({
      type: "item",
      item: { kind: "session", session },
    }) + "\n");
  }
  process.stdout.write(JSON.stringify({
    type: "complete",
    item: { session_count: matched.length },
  }) + "\n");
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
  "name": "Skill Invocations Fixture",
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
  "name": "Skill Invocations Fixture",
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
    fs::write(&state_path, r#"{"sessions":[]}"#).expect("init state");
    temp.set_env(&state_path);

    let runtime = AppService::bootstrap_runtime(db_path, RuntimeRole::Cli)
        .await
        .expect("bootstrap runtime");
    let service = AppService::from_runtime(&runtime);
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
        .expect("register fixture adapter");
    let source_id = "src-535".to_string();
    let now = "2026-12-26T00:00:00Z".to_string();
    service
        .conversations()
        .save_conversation_stream(&ConversationStream {
            id: source_id.clone(),
            adapter_id: ADAPTER_ID.to_string(),
            name: "Fixture Source".to_string(),
            kind: ConversationSourceKind::Directory,
            location: source_dir.to_string_lossy().to_string(),
            config_json: None,
            created_at: now.clone(),
            updated_at: now,
        })
        .await
        .expect("save stream");
    (service, state_path, source_id)
}

async fn run_sync(service: &AppService, source_id: &str, mode: ConversationSyncMode) {
    service
        .conversations()
        .sync_conversations(ConversationSyncParams {
            source_id: Some(source_id.to_string()),
            adapter_id: None,
            record_kind: Some("session".to_string()),
            mode,
            dry_run: false,
        })
        .await
        .expect("sync conversations");
}

#[tokio::test]
async fn app_service_persists_human_skill_invocations_and_excludes_non_eligible_records() {
    let temp = TempHome::new("persist");
    let (service, state_path, source_id) = setup_app(&temp).await;

    let prompt_0 = "请用 $to-spec 再用 $to-spec，还有@skill:implement-spec#286 和 /tdd。";
    let prompt_1 = "前置😀 $session-exporter 归档";
    let skill_path = "/Users/test/.codex/skills/session-exporter/SKILL.md";

    let state = serde_json::json!({
        "sessions": [
            {
                "external_id": "main-1",
                "title": "Main Session",
                "source_fingerprint": "fp-1",
                "user_visible": true,
                "turns": [
                    {
                        "external_id": "t0",
                        "turn_index": 0,
                        "user_text": prompt_0,
                        "parts": [{ "role": "assistant", "kind": "text", "text": "收到" }]
                    },
                    {
                        "external_id": "t1",
                        "turn_index": 1,
                        "user_text": prompt_1,
                        "skill_mentions": [{
                            "slug": "session-exporter",
                            "syntax_kind": "codex_link",
                            "raw_token": "$session-exporter",
                            "explicit_path": skill_path
                        }],
                        "parts": [{ "role": "assistant", "kind": "text", "text": "已完成" }]
                    },
                    {
                        "external_id": "t2",
                        "turn_index": 2,
                        "prompt_kind": "system",
                        "user_text": "系统通知 /tdd $to-spec",
                        "parts": [{ "role": "assistant", "kind": "text", "text": "忽略" }]
                    },
                    {
                        "external_id": "t3",
                        "turn_index": 3,
                        "turn_kind": "subagent",
                        "user_text": "子代理调用 /tdd $to-spec",
                        "parts": [{ "role": "assistant", "kind": "text", "text": "忽略" }]
                    }
                ]
            },
            {
                "external_id": "hidden-1",
                "title": "Hidden Subagent Session",
                "source_fingerprint": "fp-h1",
                "user_visible": false,
                "execution_origin": "subagent",
                "turns": [
                    {
                        "external_id": "ht0",
                        "turn_index": 0,
                        "user_text": "隐藏子会话 /tdd $to-spec",
                        "parts": [{ "role": "assistant", "kind": "text", "text": "忽略" }]
                    }
                ]
            }
        ]
    });
    fs::write(&state_path, serde_json::to_string(&state).unwrap()).unwrap();
    run_sync(&service, &source_id, ConversationSyncMode::Incremental).await;

    let main_id = canonical_session_id(&source_id, "main-1");
    let hidden_id = canonical_session_id(&source_id, "hidden-1");

    // Verify QA prompt remains pure without any injected path markdown.
    let detail = service
        .conversations()
        .get_conversation_session(ConversationSessionGetParams {
            session_id: main_id.clone(),
            roles: None,
        })
        .await
        .expect("load session detail");
    assert_eq!(detail.turns[0].turn.prompt, prompt_0);
    assert_eq!(detail.turns[1].turn.prompt, prompt_1);
    assert!(!detail.turns[1].turn.prompt.contains(skill_path));

    let invocations = service
        .conversations()
        .list_session_skill_invocations(&main_id)
        .await
        .expect("list invocations");
    assert_eq!(invocations.len(), 5);
    assert_eq!(
        invocations
            .iter()
            .map(|r| (
                r.turn_index,
                r.occurrence_index,
                r.skill_slug.as_str(),
                r.syntax_kind.as_str(),
                r.raw_skill_path.as_deref()
            ))
            .collect::<Vec<_>>(),
        vec![
            (0, 0, "to-spec", "dollar", None),
            (0, 1, "to-spec", "dollar", None),
            (0, 2, "implement-spec", "at_skill", None),
            (0, 3, "tdd", "slash", None),
            (1, 0, "session-exporter", "codex_link", Some(skill_path)),
        ]
    );
    // Check UTF-16 slice alignment including emoji in turn 1.
    let t1_utf16: Vec<u16> = prompt_1.encode_utf16().collect();
    let start = invocations[4].char_start.unwrap() as usize;
    let end = invocations[4].char_end.unwrap() as usize;
    assert_eq!(
        String::from_utf16(&t1_utf16[start..end]).unwrap(),
        "$session-exporter"
    );

    // Hidden session must store zero rows.
    assert!(service
        .conversations()
        .list_session_skill_invocations(&hidden_id)
        .await
        .unwrap()
        .is_empty());

    // Web record sessions must never write into conversation_skill_invocations.
    let web_source = ConversationStream {
        id: "web-src-535".to_string(),
        adapter_id: "chatgpt-web".to_string(),
        name: "Web Source".to_string(),
        kind: ConversationSourceKind::Directory,
        location: temp.root().to_string_lossy().to_string(),
        config_json: None,
        created_at: "2026-12-26T00:00:00Z".to_string(),
        updated_at: "2026-12-26T00:00:00Z".to_string(),
    };
    let mut web_turn = NormalizedConversationTurn::positional(0, "网页提问 $to-spec /tdd");
    web_turn.skill_mentions.push(NormalizedSkillMention {
        slug: "to-spec".to_string(),
        syntax_kind: "dollar".to_string(),
        raw_token: Some("$to-spec".to_string()),
        char_start: Some(5),
        char_end: Some(13),
        explicit_path: None,
    });
    web_turn.parts.push(NormalizedConversationPart {
        role: asset_service::conversations::ConversationPartRole::Assistant,
        kind: asset_service::conversations::ConversationPartKind::Text,
        text: Some("网页回答".to_string()),
        language: None,
        command: None,
        cwd: None,
        status: None,
        exit_code: None,
        command_label: None,
        source_execution_id: None,
        content_card: None,
        metadata_json: None,
    });
    let web_session = NormalizedConversationSession {
        external_id: "web-1".to_string(),
        title: Some("Web".to_string()),
        source_fingerprint: Some("wfp-1".to_string()),
        turns: vec![web_turn],
        ..Default::default()
    };
    import_web_record_sessions_sqlx(service.kernel().pool(), &web_source, &[web_session], false)
        .await
        .expect("import web record");
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM conversation_skill_invocations")
        .fetch_one(service.kernel().pool())
        .await
        .unwrap();
    assert_eq!(count, 5, "web record must not insert skill invocations");
}

#[tokio::test]
async fn app_service_incremental_sync_force_reparse_and_birth_certificate_hide() {
    let temp = TempHome::new("lifecycle");
    let (service, state_path, source_id) = setup_app(&temp).await;
    let main_id = canonical_session_id(&source_id, "life-1");

    // 1. Initial sync with skip_policy = true (simulates legacy session missing skill_mentions).
    let state_v1 = serde_json::json!({
        "skip_policy": true,
        "sessions": [{
            "external_id": "life-1",
            "title": "Lifecycle",
            "source_fingerprint": "fp-1",
            "user_visible": true,
            "turns": [
                {
                    "external_id": "t0",
                    "turn_index": 0,
                    "user_text": "使用 /tdd 写测试",
                    "parts": [{ "role": "assistant", "kind": "text", "text": "好的" }]
                },
                {
                    "external_id": "t1",
                    "turn_index": 1,
                    "user_text": "使用 $to-spec 写规格",
                    "parts": [{ "role": "assistant", "kind": "text", "text": "好的" }]
                }
            ]
        }]
    });
    fs::write(&state_path, serde_json::to_string(&state_v1).unwrap()).unwrap();
    run_sync(&service, &source_id, ConversationSyncMode::Incremental).await;
    assert!(service
        .conversations()
        .list_session_skill_invocations(&main_id)
        .await
        .unwrap()
        .is_empty());

    // 2. Full sync (force_reparse) backfills invocations even when content_hash is unchanged.
    let state_v1_with_policy = serde_json::json!({
        "skip_policy": false,
        "sessions": state_v1["sessions"]
    });
    fs::write(
        &state_path,
        serde_json::to_string(&state_v1_with_policy).unwrap(),
    )
    .unwrap();
    run_sync(&service, &source_id, ConversationSyncMode::Full).await;
    let after_full = service
        .conversations()
        .list_session_skill_invocations(&main_id)
        .await
        .unwrap();
    assert_eq!(after_full.len(), 2);
    assert_eq!(after_full[0].skill_slug, "tdd");
    assert_eq!(after_full[1].skill_slug, "to-spec");

    // 3. Incremental sync truncates turn 1 and keeps turn 0, then appends turn 2.
    let state_v2 = serde_json::json!({
        "sessions": [{
            "external_id": "life-1",
            "title": "Lifecycle",
            "source_fingerprint": "fp-2",
            "user_visible": true,
            "turns": [
                {
                    "external_id": "t0",
                    "turn_index": 0,
                    "user_text": "使用 /tdd 写测试",
                    "parts": [{ "role": "assistant", "kind": "text", "text": "好的" }]
                },
                {
                    "external_id": "t1b",
                    "turn_index": 1,
                    "user_text": "改为 @skill:implement-spec 推进",
                    "parts": [{ "role": "assistant", "kind": "text", "text": "明白" }]
                }
            ]
        }]
    });
    fs::write(&state_path, serde_json::to_string(&state_v2).unwrap()).unwrap();
    run_sync(&service, &source_id, ConversationSyncMode::Incremental).await;
    let after_inc = service
        .conversations()
        .list_session_skill_invocations(&main_id)
        .await
        .unwrap();
    assert_eq!(
        after_inc
            .iter()
            .map(|r| (r.turn_index, r.skill_slug.as_str()))
            .collect::<Vec<_>>(),
        vec![(0, "tdd"), (1, "implement-spec")]
    );

    // 4. Birth certificate hides session; resync cleans lingering skill invocation rows.
    let mut tx = asset_core::db::begin_immediate(service.kernel().pool())
        .await
        .unwrap();
    upsert_birth_certificate_sqlx_tx(
        &mut tx,
        &ConversationBirthCertificate {
            adapter_id: ADAPTER_ID.to_string(),
            external_id: "life-1".to_string(),
            instance_id: "inst-1".to_string(),
            origin: "internal_memory".to_string(),
            execution_purpose: Some("memory".to_string()),
            disposition: BIRTH_DISPOSITION_HIDE.to_string(),
            created_at: "2026-12-26T00:05:00Z".to_string(),
        },
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();

    let state_v3 = serde_json::json!({
        "sessions": [{
            "external_id": "life-1",
            "title": "Lifecycle",
            "source_fingerprint": "fp-3",
            "user_visible": true,
            "turns": state_v2["sessions"][0]["turns"]
        }]
    });
    fs::write(&state_path, serde_json::to_string(&state_v3).unwrap()).unwrap();
    run_sync(&service, &source_id, ConversationSyncMode::Incremental).await;

    assert!(service
        .conversations()
        .list_session_skill_invocations(&main_id)
        .await
        .unwrap()
        .is_empty());

    // 5. Visibility flip (false -> true) with unchanged content_hash repopulates invocations.
    let state_v4 = serde_json::json!({
        "sessions": [{
            "external_id": "flip-1",
            "title": "Flip visibility",
            "source_fingerprint": "flip-fp-1",
            "user_visible": false,
            "turns": [
                {
                    "external_id": "ft0",
                    "turn_index": 0,
                    "user_text": "先用 $tdd 写测试",
                    "parts": [{ "role": "assistant", "kind": "text", "text": "好的" }]
                }
            ]
        }]
    });
    fs::write(&state_path, serde_json::to_string(&state_v4).unwrap()).unwrap();
    run_sync(&service, &source_id, ConversationSyncMode::Incremental).await;
    let flip_id = canonical_session_id(&source_id, "flip-1");
    assert!(service
        .conversations()
        .list_session_skill_invocations(&flip_id)
        .await
        .unwrap()
        .is_empty());

    let state_v5 = serde_json::json!({
        "sessions": [{
            "external_id": "flip-1",
            "title": "Flip visibility",
            "source_fingerprint": "flip-fp-2",
            "user_visible": true,
            "turns": state_v4["sessions"][0]["turns"]
        }]
    });
    fs::write(&state_path, serde_json::to_string(&state_v5).unwrap()).unwrap();
    run_sync(&service, &source_id, ConversationSyncMode::Incremental).await;
    let flipped = service
        .conversations()
        .list_session_skill_invocations(&flip_id)
        .await
        .unwrap();
    assert_eq!(flipped.len(), 1);
    assert_eq!(flipped[0].skill_slug, "tdd");

    // 6. force_reparse with identical source_fingerprint yielding fewer turns preserves tail invocations.
    let state_v6 = serde_json::json!({
        "sessions": [{
            "external_id": "tail-1",
            "title": "Tail preserve",
            "source_fingerprint": "tail-fp-1",
            "user_visible": true,
            "turns": [
                {
                    "external_id": "tt0",
                    "turn_index": 0,
                    "user_text": "第0轮 /tdd",
                    "parts": [{ "role": "assistant", "kind": "text", "text": "ok0" }]
                },
                {
                    "external_id": "tt1",
                    "turn_index": 1,
                    "user_text": "第1轮 $to-spec",
                    "parts": [{ "role": "assistant", "kind": "text", "text": "ok1" }]
                }
            ]
        }]
    });
    fs::write(&state_path, serde_json::to_string(&state_v6).unwrap()).unwrap();
    run_sync(&service, &source_id, ConversationSyncMode::Incremental).await;
    let tail_id = canonical_session_id(&source_id, "tail-1");
    let before_tail = service
        .conversations()
        .list_session_skill_invocations(&tail_id)
        .await
        .unwrap();
    assert_eq!(before_tail.len(), 2);

    let state_v7 = serde_json::json!({
        "sessions": [{
            "external_id": "tail-1",
            "title": "Tail preserve",
            "source_fingerprint": "tail-fp-1",
            "user_visible": true,
            "turns": [
                {
                    "external_id": "tt0",
                    "turn_index": 0,
                    "user_text": "第0轮 /tdd 更新",
                    "parts": [{ "role": "assistant", "kind": "text", "text": "ok0" }]
                }
            ]
        }]
    });
    fs::write(&state_path, serde_json::to_string(&state_v7).unwrap()).unwrap();
    run_sync(&service, &source_id, ConversationSyncMode::Full).await;
    let after_tail = service
        .conversations()
        .list_session_skill_invocations(&tail_id)
        .await
        .unwrap();
    assert_eq!(
        after_tail
            .iter()
            .map(|r| (r.turn_index, r.skill_slug.as_str()))
            .collect::<Vec<_>>(),
        vec![(0, "tdd"), (1, "to-spec")]
    );
}

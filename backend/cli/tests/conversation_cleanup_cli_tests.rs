use std::collections::BTreeSet;
use std::path::Path;

use assert_cmd::Command;
use asset_core::application::AppService;
use asset_core::domain::memory::{MemoryTreeNode, NodeStatus, ProjectMemoryState, TopicTree};
use asset_core::domain::{
    stable_id, ConversationSource, ConversationSourceKind, ConversationSyncMode,
    NormalizedConversationSession, NormalizedConversationTurn,
};
use asset_core::infrastructure::runtime::RuntimeRole;
use asset_core::store::{
    import_conversation_sessions_advanced_sqlx, upsert_conversation_source_sqlx,
};
use serde_json::{json, Value};
use tempfile::TempDir;

const SOURCE_ID: &str = "source-cleanup-cli";
const CLAIMED_NATIVE_ID: &str = "22222222-2222-2222-2222-222222222222";

struct Seeded {
    /// external_id -> normalized session id
    session_ids: std::collections::HashMap<String, String>,
}

fn aiwc(home: &Path) -> Command {
    let mut command = Command::cargo_bin("aiwc").expect("aiwc binary is built");
    command
        .env("HOME", home)
        .env("ASSETIWEAVE_DB_PATH", home.join("app.db"))
        .env("ASSETIWEAVE_MEMORY_ROOT", home.join("memories"));
    command
}

fn run_json(home: &Path, args: &[&str]) -> Value {
    let assert = aiwc(home).args(args).assert().success();
    let output = String::from_utf8(assert.get_output().stdout.clone()).unwrap();
    serde_json::from_str(&output).unwrap_or_else(|error| panic!("invalid json: {error}\n{output}"))
}

fn session(external_id: &str, prompt: &str) -> NormalizedConversationSession {
    NormalizedConversationSession {
        external_id: external_id.to_string(),
        title: Some(format!("session {external_id}")),
        turns: vec![NormalizedConversationTurn {
            turn_index: 0,
            prompt: prompt.to_string(),
            parts: Vec::new(),
            ..Default::default()
        }],
        ..Default::default()
    }
}

fn tool_part_session(external_id: &str, prompt: &str) -> NormalizedConversationSession {
    let mut session = session(external_id, prompt);
    session.turns[0].parts = vec![serde_json::from_value(json!({
        "role": "tool",
        "kind": "command",
        "command": "ls -la",
        "text": "tool output",
    }))
    .expect("tool part")];
    session
}

async fn seed(home: &Path) -> Seeded {
    let runtime = AppService::bootstrap_runtime(home.join("app.db"), RuntimeRole::OneShot)
        .await
        .expect("bootstrap isolated runtime");
    let service = AppService::from_runtime(&runtime);
    let tenant_id = service.tenant_id().to_string();
    let now = "2026-11-30T00:00:00Z".to_string();
    let source = ConversationSource {
        id: SOURCE_ID.to_string(),
        adapter_id: "codex".to_string(),
        name: "cleanup cli source".to_string(),
        kind: ConversationSourceKind::Directory,
        location: "/tmp/cleanup-cli-sessions".to_string(),
        config_json: None,
        enabled: true,
        last_synced_at: None,
        last_sync_status: None,
        created_at: now.clone(),
        updated_at: now.clone(),
    };
    upsert_conversation_source_sqlx(service.pool(), &tenant_id, &source)
        .await
        .expect("seed source");

    let parent_id = stable_id("conversation-session", &[SOURCE_ID, "noise-with-subagent"]);
    let mut child = session("noise-with-subagent:subagent:child", "child work");
    child.execution_origin = Some("subagent".to_string());
    child.execution_purpose = Some(json!({ "parent_session_id": parent_id }).to_string());
    child.user_visible = Some(false);

    let mut memory_node_state = ProjectMemoryState::new("demo-project");

    let sessions = vec![
        session("normal", "refactor the parser module"),
        session("noise-hi", "hi"),
        tool_part_session("noise-with-tool", "hi"),
        session("noise-with-subagent", "hi"),
        session("memory-noise", "ping"),
        child,
    ];
    // 首轮导入全部会话（含随后要转为 missing 的僵尸与迁移残留）。
    let mut first = sessions.clone();
    first.push(session("zombie", "old question"));
    first.push(session(CLAIMED_NATIVE_ID, "old native question"));
    let discovered_all: BTreeSet<String> = first
        .iter()
        .map(|session| session.external_id.clone())
        .collect();
    import_conversation_sessions_advanced_sqlx(
        service.pool(),
        &tenant_id,
        &source,
        &first,
        Some(&discovered_all),
        Vec::new(),
        Vec::new(),
        None,
        None,
        0,
        None,
        ConversationSyncMode::Full,
        false,
        None,
        &mut |_, _| {},
    )
    .await
    .expect("first import");

    // 第二轮全量对账不再发现僵尸与迁移残留 → 它们转为 missing。
    let discovered_visible: BTreeSet<String> = sessions
        .iter()
        .map(|session| session.external_id.clone())
        .collect();
    import_conversation_sessions_advanced_sqlx(
        service.pool(),
        &tenant_id,
        &source,
        &sessions,
        Some(&discovered_visible),
        Vec::new(),
        Vec::new(),
        None,
        None,
        0,
        None,
        ConversationSyncMode::Full,
        false,
        None,
        &mut |_, _| {},
    )
    .await
    .expect("second import");

    let memory_session_id = stable_id("conversation-session", &[SOURCE_ID, "memory-noise"]);
    let mut tree = TopicTree::new("topic-1", "Demo topic");
    tree.insert_node(
        MemoryTreeNode {
            id: format!(
                "{}#T0",
                asset_core::domain::conversation_id_fragment(&memory_session_id)
            ),
            parent_id: None,
            topic_id: "topic-1".to_string(),
            summary: "remembered ping".to_string(),
            status: NodeStatus::Completed,
            source_session_id: memory_session_id.clone(),
            turn_index: 0,
            turn_started_at: None,
            created_at: now.clone(),
            updated_at: now.clone(),
        },
        true,
    );
    memory_node_state
        .topic_trees
        .insert("topic-1".to_string(), tree);
    service
        .memory_storage()
        .write_project_state_atomic("demo-project", &memory_node_state)
        .expect("write memory state");

    let session_ids = [
        "normal",
        "noise-hi",
        "noise-with-tool",
        "noise-with-subagent",
        "memory-noise",
        "zombie",
        CLAIMED_NATIVE_ID,
    ]
    .into_iter()
    .map(|external_id| {
        (
            external_id.to_string(),
            stable_id("conversation-session", &[SOURCE_ID, external_id]),
        )
    })
    .collect();

    drop(service);
    drop(runtime);

    Seeded { session_ids }
}

#[tokio::test]
async fn candidates_json_contract_and_category_accuracy() {
    let home = TempDir::new().expect("temp home");
    let seeded = seed(home.path()).await;

    let json = run_json(
        home.path(),
        &[
            "conversation",
            "data",
            "candidates",
            "--format",
            "json",
            "--claimed-native-id",
            CLAIMED_NATIVE_ID,
        ],
    );
    assert_eq!(json["ok"], true, "{json}");
    let data = &json["data"];
    assert_eq!(data["schema_version"], 1);
    assert_eq!(data["stale_grace_days"], 14);
    assert_eq!(data["low_value_max_turns"], 1);
    assert_eq!(data["low_value_max_chars"], 8);
    assert_eq!(data["low_value_max_bytes"], 4096);
    assert_eq!(data["summary"]["category_counts"]["missing_migrated"], 1);
    assert_eq!(data["summary"]["category_counts"]["missing_stale"], 0);
    assert_eq!(
        data["summary"]["category_counts"]["low_value_noise"], 2,
        "{json}"
    );
    assert_eq!(data["summary"]["protected_count"], 1);

    let items = data["items"].as_array().expect("items array");
    let find = |external_id: &str| {
        items
            .iter()
            .find(|item| item["external_id"] == external_id)
            .unwrap_or_else(|| panic!("missing candidate {external_id}: {json}"))
    };

    let migrated = find(CLAIMED_NATIVE_ID);
    assert_eq!(migrated["category"], "missing_migrated");
    assert_eq!(migrated["missing"], true);
    assert_eq!(migrated["protected"], false);
    for field in [
        "session_id",
        "short_id",
        "external_id",
        "title",
        "source_id",
        "adapter_id",
        "first_prompt",
        "turn_count",
        "estimated_bytes",
        "execution_origin",
        "memory_referenced",
        "protected",
    ] {
        assert!(
            migrated.get(field).is_some(),
            "missing field {field}: {migrated}"
        );
    }
    assert_eq!(
        migrated["session_id"].as_str(),
        seeded
            .session_ids
            .get(CLAIMED_NATIVE_ID)
            .map(String::as_str)
    );

    let memory_noise = find("memory-noise");
    assert_eq!(memory_noise["category"], "low_value_noise");
    assert_eq!(memory_noise["protected"], true);
    assert_eq!(memory_noise["memory_referenced"], true);
    assert_eq!(memory_noise["first_prompt"], "ping");

    let noise = find("noise-hi");
    assert_eq!(noise["category"], "low_value_noise");
    assert_eq!(noise["protected"], false);

    // 有工具执行与派生子代理的单轮会话不是噪声。
    assert!(items
        .iter()
        .all(|item| item["external_id"] != "noise-with-tool"));
    assert!(items
        .iter()
        .all(|item| item["external_id"] != "noise-with-subagent"));
    assert!(items.iter().all(|item| item["external_id"] != "normal"));

    // 宽限期收紧到 0 后，僵尸会话进入 missing_stale。
    let stale = run_json(
        home.path(),
        &[
            "conversation",
            "data",
            "candidates",
            "--format",
            "json",
            "--category",
            "missing_stale",
            "--stale-grace-days",
            "0",
        ],
    );
    assert_eq!(
        stale["data"]["summary"]["category_counts"]["missing_stale"],
        2
    );
    assert!(
        stale["data"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["external_id"] == "zombie"),
        "{stale}"
    );

    // 未传认领集合时绝不允许凭空产生 missing_migrated。
    let without_claims = run_json(
        home.path(),
        &[
            "conversation",
            "data",
            "candidates",
            "--format",
            "json",
            "--category",
            "missing_migrated",
        ],
    );
    assert_eq!(without_claims["data"]["total_count"], 0);
}

#[tokio::test]
async fn candidates_table_smoke_and_parameter_validation() {
    let home = TempDir::new().expect("temp home");
    seed(home.path()).await;

    let assert = aiwc(home.path())
        .args([
            "conversation",
            "data",
            "candidates",
            "--claimed-native-id",
            CLAIMED_NATIVE_ID,
        ])
        .assert()
        .success();
    let stdout = String::from_utf8(assert.get_output().stdout.clone()).unwrap();
    assert!(stdout.contains("Cleanup candidates:"), "{stdout}");
    assert!(stdout.contains("low_value_noise"), "{stdout}");
    assert!(stdout.contains("PROTECTED"), "{stdout}");
    assert!(stdout.contains("ping"), "{stdout}");

    // 未知分类：JSON 错误信封，不产生任何输出数据。
    let assert = aiwc(home.path())
        .args([
            "conversation",
            "data",
            "candidates",
            "--format",
            "json",
            "--category",
            "not-a-category",
        ])
        .assert()
        .failure();
    let output = String::from_utf8(assert.get_output().stdout.clone()).unwrap();
    let json: Value = serde_json::from_str(&output).expect("error envelope is json");
    assert_eq!(json["ok"], false);
    assert!(json["error"]["message"]
        .as_str()
        .unwrap_or_default()
        .contains("unknown cleanup candidate category"));

    // affordance 必须向人说明只读。
    let assert = aiwc(home.path())
        .args(["conversation", "data", "candidates", "--help"])
        .assert()
        .success();
    let help = String::from_utf8(assert.get_output().stdout.clone()).unwrap();
    assert!(help.contains("Affordance:"), "{help}");
    assert!(help.contains("Read-only"), "{help}");
    assert!(help.contains("--stale-grace-days"), "{help}");
}

async fn cleanup_snapshot(home: &Path) -> (bool, bool, i64) {
    let runtime = AppService::bootstrap_runtime(home.join("app.db"), RuntimeRole::OneShot)
        .await
        .expect("bootstrap isolated runtime");
    let service = AppService::from_runtime(&runtime);
    let tenant_id = service.tenant_id().to_string();
    let tombstoned = asset_core::store::conversation_cleanup_tombstone_exists_sqlx(
        service.pool(),
        &tenant_id,
        SOURCE_ID,
        "noise-hi",
    )
    .await
    .expect("tombstone check");
    let revision = service
        .get_conversation_search_index_status()
        .await
        .map(|status| status.source_revision)
        .unwrap_or(0);
    let rows = asset_core::store::list_conversation_cleanup_candidates_sqlx(
        service.pool(),
        &tenant_id,
        asset_core::store::ConversationCleanupCandidateFilter {
            source_id: Some(SOURCE_ID),
            include_missing: true,
            include_hidden: false,
        },
    )
    .await
    .expect("list candidates for snapshot");
    let noise_present = rows.iter().any(|row| row.external_id == "noise-hi");
    (tombstoned, noise_present, revision)
}

#[tokio::test]
async fn cleanup_dry_run_is_zero_write_and_reports_targets() {
    let home = TempDir::new().expect("temp home");
    let seeded = seed(home.path()).await;
    let noise = seeded.session_ids["noise-hi"].clone();
    let before = cleanup_snapshot(home.path()).await;

    let json = run_json(
        home.path(),
        &[
            "conversation",
            "data",
            "cleanup",
            "--format",
            "json",
            "--session",
            &noise,
        ],
    );
    assert_eq!(json["ok"], true, "{json}");
    let data = &json["data"];
    assert_eq!(data["dry_run"], true);
    assert_eq!(data["confirm"], false);
    assert_eq!(data["resolved_count"], 1);
    assert_eq!(data["deleted"]["sessions"], 0);
    assert_eq!(data["tombstoned_count"], 0);
    assert_eq!(data["index_status"], "dry_run");
    assert_eq!(data["targets"][0]["session_id"], noise.as_str());
    assert!(data["post_check"].is_null(), "{json}");

    let after = cleanup_snapshot(home.path()).await;
    assert_eq!(before, after, "dry-run must not write anything");
}

#[tokio::test]
async fn cleanup_yes_cascades_and_keeps_not_found_non_fatal() {
    let home = TempDir::new().expect("temp home");
    let seeded = seed(home.path()).await;
    let noise = seeded.session_ids["noise-hi"].clone();

    let json = run_json(
        home.path(),
        &[
            "conversation",
            "data",
            "cleanup",
            "--format",
            "json",
            "--session",
            &noise,
            "--session",
            "conversation-session-does-not-exist",
            "--yes",
        ],
    );
    assert_eq!(json["ok"], true, "{json}");
    let data = &json["data"];
    assert_eq!(data["dry_run"], false);
    assert_eq!(data["resolved_count"], 1);
    assert_eq!(data["deleted"]["sessions"], 1);
    assert_eq!(data["tombstoned_count"], 1);
    assert_eq!(data["not_found"].as_array().unwrap().len(), 1);
    assert!(matches!(
        data["index_status"].as_str(),
        Some("stale_scheduled") | Some("ready")
    ));
    assert_eq!(data["post_check"]["orphan_turns"], 0);
    assert_eq!(data["post_check"]["orphan_parts"], 0);

    // 清理后候选盘点不再包含该噪声会话。
    let candidates = run_json(
        home.path(),
        &["conversation", "data", "candidates", "--format", "json"],
    );
    assert!(
        candidates["data"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|item| item["session_id"] != noise.as_str()),
        "deleted session must not reappear as candidate"
    );
}

#[tokio::test]
async fn cleanup_protects_memory_anchor_until_forced() {
    let home = TempDir::new().expect("temp home");
    let seeded = seed(home.path()).await;
    let memory = seeded.session_ids["memory-noise"].clone();

    let dry = run_json(
        home.path(),
        &[
            "conversation",
            "data",
            "cleanup",
            "--format",
            "json",
            "--session",
            &memory,
        ],
    );
    assert_eq!(dry["data"]["resolved_count"], 0);
    assert_eq!(
        dry["data"]["skipped_protected"].as_array().unwrap().len(),
        1
    );
    assert_eq!(
        dry["data"]["skipped_protected"][0]["session_id"],
        memory.as_str()
    );

    let forced = run_json(
        home.path(),
        &[
            "conversation",
            "data",
            "cleanup",
            "--format",
            "json",
            "--session",
            &memory,
            "--force-referenced",
            "--yes",
        ],
    );
    assert_eq!(forced["data"]["resolved_count"], 1);
    assert_eq!(forced["data"]["deleted"]["sessions"], 1);
    assert!(forced["data"]["skipped_protected"]
        .as_array()
        .unwrap()
        .is_empty());
}

#[tokio::test]
async fn cleanup_rejects_empty_and_conflicting_selection() {
    let home = TempDir::new().expect("temp home");
    seed(home.path()).await;

    let both = aiwc(home.path())
        .args([
            "conversation",
            "data",
            "cleanup",
            "--format",
            "json",
            "--session",
            "conversation-session-x",
            "--category",
            "low_value_noise",
        ])
        .assert()
        .failure();
    let output = String::from_utf8(both.get_output().stdout.clone()).unwrap();
    let json: Value = serde_json::from_str(&output).expect("error envelope is json");
    assert_eq!(json["ok"], false);
    assert!(json["error"]["message"]
        .as_str()
        .unwrap_or_default()
        .contains("mutually exclusive"));

    let none = aiwc(home.path())
        .args(["conversation", "data", "cleanup", "--format", "json"])
        .assert()
        .failure();
    let output = String::from_utf8(none.get_output().stdout.clone()).unwrap();
    let json: Value = serde_json::from_str(&output).expect("error envelope is json");
    assert_eq!(json["ok"], false);
    assert!(json["error"]["message"]
        .as_str()
        .unwrap_or_default()
        .contains("requires either"));
}

#[tokio::test]
async fn cleanup_table_smoke_marks_protected_and_dry_run() {
    let home = TempDir::new().expect("temp home");
    let seeded = seed(home.path()).await;
    let memory = seeded.session_ids["memory-noise"].clone();

    let assert = aiwc(home.path())
        .args(["conversation", "data", "cleanup", "--session", &memory])
        .assert()
        .success();
    let stdout = String::from_utf8(assert.get_output().stdout.clone()).unwrap();
    assert!(stdout.contains("DRY RUN"), "{stdout}");
    assert!(stdout.contains("PROTECTED"), "{stdout}");
    assert!(stdout.contains("nothing is written"), "{stdout}");

    // help 必须带 affordance 且说明 --yes 风险。
    let assert = aiwc(home.path())
        .args(["conversation", "data", "cleanup", "--help"])
        .assert()
        .success();
    let help = String::from_utf8(assert.get_output().stdout.clone()).unwrap();
    assert!(help.contains("Affordance:"), "{help}");
    assert!(help.contains("--yes"), "{help}");
    assert!(help.contains("Destructive."), "{help}");
}

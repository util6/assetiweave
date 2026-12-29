use asset_service::AppService;
use std::collections::BTreeSet;
use std::path::Path;

use assert_cmd::Command;
use asset_service::conversations::{
    import_conversation_sessions_advanced_sqlx, upsert_conversation_stream_sqlx,
};
use asset_service::conversations::{
    stable_id, ConversationSourceKind, ConversationStream, ConversationSyncMode,
    NormalizedConversationSession, NormalizedConversationTurn,
};
use asset_service::memory::{MemoryTreeNode, NodeStatus, ProjectMemoryState, TopicTree};
use asset_service::RuntimeRole;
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
    let runtime = AppService::bootstrap_runtime(home.join("app.db"), RuntimeRole::Cli)
        .await
        .expect("bootstrap isolated runtime");
    let service = AppService::from_runtime(&runtime);
    let now = "2026-11-30T00:00:00Z".to_string();
    let source = ConversationStream {
        id: SOURCE_ID.to_string(),
        adapter_id: "codex".to_string(),
        name: "cleanup cli source".to_string(),
        kind: ConversationSourceKind::Directory,
        location: "/tmp/cleanup-cli-sessions".to_string(),
        config_json: None,
        created_at: now.clone(),
        updated_at: now.clone(),
    };
    upsert_conversation_stream_sqlx(service.pool(), &source)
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
                asset_core::contracts::id_fragment::conversation_id_fragment(&memory_session_id)
            ),
            parent_id: None,
            topic_id: "topic-1".to_string(),
            summary: "remembered ping".to_string(),
            status: NodeStatus::Completed,
            source_session_id: memory_session_id.clone(),
            turn_index: 0,
            turn_started_at: None,
            kind: None,
            context: None,
            detail: None,
            status_reason: None,
            resolved_by_session_id: None,
            todo: None,
            created_at: now.clone(),
            updated_at: now.clone(),
        },
        true,
    );
    memory_node_state
        .topic_trees
        .insert("topic-1".to_string(), tree);
    service
        .memory()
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

/// 清理前后的完整只读快照。
///
/// 工单 #306 的验收口径是「数据库内容完全不变」，所以这里直接对五张相关表做
/// 全列文本转储（列名由 `pragma_table_info` 反射，避免漏掉新增列），再加上记忆
/// 状态目录下全部文件的相对路径与字节内容。
///
/// **刻意不包含 `app_settings`**：CLI 引导阶段会跑 fold/converge/repair 并写全局
/// 启动标记，那是启动语义而不是 `data cleanup` 的行为；把它纳入断言会让测试因为
/// 与清理无关的引导写入而红，反而掩盖真正的回归。
#[derive(Debug, PartialEq)]
struct CleanupSnapshot {
    sessions: String,
    turns: String,
    turn_qa: String,
    turn_docs: String,
    part_index: String,
    translations: String,
    tombstones: String,
    search_index_state: String,
    memory_files: std::collections::BTreeMap<String, Vec<u8>>,
}

/// 用 SQLite 自身把整张表转成稳定文本：`quote()` 保留类型信息，兼容 `WITHOUT ROWID` 表并按行文本排序。
async fn table_dump(pool: &sqlx::SqlitePool, table: &str) -> String {
    let columns: Vec<String> =
        sqlx::query_scalar("SELECT name FROM pragma_table_info(?1) ORDER BY cid")
            .bind(table)
            .fetch_all(pool)
            .await
            .unwrap_or_else(|error| panic!("read columns of {table}: {error}"));
    assert!(!columns.is_empty(), "table {table} must exist");
    let expression = columns
        .iter()
        .map(|column| format!("quote(\"{column}\")"))
        .collect::<Vec<_>>()
        .join(" || '|' || ");
    let sql = format!("SELECT ({expression}) AS row_text FROM \"{table}\"");
    // 表名与列名都来自 `pragma_table_info` 反射且只会是 SQLite 标识符，
    // 已人工审计无注入面，故显式标记为安全的动态 SQL。
    let mut rows: Vec<String> = sqlx::query_scalar(sqlx::AssertSqlSafe(sql))
        .fetch_all(pool)
        .await
        .unwrap_or_else(|error| panic!("dump table {table}: {error}"));
    rows.sort();
    rows.join("\n")
}

fn collect_memory_files(
    root: &Path,
    dir: &Path,
    files: &mut std::collections::BTreeMap<String, Vec<u8>>,
) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_memory_files(root, &path, files);
        } else if path.is_file() {
            let relative = path
                .strip_prefix(root)
                .expect("memory file stays under root")
                .to_string_lossy()
                .to_string();
            let bytes = std::fs::read(&path)
                .unwrap_or_else(|error| panic!("read memory file {}: {error}", path.display()));
            files.insert(relative, bytes);
        }
    }
}

async fn cleanup_snapshot(home: &Path) -> CleanupSnapshot {
    let runtime = AppService::bootstrap_runtime(home.join("app.db"), RuntimeRole::Cli)
        .await
        .expect("bootstrap isolated runtime");
    let service = AppService::from_runtime(&runtime);
    let pool = service.pool();
    let snapshot = CleanupSnapshot {
        sessions: table_dump(pool, "conversation_sessions").await,
        turns: table_dump(pool, "conversation_turns").await,
        turn_qa: table_dump(pool, "conversation_turn_qa").await,
        turn_docs: table_dump(pool, "conversation_turn_docs").await,
        part_index: table_dump(pool, "conversation_part_index").await,
        translations: table_dump(pool, "conversation_translations").await,
        tombstones: table_dump(pool, "conversation_cleanup_tombstones").await,
        search_index_state: table_dump(pool, "conversation_search_index_state").await,
        memory_files: {
            let root = home.join("memories");
            let mut files = std::collections::BTreeMap::new();
            collect_memory_files(&root, &root, &mut files);
            files
        },
    };
    drop(service);
    drop(runtime);
    snapshot
}

#[tokio::test]
async fn cleanup_dry_run_is_zero_write_and_reports_targets() {
    let home = TempDir::new().expect("temp home");
    let seeded = seed(home.path()).await;
    // 预置一个与数据库无关的记忆文件，确保只读断言覆盖记忆状态目录的字节内容，
    // 而不只是会话事实表。
    let memory_root = home.path().join("memories");
    std::fs::create_dir_all(&memory_root).expect("create memory root");
    let sentinel = memory_root.join(".review-fix-memory-sentinel.json");
    std::fs::write(&sentinel, b"{\"sentinel\":\"must stay byte-identical\"}\n")
        .expect("seed sentinel memory file");

    let noise = seeded.session_ids["noise-hi"].clone();
    let before = cleanup_snapshot(home.path()).await;
    assert!(
        before
            .memory_files
            .contains_key(".review-fix-memory-sentinel.json"),
        "memory snapshot must include the seeded file: {:?}",
        before.memory_files.keys().collect::<Vec<_>>()
    );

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

/// #307：`cleanup --category` 必须与 `candidates` 共享同一套阈值，包括字节护栏。
///
/// 注意阈值方向：判定是 `estimated_bytes < low_value_max_bytes`，所以要让某类
/// 「零命中」需要把上限**收小**到比所有会话都低，而不是放大。这里用三种阈值
/// 证明参数真的参与了判定、而不是被忽略后回落到 4096。
#[tokio::test]
async fn cleanup_category_honours_low_value_max_bytes() {
    let home = TempDir::new().expect("temp home");
    seed(home.path()).await;

    // 默认 4096：`hi`（2 字节）与 `ping`（4 字节）都进候选，后者被记忆锚点保护跳过。
    let default = run_json(
        home.path(),
        &[
            "conversation",
            "data",
            "cleanup",
            "--format",
            "json",
            "--category",
            "low_value_noise",
        ],
    );
    assert_eq!(default["data"]["resolved_count"], 1, "{default}");
    assert_eq!(default["data"]["targets"][0]["external_id"], "noise-hi");
    assert_eq!(
        default["data"]["skipped_protected"]
            .as_array()
            .unwrap()
            .len(),
        1
    );

    // 收到 3 字节：`hi`(2) 仍命中，`ping`(4) 被体积护栏排除，保护列表随之变空。
    let narrowed = run_json(
        home.path(),
        &[
            "conversation",
            "data",
            "cleanup",
            "--format",
            "json",
            "--category",
            "low_value_noise",
            "--low-value-max-bytes",
            "3",
        ],
    );
    assert_eq!(narrowed["data"]["resolved_count"], 1, "{narrowed}");
    assert_eq!(narrowed["data"]["targets"][0]["external_id"], "noise-hi");
    assert!(narrowed["data"]["skipped_protected"]
        .as_array()
        .unwrap()
        .is_empty());

    // 收到 1 字节：没有任何会话小到足以判噪声，`--category` 空命中必须报错。
    let empty = aiwc(home.path())
        .args([
            "conversation",
            "data",
            "cleanup",
            "--format",
            "json",
            "--category",
            "low_value_noise",
            "--low-value-max-bytes",
            "1",
        ])
        .assert()
        .failure();
    let output = String::from_utf8(empty.get_output().stdout.clone()).unwrap();
    let json: Value = serde_json::from_str(&output).expect("error envelope is json");
    assert_eq!(json["ok"], false);
    assert!(json["error"]["message"]
        .as_str()
        .unwrap_or_default()
        .contains("no conversations matched"));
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
    assert!(help.contains("--low-value-max-bytes"), "{help}");
    assert!(help.contains("Destructive."), "{help}");
}

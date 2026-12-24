//! ADR-0021 会话快照整包替换与轮次位置身份的接缝测试。
//!
//! 只验证公共可观测行为：会话详情、全文检索与数据库终态，
//! 不绑定内部私有辅助函数的签名。

use uuid::Uuid;

use crate::adapters::adapters::upsert_conversation_adapter_sqlx;
use crate::model::{
    derive_conversation_turn_id, ConversationAdapter, ConversationAdapterKind,
    ConversationAdapterTrustState, ConversationContentCardDescriptor, ConversationPartKind,
    ConversationPartRole, ConversationSourceKind, ConversationStream, NormalizedConversationPart,
    NormalizedConversationSession, NormalizedConversationTurn,
};
use crate::pricing::usage::TurnUsage;
use crate::storage::{
    import_conversation_sessions_advanced_sqlx, import_conversation_sessions_sqlx,
    import_web_record_sessions_sqlx, load_conversation_session_detail_sqlx,
    update_conversation_part_translation_sqlx, upsert_conversation_stream_sqlx,
};
use asset_core::db::Database;

fn adapter(id: &str) -> ConversationAdapter {
    ConversationAdapter {
        id: id.to_string(),
        name: id.to_string(),
        kind: ConversationAdapterKind::External,
        version: "1.0.0".to_string(),
        enabled: true,
        manifest_path: Some(format!("/tmp/{id}/manifest.json")),
        executable_path: Some(format!("/tmp/{id}/adapter")),
        content_hash: Some(format!("{id}-hash")),
        trusted_hash: Some(format!("{id}-hash")),
        trust_state: ConversationAdapterTrustState::Trusted,
        protocol_version: Some(1),
        capabilities: vec!["read".to_string()],
        input_kinds: vec![ConversationSourceKind::Directory],
        card_contract_version: None,
        card_kinds: Vec::new(),
        projection_version: Some(1),
        app_kind: None,
        created_at: "2026-11-06T00:00:00Z".to_string(),
        updated_at: "2026-11-06T00:00:00Z".to_string(),
    }
}

fn source(adapter_id: &str) -> ConversationStream {
    ConversationStream {
        id: format!("{adapter_id}-source"),
        adapter_id: adapter_id.to_string(),
        name: "Fixture source".to_string(),
        kind: ConversationSourceKind::Directory,
        location: "/tmp/fixture".to_string(),
        config_json: None,
        created_at: "2026-11-06T00:00:00Z".to_string(),
        updated_at: "2026-11-06T00:00:00Z".to_string(),
    }
}

fn answer_part(text: &str) -> NormalizedConversationPart {
    NormalizedConversationPart {
        role: ConversationPartRole::Assistant,
        kind: ConversationPartKind::Text,
        text: Some(text.to_string()),
        language: None,
        command: None,
        cwd: None,
        status: None,
        exit_code: None,
        command_label: None,
        source_execution_id: None,
        content_card: Some(ConversationContentCardDescriptor {
            schema_version: 1,
            kind: "answer".to_string(),
            semantic_role: Some("answer".to_string()),
            renderer: Some("markdown".to_string()),
        }),
        metadata_json: None,
    }
}

fn turn(index: i64, prompt: &str, answer: &str) -> NormalizedConversationTurn {
    NormalizedConversationTurn {
        turn_index: index,
        prompt: prompt.to_string(),
        parts: vec![answer_part(answer)],
        ..Default::default()
    }
}

async fn open_pool(label: &str) -> (Database, std::path::PathBuf) {
    let db_path = std::env::temp_dir().join(format!(
        "assetiweave-snapshot-{label}-{}.sqlite",
        Uuid::new_v4()
    ));
    let database = Database::open_async(&db_path).await.expect("open database");
    (database, db_path)
}

fn cleanup(db_path: &std::path::Path) {
    let _ = std::fs::remove_file(db_path);
    let _ = std::fs::remove_file(db_path.with_extension("sqlite-wal"));
    let _ = std::fs::remove_file(db_path.with_extension("sqlite-shm"));
}

fn usage(input: i64, output: i64) -> TurnUsage {
    TurnUsage {
        input_tokens: input,
        output_tokens: output,
        ..Default::default()
    }
}

fn usage_session(
    external_id: &str,
    fingerprint: &str,
    turns: Vec<NormalizedConversationTurn>,
) -> NormalizedConversationSession {
    NormalizedConversationSession {
        external_id: external_id.to_string(),
        title: Some("Usage".to_string()),
        project_path: Some("/tmp/usage".to_string()),
        started_at: Some("2026-11-06T00:00:00Z".to_string()),
        updated_at: Some("2026-11-06T01:00:00Z".to_string()),
        source_locator: Some("fixture://usage".to_string()),
        source_fingerprint: Some(fingerprint.to_string()),
        turns,
        ..Default::default()
    }
}

async fn usage_rows(pool: &sqlx::SqlitePool, session_id: &str) -> Vec<(i64, Option<TurnUsage>)> {
    let (sid_bytes, _) = crate::model::id::parse_canonical_session_id_parts(session_id)
        .expect("canonical session id");
    let rows: Vec<(i64, Option<String>)> = sqlx::query_as(
        "SELECT turn_index, usage_json FROM conversation_turns \
         WHERE session_id = ?1 ORDER BY turn_index",
    )
    .bind(sid_bytes.as_slice())
    .fetch_all(pool)
    .await
    .expect("load turn usage rows");
    rows.into_iter()
        .map(|(index, raw)| (index, raw.as_deref().and_then(TurnUsage::decode_json)))
        .collect()
}

async fn prepare_usage_source(pool: &sqlx::SqlitePool, label: &str) -> ConversationStream {
    let adapter = adapter(label);
    let source = source(&adapter.id);
    upsert_conversation_adapter_sqlx(pool, &adapter)
        .await
        .unwrap();
    upsert_conversation_stream_sqlx(pool, &source)
        .await
        .unwrap();
    source
}

#[tokio::test]
async fn snapshot_assigns_positional_identity_and_fills_started_at() {
    let (database, db_path) = open_pool("identity").await;
    let pool = database.pool();
    let adapter = adapter("snapshot-identity");
    let source = source(&adapter.id);
    upsert_conversation_adapter_sqlx(pool, &adapter)
        .await
        .unwrap();
    upsert_conversation_stream_sqlx(pool, &source)
        .await
        .unwrap();

    let mut blank = turn(9, "   ", "should be dropped");
    blank.external_id = Some("blank-turn".to_string());
    let mut second = turn(7, "Second question", "second answer");
    second.external_id = Some("external-second".to_string());
    second.started_at = None;
    let mut subagent = turn(11, "Subagent question", "subagent answer");
    subagent.external_id = Some("subagent-source-key".to_string());
    subagent.turn_kind = Some("subagent".to_string());
    subagent.agent_role = Some("auditor".to_string());
    subagent.parent_external_id = Some("external-second".to_string());
    let mut first = turn(3, "First question", "first answer");
    first.external_id = None;
    first.started_at = Some("2026-11-06T01:00:00Z".to_string());

    let session = NormalizedConversationSession {
        external_id: "identity-session".to_string(),
        title: Some("Identity".to_string()),
        project_path: Some("/tmp/identity".to_string()),
        started_at: Some("2026-11-06T00:00:00Z".to_string()),
        updated_at: Some("2026-11-06T02:00:00Z".to_string()),
        source_locator: Some("fixture://identity".to_string()),
        source_fingerprint: Some("identity-v1".to_string()),
        turns: vec![first, blank, second, subagent],
        ..Default::default()
    };

    let result = import_conversation_sessions_sqlx(pool, &source, &[session], false)
        .await
        .expect("import snapshot");
    assert_eq!(result.changed_session_count, 1);

    let session_id =
        crate::model::stable_id("conversation-session", &[&source.id, "identity-session"]);
    let detail = load_conversation_session_detail_sqlx(pool, &session_id)
        .await
        .expect("load detail");
    let turns = detail
        .turns
        .iter()
        .map(|detail| &detail.turn)
        .collect::<Vec<_>>();

    assert_eq!(
        turns.len(),
        2,
        "空白 prompt 被过滤后，子代理伪轮次折叠进所属主轮次"
    );

    assert_eq!(
        turns.iter().map(|turn| turn.turn_index).collect::<Vec<_>>(),
        vec![0, 1],
        "顶层轮次保持 0..N 连续顺序"
    );
    for turn in &turns {
        assert_eq!(
            turn.id,
            derive_conversation_turn_id(&session_id, turn.turn_index),
            "轮次主键必须是 sha256(session_id, turn_index)"
        );
    }
    assert_eq!(
        turns[0].started_at, "2026-11-06T01:00:00Z",
        "轮次原生时间优先"
    );
    assert_eq!(
        turns[1].started_at, "2026-11-06T02:00:00Z",
        "缺失时间回退到会话更新时间"
    );
    assert!(
        detail.turns[1]
            .parts
            .iter()
            .any(|part| part.text.as_deref() == Some("subagent answer")),
        "子代理伪轮次正文必须折叠进父轮次的 parts"
    );

    drop(database);
    cleanup(&db_path);
}

#[tokio::test]
async fn snapshot_rewind_replaces_turns_parts_and_index_wholesale() {
    let (database, db_path) = open_pool("rewind").await;
    let pool = database.pool();
    let adapter = adapter("snapshot-rewind");
    let source = source(&adapter.id);
    upsert_conversation_adapter_sqlx(pool, &adapter)
        .await
        .unwrap();
    upsert_conversation_stream_sqlx(pool, &source)
        .await
        .unwrap();

    let full = NormalizedConversationSession {
        external_id: "rewind-session".to_string(),
        title: Some("Rewind".to_string()),
        project_path: Some("/tmp/rewind".to_string()),
        started_at: Some("2026-11-06T00:00:00Z".to_string()),
        updated_at: Some("2026-11-06T01:00:00Z".to_string()),
        source_locator: Some("fixture://rewind".to_string()),
        source_fingerprint: Some("rewind-v1".to_string()),
        turns: vec![
            turn(0, "q1", "ghost answer alpha"),
            turn(1, "q2", "ghost answer beta"),
            turn(2, "q3", "ghost answer gamma"),
            turn(3, "q4", "ghost answer delta"),
            turn(4, "q5", "ghost answer epsilon"),
        ],
        ..Default::default()
    };
    import_conversation_sessions_sqlx(pool, &source, &[full], false)
        .await
        .expect("import full snapshot");

    let session_id =
        crate::model::stable_id("conversation-session", &[&source.id, "rewind-session"]);
    let before = load_conversation_session_detail_sqlx(pool, &session_id)
        .await
        .expect("load detail");
    let before_turns = before
        .turns
        .iter()
        .map(|detail| &detail.turn)
        .collect::<Vec<_>>();
    assert_eq!(before_turns.len(), 5);
    let first_part_id = before.turns[0].parts[0].id.clone();
    let first_turn_id = before_turns[0].id.clone();

    // 给第一轮打上局部翻译，验证整包替换会把它物理清空。
    update_conversation_part_translation_sqlx(pool, &first_part_id, "译文")
        .await
        .expect("stamp translation");

    // 模拟宿主 /rewind：总轮数从 5 缩到 2，第二轮内容与开始时间都变了。
    let mut rewound = NormalizedConversationSession {
        external_id: "rewind-session".to_string(),
        title: Some("Rewind".to_string()),
        project_path: Some("/tmp/rewind".to_string()),
        started_at: Some("2026-11-06T00:00:00Z".to_string()),
        updated_at: Some("2026-11-06T03:00:00Z".to_string()),
        source_locator: Some("fixture://rewind".to_string()),
        source_fingerprint: Some("rewind-v2".to_string()),
        turns: vec![
            turn(0, "q1", "ghost answer alpha"),
            turn(1, "q2 rewound", "fresh answer"),
        ],
        ..Default::default()
    };
    rewound.turns[1].started_at = Some("2026-11-06T03:00:00Z".to_string());
    import_conversation_sessions_sqlx(pool, &source, &[rewound], false)
        .await
        .expect("import rewound snapshot");

    let after = load_conversation_session_detail_sqlx(pool, &session_id)
        .await
        .expect("load rewound detail");
    let after_turns = after
        .turns
        .iter()
        .map(|detail| &detail.turn)
        .collect::<Vec<_>>();
    let after_parts = after
        .turns
        .iter()
        .flat_map(|detail| detail.parts.iter())
        .collect::<Vec<_>>();
    assert_eq!(after_turns.len(), 2, "回滚后的轮次必须整包替换");
    assert_eq!(after_parts.len(), 2, "旧轮次内容事实必须一并清除");
    assert_eq!(
        after_turns[1].started_at, "2026-11-06T03:00:00Z",
        "回滚后的新轮次必须带上新的开始时间"
    );
    assert_eq!(
        after_turns[0].id, first_turn_id,
        "位置身份在回滚前后保持不变"
    );
    assert_eq!(
        after_parts[0].translated_text.as_deref(),
        Some("译文"),
        "内容未变的轮次在 #492 内容寻址 Sidecar 下必须自动保留译文"
    );
    // 回滚后的内容事实必须只剩当前快照：被抹掉的轮次正文不得残留。
    let all_responses: Vec<String> = after_turns
        .iter()
        .filter_map(|t| t.response.clone())
        .collect();
    assert!(
        all_responses
            .iter()
            .all(|r| !r.contains("ghost answer epsilon") && !r.contains("ghost answer delta")),
        "被回滚掉的轮次正文必须消失: {all_responses:?}"
    );
    assert_eq!(
        all_responses
            .iter()
            .filter(|r| r.contains("fresh answer"))
            .count(),
        1,
        "新轮次内容必须立即成为事实: {all_responses:?}"
    );

    // 整包替换后必须没有孤儿轮次 / 孤儿零件等结构异常。
    let audit = crate::maintenance::conversation_maintenance_ops::audit_conversation_data_sqlx(
        pool,
        None,
        None,
        false,
        None,
        &mut |_, _, _| {},
    )
    .await
    .expect("audit conversation data");
    let structural_categories = ["orphan_turns", "orphan_parts", "legacy_split_shell_parts"];
    let structural_issues = audit["issues"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .filter(|issue| {
            issue["category"]
                .as_str()
                .is_some_and(|category| structural_categories.contains(&category))
        })
        .collect::<Vec<_>>();
    assert!(
        structural_issues.is_empty(),
        "快照替换后不得残留孤儿轮次或孤儿零件: {structural_issues:?}"
    );

    drop(database);
    cleanup(&db_path);
}

#[tokio::test]
async fn web_snapshot_import_matches_session_family_contract() {
    let (database, db_path) = open_pool("web").await;
    let pool = database.pool();
    let adapter = adapter("snapshot-web");
    let source = source(&adapter.id);
    upsert_conversation_adapter_sqlx(pool, &adapter)
        .await
        .unwrap();
    upsert_conversation_stream_sqlx(pool, &source)
        .await
        .unwrap();

    let session = NormalizedConversationSession {
        external_id: "web-session".to_string(),
        title: Some("Web".to_string()),
        project_path: None,
        started_at: Some("2026-11-06T00:00:00Z".to_string()),
        updated_at: Some("2026-11-06T01:00:00Z".to_string()),
        source_locator: Some("fixture://web".to_string()),
        source_fingerprint: Some("web-v1".to_string()),
        turns: vec![
            turn(4, "web question one", "web answer one"),
            turn(8, "web question two", "web answer two"),
        ],
        ..Default::default()
    };
    let result = import_web_record_sessions_sqlx(pool, &source, &[session], false)
        .await
        .expect("import web snapshot");
    assert_eq!(result.changed_session_count, 1);

    let session_id = crate::model::stable_id("web-record-session", &[&source.id, "web-session"]);
    let (web_sid, _) = crate::model::id::parse_canonical_session_id_parts(&session_id)
        .expect("canonical web session id");
    let rows: Vec<(Vec<u8>, i64, String)> = sqlx::query_as(
        "SELECT id_key, turn_index, started_at FROM web_record_turns WHERE session_id = ?1 ORDER BY turn_index",
    )
    .bind(web_sid.as_slice())
    .fetch_all(pool)
    .await
    .expect("load web turns");
    assert_eq!(rows.len(), 2);
    assert_eq!((rows[0].1, rows[1].1), (0, 1));
    assert_eq!(
        rows[0].0.as_slice(),
        crate::model::id::derive_turn_id_key(&crate::model::derive_web_record_turn_id(
            &session_id,
            0
        ))
        .unwrap()
        .as_slice()
    );
    assert_eq!(
        rows[1].0.as_slice(),
        crate::model::id::derive_turn_id_key(&crate::model::derive_web_record_turn_id(
            &session_id,
            1
        ))
        .unwrap()
        .as_slice()
    );
    assert_eq!(rows[0].2, "2026-11-06T01:00:00Z");

    drop(database);
    cleanup(&db_path);
}

#[tokio::test]
async fn usage_json_persists_only_for_turns_that_carry_tokens() {
    let (database, db_path) = open_pool("usage-persist").await;
    let pool = database.pool();
    let source = prepare_usage_source(pool, "usage-persist").await;

    let mut with_usage = turn(0, "Q1", "A1");
    with_usage.model = Some("claude-sonnet-4".to_string());
    with_usage.usage = Some(TurnUsage {
        input_tokens: 1200,
        cache_read_tokens: 8000,
        cache_write_tokens: 500,
        reasoning_tokens: 300,
        output_tokens: 400,
        provider: Some("anthropic".to_string()),
        host_reported_cost: Some(1.23),
        host_reported_currency: Some("USD".to_string()),
    });
    let without_usage = turn(1, "Q2", "A2");
    let zero_usage = {
        let mut t = turn(2, "Q3", "A3");
        // 全 0 用量等价于「没有用量」，落库必须是 NULL 而不是全 0 JSON。
        t.usage = Some(TurnUsage::default());
        t
    };

    let session = usage_session(
        "usage-session",
        "usage-v1",
        vec![with_usage, without_usage, zero_usage],
    );
    import_conversation_sessions_sqlx(pool, &source, &[session], false)
        .await
        .expect("import usage snapshot");

    let session_id =
        crate::model::stable_id("conversation-session", &[&source.id, "usage-session"]);
    let rows = usage_rows(pool, &session_id).await;
    assert_eq!(rows.len(), 3);

    let first = rows[0].1.as_ref().expect("first turn usage persisted");
    assert_eq!(first.input_tokens, 1200);
    assert_eq!(first.cache_read_tokens, 8000);
    assert_eq!(first.cache_write_tokens, 500);
    assert_eq!(first.reasoning_tokens, 300);
    assert_eq!(first.output_tokens, 400);
    assert_eq!(first.provider.as_deref(), Some("anthropic"));
    assert_eq!(first.host_reported_cost, Some(1.23));
    assert_eq!(rows[1].1, None, "没有 usage 的轮次必须写 NULL");
    assert_eq!(rows[2].1, None, "全 0 usage 必须整列写 NULL");

    // 落库形态必须是短键紧凑 JSON，而不是长名对象。
    let (persist_sid, _) = crate::model::id::parse_canonical_session_id_parts(&session_id)
        .expect("canonical persist session id");
    let raw: Option<String> = sqlx::query_scalar(
        "SELECT usage_json FROM conversation_turns WHERE session_id = ?1 AND turn_index = 0",
    )
    .bind(persist_sid.as_slice())
    .fetch_one(pool)
    .await
    .expect("read raw usage json");
    let raw = raw.expect("raw usage json present");
    assert!(
        raw.contains("\"in\":1200"),
        "short key `in` expected: {raw}"
    );
    assert!(raw.contains("\"hcur\":\"USD\""), "currency expected: {raw}");
    assert!(
        !raw.contains("input_tokens"),
        "long keys must not persist: {raw}"
    );

    drop(database);
    cleanup(&db_path);
}

#[tokio::test]
async fn empty_turn_usage_merges_into_previous_valid_turn() {
    let (database, db_path) = open_pool("usage-merge-prev").await;
    let pool = database.pool();
    let source = prepare_usage_source(pool, "usage-merge-prev").await;

    let mut host = turn(0, "Q1", "A1");
    host.usage = Some(usage(100, 10));
    let mut orphan = turn(1, "   ", "");
    orphan.usage = Some(usage(5, 1));
    let trailing = turn(2, "Q2", "A2");

    let session = usage_session("merge-prev", "merge-prev-v1", vec![host, orphan, trailing]);
    import_conversation_sessions_sqlx(pool, &source, &[session], false)
        .await
        .expect("import merged snapshot");

    let session_id = crate::model::stable_id("conversation-session", &[&source.id, "merge-prev"]);
    let rows = usage_rows(pool, &session_id).await;
    assert_eq!(rows.len(), 2, "空白轮次仍然不落库");
    let merged = rows[0].1.as_ref().expect("merged usage on first turn");
    assert_eq!(merged.input_tokens, 105, "空轮次用量并入前一个有效轮");
    assert_eq!(merged.output_tokens, 11);
    assert_eq!(rows[1].1, None, "后一轮不得被误加");

    drop(database);
    cleanup(&db_path);
}

#[tokio::test]
async fn leading_empty_turn_usage_merges_into_next_valid_turn() {
    let (database, db_path) = open_pool("usage-merge-next").await;
    let pool = database.pool();
    let source = prepare_usage_source(pool, "usage-merge-next").await;

    let mut orphan = turn(0, "", "");
    orphan.usage = Some(usage(7, 3));
    let mut first_valid = turn(1, "Q1", "A1");
    first_valid.usage = Some(usage(70, 30));

    let session = usage_session("merge-next", "merge-next-v1", vec![orphan, first_valid]);
    import_conversation_sessions_sqlx(pool, &source, &[session], false)
        .await
        .expect("import leading orphan snapshot");

    let session_id = crate::model::stable_id("conversation-session", &[&source.id, "merge-next"]);
    let rows = usage_rows(pool, &session_id).await;
    assert_eq!(rows.len(), 1);
    let merged = rows[0].1.as_ref().expect("usage absorbed forward");
    assert_eq!(merged.input_tokens, 77, "没有前一轮时并入后一个有效轮");
    assert_eq!(merged.output_tokens, 33);

    drop(database);
    cleanup(&db_path);
}

#[tokio::test]
async fn empty_turn_currency_conflict_drops_cost_but_keeps_tokens() {
    let (database, db_path) = open_pool("usage-currency").await;
    let pool = database.pool();
    let source = prepare_usage_source(pool, "usage-currency").await;

    let mut host = turn(0, "Q1", "A1");
    host.usage = Some(TurnUsage {
        input_tokens: 10,
        host_reported_cost: Some(1.0),
        host_reported_currency: Some("USD".to_string()),
        ..Default::default()
    });
    let mut orphan = turn(1, " ", "");
    orphan.usage = Some(TurnUsage {
        input_tokens: 90,
        host_reported_cost: Some(2.0),
        host_reported_currency: Some("CNY".to_string()),
        ..Default::default()
    });

    let session = usage_session("currency", "currency-v1", vec![host, orphan]);
    import_conversation_sessions_sqlx(pool, &source, &[session], false)
        .await
        .expect("import currency conflict snapshot");

    let session_id = crate::model::stable_id("conversation-session", &[&source.id, "currency"]);
    let rows = usage_rows(pool, &session_id).await;
    assert_eq!(rows.len(), 1);
    let merged = rows[0].1.as_ref().expect("usage persisted");
    assert_eq!(merged.input_tokens, 100, "币种冲突不得丢 Token");
    assert_eq!(merged.host_reported_cost, None, "币种冲突必须丢弃 hc");
    assert_eq!(merged.host_reported_currency, None);

    drop(database);
    cleanup(&db_path);
}

#[tokio::test]
async fn full_reparse_with_changed_fingerprint_does_not_resurrect_tail_turns() {
    let (database, db_path) = open_pool("policy-fingerprint-tail").await;
    let pool = database.pool();
    let adapter = adapter("snapshot-policy-tail");
    let source = source(&adapter.id);
    upsert_conversation_adapter_sqlx(pool, &adapter)
        .await
        .unwrap();
    upsert_conversation_stream_sqlx(pool, &source)
        .await
        .unwrap();
    let policy_version = crate::adapters::runner::CONVERSATION_PAYLOAD_POLICY_VERSION;

    let first = usage_session(
        "policy-tail-session",
        "fp-v1",
        vec![
            turn(0, "q1", "answer one"),
            turn(1, "q2", "ghost tail two"),
            turn(2, "q3", "ghost tail three"),
            turn(3, "q4", "ghost tail four"),
        ],
    );
    import_conversation_sessions_advanced_sqlx(
        pool,
        &source,
        &[first],
        None,
        Vec::new(),
        Vec::new(),
        None,
        None,
        policy_version,
        None,
        crate::model::ConversationSyncMode::Full,
        false,
        None,
        &mut |_, _| {},
    )
    .await
    .expect("initial full import");

    let session_id =
        crate::model::stable_id("conversation-session", &[&source.id, "policy-tail-session"]);

    // force_reparse + 指纹变化：本次重算只剩 2 轮，尾部旧轮绝不允许被复活拼接。
    let second = usage_session(
        "policy-tail-session",
        "fp-v2",
        vec![turn(0, "q1", "answer one"), turn(1, "q2", "fresh answer")],
    );
    import_conversation_sessions_advanced_sqlx(
        pool,
        &source,
        &[second],
        None,
        Vec::new(),
        Vec::new(),
        None,
        None,
        policy_version,
        None,
        crate::model::ConversationSyncMode::Full,
        false,
        None,
        &mut |_, _| {},
    )
    .await
    .expect("full import with changed fingerprint");

    let after = load_conversation_session_detail_sqlx(pool, &session_id)
        .await
        .expect("load detail after fingerprint change");
    assert_eq!(
        after.turns.len(),
        2,
        "changed source_fingerprint must bypass tail preservation"
    );
    let responses: Vec<String> = after
        .turns
        .iter()
        .filter_map(|detail| detail.turn.response.clone())
        .collect();
    assert!(
        responses
            .iter()
            .all(|response| !response.contains("ghost tail")),
        "tail turns from previous fingerprint must not be resurrected: {responses:?}"
    );
    assert!(responses
        .iter()
        .any(|response| response.contains("fresh answer")));

    // 对照：相同指纹下 force_reparse 产出更少轮次时，尾部保护仍按既有契约生效。
    let third = usage_session(
        "policy-tail-session",
        "fp-v2",
        vec![turn(0, "q1", "answer one")],
    );
    import_conversation_sessions_advanced_sqlx(
        pool,
        &source,
        &[third],
        None,
        Vec::new(),
        Vec::new(),
        None,
        None,
        policy_version,
        None,
        crate::model::ConversationSyncMode::Full,
        false,
        None,
        &mut |_, _| {},
    )
    .await
    .expect("full import with identical fingerprint");
    let guarded = load_conversation_session_detail_sqlx(pool, &session_id)
        .await
        .expect("load detail after identical fingerprint");
    assert_eq!(
        guarded.turns.len(),
        2,
        "identical fingerprint keeps the existing tail-preservation guardrail"
    );

    drop(database);
    cleanup(&db_path);
}

#[tokio::test]
async fn resync_inherits_stored_usage_only_for_unchanged_prompts() {
    let (database, db_path) = open_pool("usage-resync").await;
    let pool = database.pool();
    let source = prepare_usage_source(pool, "usage-resync").await;
    let discovered = std::collections::BTreeSet::from(["resync".to_string()]);
    let policy_version = crate::adapters::runner::CONVERSATION_PAYLOAD_POLICY_VERSION;

    let mut first = turn(0, "Q1", "A1");
    first.usage = Some(usage(11, 22));
    let session = usage_session("resync", "resync-v1", vec![first]);
    import_conversation_sessions_advanced_sqlx(
        pool,
        &source,
        &[session],
        Some(&discovered),
        Vec::new(),
        Vec::new(),
        None,
        None,
        policy_version,
        None,
        crate::model::ConversationSyncMode::Incremental,
        false,
        None,
        &mut |_, _| {},
    )
    .await
    .expect("initial import");

    let session_id = crate::model::stable_id("conversation-session", &[&source.id, "resync"]);

    // 旧适配器重同步：同一 prompt、不再输出 usage——已入库的用量必须继承。
    let session = usage_session("resync", "resync-v2", vec![turn(0, "Q1", "A1")]);
    import_conversation_sessions_advanced_sqlx(
        pool,
        &source,
        &[session],
        Some(&discovered),
        Vec::new(),
        Vec::new(),
        None,
        None,
        policy_version,
        None,
        crate::model::ConversationSyncMode::Incremental,
        false,
        None,
        &mut |_, _| {},
    )
    .await
    .expect("re-sync without usage");
    let rows = usage_rows(pool, &session_id).await;
    let inherited = rows[0].1.as_ref().expect("usage inherited on re-sync");
    assert_eq!(inherited.input_tokens, 11);
    assert_eq!(inherited.output_tokens, 22);

    // prompt 变了说明是另一轮内容：不得继承旧用量。
    let session = usage_session("resync", "resync-v3", vec![turn(0, "Q1 edited", "A1")]);
    import_conversation_sessions_advanced_sqlx(
        pool,
        &source,
        &[session],
        Some(&discovered),
        Vec::new(),
        Vec::new(),
        None,
        None,
        policy_version,
        None,
        crate::model::ConversationSyncMode::Incremental,
        false,
        None,
        &mut |_, _| {},
    )
    .await
    .expect("re-sync with changed prompt");
    let rows = usage_rows(pool, &session_id).await;
    assert_eq!(rows[0].1, None, "prompt 改变后不得把旧用量挂到新内容上");

    drop(database);
    cleanup(&db_path);
}

use super::*;
use crate::backend::application::AppService;
use crate::backend::infrastructure::tasks::{stages, TaskKind, TaskState};
use uuid::Uuid;

async fn setup_search_test_service(test_name: &str) -> (AppService, std::path::PathBuf) {
    let root = std::env::temp_dir().join(format!(
        "assetiweave-search-task-{}-{}",
        test_name,
        Uuid::new_v4()
    ));
    std::fs::create_dir_all(&root).expect("create test root");
    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open test service");
    (service, root)
}

fn build_search_params(query: &str, record_kind: Option<&str>) -> ConversationSearchParams {
    ConversationSearchParams {
        record_kind: record_kind.map(str::to_string),
        adapter_id: None,
        source_id: None,
        project_path: None,
        query: query.to_string(),
        content_types: Vec::new(),
        card_kinds: Vec::new(),
        semantic_roles: Vec::new(),
        include_prompts: Some(true),
        include_cards: Some(true),
        include_answers: None,
        since: None,
        until: None,
        timeline: false,
        limit: Some(50),
        offset: Some(0),
        search_options: None,
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn conversation_content_search_task_runs_three_stage_pipeline_and_caches_result() {
    let (service, root) = setup_search_test_service("pipeline").await;

    let handle = service
        .start_conversation_content_search_task(build_search_params("deploy", Some("session")))
        .expect("start search task");

    let snapshot = handle
        .wait_until_finished(service.runtime.task_runtime())
        .await
        .expect("terminal snapshot");

    assert_eq!(snapshot.kind, TaskKind::ConversationContentSearch);
    assert_eq!(snapshot.category, "conversation/search");
    assert_eq!(snapshot.state, TaskState::Succeeded);
    assert_eq!(
        snapshot
            .stages
            .iter()
            .map(|s| s.id.as_str())
            .collect::<Vec<_>>(),
        vec![stages::PREPARE, stages::SCAN_FILES, stages::FINALIZE]
    );

    let result_json = snapshot.result.expect("lightweight summary result");
    assert_eq!(result_json["query"], "deploy");
    assert_eq!(result_json["recordKind"], "session");
    assert!(result_json.get("hits").is_none());

    let cached = service
        .get_conversation_content_search_task_result(ConversationSearchTaskResultGetParams {
            task_id: handle.task_id().to_string(),
        })
        .expect("get cached result")
        .expect("cached result present");
    assert_eq!(cached.query, "deploy");
    assert_eq!(cached.record_kind, "session");

    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test(flavor = "multi_thread")]
async fn conversation_content_search_task_rejects_blank_query() {
    let (service, root) = setup_search_test_service("blank-query").await;

    let err = service
        .start_conversation_content_search_task(build_search_params("   ", Some("session")))
        .expect_err("blank query must fail");
    assert!(matches!(err, AppError::Validation(_)));

    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test(flavor = "multi_thread")]
async fn conversation_content_search_task_supports_cancellation() {
    let (service, root) = setup_search_test_service("cancel").await;

    let handle = service
        .start_conversation_content_search_task(build_search_params("anything", Some("web")))
        .expect("start search task");

    let _ = service.runtime.task_runtime().cancel(handle.task_id());

    let snapshot = handle
        .wait_until_finished(service.runtime.task_runtime())
        .await
        .expect("terminal snapshot");

    assert!(matches!(
        snapshot.state,
        TaskState::Canceled | TaskState::Succeeded
    ));

    let _ = std::fs::remove_dir_all(root);
}

/// 检索契约夹具：一轮会话同时包含固定骨架（prompt / answer）与三张动态卡片。
///
/// - `fixture.answer`：轮次最终回答（`semantic_role = answer`）
/// - `antigravity.ambient`：动态角色 `ambient`
/// - `fixture.toolbox`：卡片名不含 `tool` 后缀，但语义角色是 `tool`
async fn seed_search_contract_fixture(service: &AppService, root: &std::path::Path) {
    use crate::backend::domain::{
        ConversationAdapter, ConversationAdapterKind, ConversationAdapterTrustState,
        ConversationPartKind, ConversationPartRole, ConversationSourceKind, ConversationStream,
        NormalizedConversationPart, NormalizedConversationSession, NormalizedConversationTurn,
    };

    let adapter_id = "fixture-contract".to_string();
    let source_id = format!("{adapter_id}-source");
    let now = "2026-01-01T00:00:00Z".to_string();
    let adapter = ConversationAdapter {
        id: adapter_id.clone(),
        name: "Fixture contract adapter".to_string(),
        kind: ConversationAdapterKind::External,
        version: "0.1.0".to_string(),
        enabled: true,
        manifest_path: Some(
            root.join("fixture-contract.json")
                .to_string_lossy()
                .to_string(),
        ),
        executable_path: None,
        content_hash: None,
        trusted_hash: None,
        trust_state: ConversationAdapterTrustState::Trusted,
        protocol_version: Some(1),
        capabilities: Vec::new(),
        input_kinds: vec![ConversationSourceKind::Directory],
        card_contract_version: None,
        card_kinds: Vec::new(),
        projection_version: Some(1),
        app_kind: None,
        created_at: now.clone(),
        updated_at: now.clone(),
    };
    let source = ConversationStream {
        id: source_id.clone(),
        adapter_id: adapter_id.clone(),
        name: "Fixture contract source".to_string(),
        kind: ConversationSourceKind::Directory,
        location: root.to_string_lossy().to_string(),
        config_json: None,
        created_at: now.clone(),
        updated_at: now.clone(),
    };
    let part = |kind: ConversationPartKind, text: &str, card_type: &str, role: &str| {
        NormalizedConversationPart {
            role: ConversationPartRole::Assistant,
            kind,
            text: Some(text.to_string()),
            language: None,
            command: None,
            cwd: None,
            status: None,
            exit_code: None,
            command_label: None,
            source_execution_id: None,
            content_card: None,
            metadata_json: Some(format!(
                r#"{{"content_card":{{"type":"{card_type}","semantic_role":"{role}","format":"markdown"}}}}"#
            )),
        }
    };
    let session = NormalizedConversationSession {
        external_id: "contract-session".to_string(),
        title: Some("Contract Fixture".to_string()),
        project_path: Some(root.join("project").to_string_lossy().to_string()),
        started_at: None,
        updated_at: None,
        source_locator: None,
        source_fingerprint: None,
        turns: vec![NormalizedConversationTurn {
            external_id: Some("turn-1".to_string()),
            turn_index: 0,
            prompt: "shared evidence prompt".to_string(),
            title: None,
            started_at: None,
            ended_at: None,
            model: None,
            parts: vec![
                part(
                    ConversationPartKind::Text,
                    "shared evidence answer",
                    "fixture.answer",
                    "answer",
                ),
                part(
                    ConversationPartKind::Tool,
                    "shared evidence ambient",
                    "antigravity.ambient",
                    "ambient",
                ),
                part(
                    ConversationPartKind::Tool,
                    "shared evidence toolbox",
                    "fixture.toolbox",
                    "tool",
                ),
            ],
            ..Default::default()
        }],
        ..Default::default()
    };

    let pool = service.db.pool();
    let tenant_id = service.tenant_id();
    crate::backend::store::upsert_conversation_adapter_sqlx(pool, tenant_id, &adapter)
        .await
        .expect("upsert contract adapter");
    service
        .declare_adapter_plugin_enabled(&adapter.id)
        .await
        .expect("declare contract adapter enabled");
    crate::backend::store::upsert_conversation_stream_sqlx(pool, tenant_id, &source)
        .await
        .expect("upsert contract source");
    crate::backend::store::import_conversation_sessions_sqlx(
        pool,
        tenant_id,
        &source,
        &[session],
        false,
    )
    .await
    .expect("import contract sessions");
}

fn contract_search_params(query: &str) -> ConversationSearchParams {
    ConversationSearchParams {
        record_kind: Some("session".to_string()),
        adapter_id: None,
        source_id: None,
        project_path: None,
        query: query.to_string(),
        content_types: Vec::new(),
        card_kinds: Vec::new(),
        semantic_roles: Vec::new(),
        include_prompts: None,
        include_cards: None,
        include_answers: None,
        since: None,
        until: None,
        timeline: false,
        limit: Some(20),
        offset: Some(0),
        search_options: None,
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn conversation_search_keeps_dynamic_roles_and_card_kinds_verbatim() {
    let root = std::env::temp_dir().join(format!(
        "assetiweave-search-contract-roles-{}",
        Uuid::new_v4()
    ));
    std::fs::create_dir_all(&root).expect("create contract root");
    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open contract service");
    seed_search_contract_fixture(&service, &root).await;

    let all = service
        .search_conversation_records(contract_search_params("shared evidence"))
        .await
        .expect("search every matched content");
    assert_eq!(all.total_count, 4, "prompt + answer + 2 process cards");

    // `content_types` 原样落到卡片种类：`tool` 不再被改写成语义角色桶。
    let mut tool_content_type = contract_search_params("shared evidence");
    tool_content_type.content_types =
        vec![crate::backend::domain::ConversationSearchCardType::new(
            "tool",
        )];
    let tool_content_type = service
        .search_conversation_records(tool_content_type)
        .await
        .expect("search by content type tool");
    assert_eq!(
        tool_content_type.total_count, 0,
        "content_types 不得再按旧五类语义角色分流"
    );

    // `semantic_roles` 只来自显式参数。
    let mut tool_role = contract_search_params("shared evidence");
    tool_role.semantic_roles = vec!["tool".to_string()];
    let tool_role = service
        .search_conversation_records(tool_role)
        .await
        .expect("search by explicit semantic role");
    assert_eq!(tool_role.total_count, 1);
    assert_eq!(tool_role.hits[0].card_type.as_str(), "fixture.toolbox");

    // 动态原始卡片名精确匹配。
    let mut ambient_kind = contract_search_params("shared evidence");
    ambient_kind.content_types = vec![crate::backend::domain::ConversationSearchCardType::new(
        "antigravity.ambient",
    )];
    let ambient_kind = service
        .search_conversation_records(ambient_kind)
        .await
        .expect("search by raw card kind");
    assert_eq!(ambient_kind.total_count, 1);
    assert_eq!(
        ambient_kind.hits[0].card_type.as_str(),
        "antigravity.ambient"
    );
    assert_eq!(
        ambient_kind.scope.content_types[0].as_str(),
        "antigravity.ambient"
    );
    assert!(ambient_kind.scope.semantic_roles.is_empty());

    // 历史别名 `question` 仍只表达「起始输入」。
    let mut question = contract_search_params("shared evidence");
    question.content_types = vec![crate::backend::domain::ConversationSearchCardType::new(
        "question",
    )];
    let question = service
        .search_conversation_records(question)
        .await
        .expect("search prompts by legacy question alias");
    assert_eq!(question.total_count, 1);
    assert_eq!(question.hits[0].card_type.as_str(), "prompt");

    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test(flavor = "multi_thread")]
async fn conversation_search_include_answers_filters_only_the_turn_answer() {
    let root = std::env::temp_dir().join(format!(
        "assetiweave-search-contract-answers-{}",
        Uuid::new_v4()
    ));
    std::fs::create_dir_all(&root).expect("create contract root");
    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open contract service");
    seed_search_contract_fixture(&service, &root).await;

    let with_answers = service
        .search_conversation_records(contract_search_params("shared evidence"))
        .await
        .expect("search including answers");
    assert!(with_answers
        .hits
        .iter()
        .any(|hit| hit.card_type.as_str() == "fixture.answer"));

    let mut without_answers = contract_search_params("shared evidence");
    without_answers.include_answers = Some(false);
    let without_answers = service
        .search_conversation_records(without_answers)
        .await
        .expect("search excluding answers");
    assert_eq!(without_answers.total_count, 3);
    assert!(without_answers
        .hits
        .iter()
        .all(|hit| hit.card_type.as_str() != "fixture.answer"));
    assert!(!without_answers.scope.include_answers);

    // 与 `include_prompts` 对称且互不影响。
    let mut prompts_only = contract_search_params("shared evidence");
    prompts_only.include_prompts = Some(true);
    prompts_only.include_cards = Some(false);
    prompts_only.include_answers = Some(false);
    let prompts_only = service
        .search_conversation_records(prompts_only)
        .await
        .expect("search prompts only");
    assert_eq!(prompts_only.total_count, 1);
    assert_eq!(prompts_only.hits[0].card_type.as_str(), "prompt");

    let mut cards_without_prompts = contract_search_params("shared evidence");
    cards_without_prompts.include_prompts = Some(false);
    cards_without_prompts.include_answers = Some(false);
    let cards_without_prompts = service
        .search_conversation_records(cards_without_prompts)
        .await
        .expect("search cards without prompts");
    assert_eq!(cards_without_prompts.total_count, 2);

    // 索引检索路径必须与事实回退扫描一致地尊重 `include_answers`。
    service
        .rebuild_conversation_search_index()
        .await
        .expect("rebuild conversation search index");
    let indexed = service
        .search_conversation_records(contract_search_params("shared evidence"))
        .await
        .expect("search indexed corpus");
    assert_eq!(indexed.backend, "tantivy");
    assert!(indexed
        .hits
        .iter()
        .any(|hit| hit.card_type.as_str() == "answer"));

    let mut indexed_without_answers = contract_search_params("shared evidence");
    indexed_without_answers.include_answers = Some(false);
    let indexed_without_answers = service
        .search_conversation_records(indexed_without_answers)
        .await
        .expect("search indexed corpus excluding answers");
    assert_eq!(indexed_without_answers.backend, "tantivy");
    assert!(!indexed_without_answers
        .hits
        .iter()
        .any(|hit| hit.card_type.as_str() == "answer"));
    assert_eq!(indexed_without_answers.total_count, 1);

    let mut indexed_answers_only = contract_search_params("shared evidence");
    indexed_answers_only.include_prompts = Some(false);
    indexed_answers_only.include_cards = Some(false);
    indexed_answers_only.include_answers = Some(true);
    let indexed_answers_only = service
        .search_conversation_records(indexed_answers_only)
        .await
        .expect("search indexed corpus answers only");
    assert_eq!(indexed_answers_only.backend, "tantivy");
    assert_eq!(indexed_answers_only.total_count, 1);
    assert_eq!(indexed_answers_only.hits[0].card_type.as_str(), "answer");

    let mut indexed_skeleton = contract_search_params("shared evidence");
    indexed_skeleton.include_prompts = Some(true);
    indexed_skeleton.include_cards = Some(false);
    indexed_skeleton.include_answers = Some(true);
    let indexed_skeleton = service
        .search_conversation_records(indexed_skeleton)
        .await
        .expect("search indexed corpus prompt + answer");
    assert_eq!(indexed_skeleton.backend, "tantivy");
    assert_eq!(indexed_skeleton.total_count, 2);

    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test(flavor = "multi_thread")]
async fn conversation_search_unions_card_kinds_and_semantic_roles_and_supports_answer_only() {
    let root = std::env::temp_dir().join(format!(
        "assetiweave-search-contract-union-{}",
        Uuid::new_v4()
    ));
    std::fs::create_dir_all(&root).expect("create union root");
    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open union service");
    seed_search_contract_fixture(&service, &root).await;

    // 共有 semantic_roles + 专属 card_kinds 取并集（SQLite 回退路径）。
    let mut union_cards = contract_search_params("shared evidence");
    union_cards.include_prompts = Some(false);
    union_cards.semantic_roles = vec!["tool".to_string()];
    union_cards.card_kinds = vec!["antigravity.ambient".to_string()];
    let union_cards = service
        .search_conversation_records(union_cards)
        .await
        .expect("search union of semantic_roles and card_kinds");
    assert_eq!(union_cards.backend, "legacy_scan");
    assert_eq!(union_cards.total_count, 2);

    // 共有 semantic_roles + Answer 骨架取并集（SQLite 回退路径）。
    let mut union_with_answer = contract_search_params("shared evidence");
    union_with_answer.include_prompts = Some(false);
    union_with_answer.semantic_roles = vec!["tool".to_string()];
    union_with_answer.card_kinds = vec!["answer".to_string()];
    let union_with_answer = service
        .search_conversation_records(union_with_answer)
        .await
        .expect("search union with answer");
    assert_eq!(union_with_answer.total_count, 2);
    assert!(union_with_answer
        .hits
        .iter()
        .any(|hit| hit.card_type.as_str() == "fixture.answer"));
    assert!(union_with_answer
        .hits
        .iter()
        .any(|hit| hit.card_type.as_str() == "fixture.toolbox"));

    // 关闭过程卡片但显式启用 include_answers（SQLite 回退路径）。
    let mut fallback_answers_only = contract_search_params("shared evidence");
    fallback_answers_only.include_prompts = Some(false);
    fallback_answers_only.include_cards = Some(false);
    fallback_answers_only.include_answers = Some(true);
    let fallback_answers_only = service
        .search_conversation_records(fallback_answers_only)
        .await
        .expect("search fallback answers only");
    assert_eq!(fallback_answers_only.total_count, 1);
    assert_eq!(
        fallback_answers_only.hits[0].card_type.as_str(),
        "fixture.answer"
    );

    let mut fallback_skeleton = contract_search_params("shared evidence");
    fallback_skeleton.include_prompts = Some(true);
    fallback_skeleton.include_cards = Some(false);
    fallback_skeleton.include_answers = Some(true);
    let fallback_skeleton = service
        .search_conversation_records(fallback_skeleton)
        .await
        .expect("search fallback prompt + answer");
    assert_eq!(fallback_skeleton.total_count, 2);

    let _ = std::fs::remove_dir_all(root);
}

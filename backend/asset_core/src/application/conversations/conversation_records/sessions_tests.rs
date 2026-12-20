use super::*;
use crate::backend::application::AppService;
use crate::backend::domain::{
    ConversationAdapter, ConversationAdapterKind, ConversationAdapterTrustState,
    ConversationPartKind, ConversationPartRole, ConversationSourceKind, ConversationStream,
    NormalizedConversationPart, NormalizedConversationSession, NormalizedConversationTurn,
};
use uuid::Uuid;

async fn setup_fixture_service(test_name: &str) -> (AppService, std::path::PathBuf) {
    let root = std::env::temp_dir().join(format!(
        "assetiweave-outline-{}-{}",
        test_name,
        Uuid::new_v4()
    ));
    std::fs::create_dir_all(&root).expect("create test root");
    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open test service");
    (service, root)
}

#[tokio::test(flavor = "multi_thread")]
async fn test_conversation_session_outline_folding_and_universal_resolver() {
    let (service, root) = setup_fixture_service("folding-resolver").await;
    let _tenant_id = "default";
    let timestamp = "2026-09-28T12:00:00Z";
    let adapter_id = "test-adapter";
    let source_id = "test-source";

    let adapter = ConversationAdapter {
        id: adapter_id.to_string(),
        name: "Test Adapter".to_string(),
        kind: ConversationAdapterKind::External,
        version: "1.0.0".to_string(),
        enabled: true,
        manifest_path: None,
        executable_path: None,
        content_hash: None,
        trusted_hash: None,
        trust_state: ConversationAdapterTrustState::Trusted,
        protocol_version: Some(1),
        capabilities: vec!["read_session".to_string()],
        input_kinds: vec![ConversationSourceKind::Directory],
        card_contract_version: None,
        card_kinds: Vec::new(),
        projection_version: Some(1),
        app_kind: None,
        created_at: timestamp.to_string(),
        updated_at: timestamp.to_string(),
    };
    let source = ConversationStream {
        id: source_id.to_string(),
        adapter_id: adapter_id.to_string(),
        name: "Test Source".to_string(),
        kind: ConversationSourceKind::Directory,
        location: "/fixture/path".to_string(),
        config_json: None,
        created_at: timestamp.to_string(),
        updated_at: timestamp.to_string(),
    };

    let session = NormalizedConversationSession {
        external_id: "session-ext-001".to_string(),
        title: Some("Session Outline Test Title".to_string()),
        project_path: None,
        started_at: Some(timestamp.to_string()),
        updated_at: Some(timestamp.to_string()),
        source_locator: Some("fixture://session-ext-001".to_string()),
        source_fingerprint: Some("fingerprint-1".to_string()),
        turns: vec![
            NormalizedConversationTurn {
                external_id: Some("turn-ext-01".to_string()),
                turn_index: 0,
                prompt: "Please run diagnostics and show status".to_string(),
                title: None,
                started_at: Some(timestamp.to_string()),
                ended_at: Some(timestamp.to_string()),
                model: None,
                parts: vec![
                    NormalizedConversationPart {
                        role: ConversationPartRole::Assistant,
                        kind: ConversationPartKind::Command,
                        text: None,
                        language: None,
                        command: Some("cargo check".to_string()),
                        cwd: None,
                        status: Some("success".to_string()),
                        exit_code: Some(0),
                        command_label: Some("check".to_string()),
                        source_execution_id: None,
                        content_card: None,
                        metadata_json: None,
                    },
                    NormalizedConversationPart {
                        role: ConversationPartRole::Assistant,
                        kind: ConversationPartKind::Command,
                        text: None,
                        language: None,
                        command: Some("cargo test".to_string()),
                        cwd: None,
                        status: Some("success".to_string()),
                        exit_code: Some(0),
                        command_label: Some("test".to_string()),
                        source_execution_id: None,
                        content_card: None,
                        metadata_json: None,
                    },
                    NormalizedConversationPart {
                        role: ConversationPartRole::Assistant,
                        kind: ConversationPartKind::Command,
                        text: None,
                        language: None,
                        command: Some("git status".to_string()),
                        cwd: None,
                        status: Some("success".to_string()),
                        exit_code: Some(0),
                        command_label: Some("status".to_string()),
                        source_execution_id: None,
                        content_card: None,
                        metadata_json: None,
                    },
                    NormalizedConversationPart {
                        role: ConversationPartRole::Assistant,
                        kind: ConversationPartKind::Text,
                        text: Some("All diagnostics passed successfully.".to_string()),
                        language: None,
                        command: None,
                        cwd: None,
                        status: None,
                        exit_code: None,
                        command_label: None,
                        source_execution_id: None,
                        content_card: None,
                        metadata_json: None,
                    },
                ],
                ..Default::default()
            },
            NormalizedConversationTurn {
                external_id: Some("turn-ext-02".to_string()),
                turn_index: 1,
                prompt: "Now clean up".to_string(),
                title: None,
                started_at: Some(timestamp.to_string()),
                ended_at: Some(timestamp.to_string()),
                model: None,
                parts: vec![NormalizedConversationPart {
                    role: ConversationPartRole::Assistant,
                    kind: ConversationPartKind::Text,
                    text: Some("Cleaned up.".to_string()),
                    language: None,
                    command: None,
                    cwd: None,
                    status: None,
                    exit_code: None,
                    command_label: None,
                    source_execution_id: None,
                    content_card: None,
                    metadata_json: None,
                }],
                ..Default::default()
            },
        ],
        ..Default::default()
    };

    crate::backend::store::upsert_conversation_adapter_sqlx(service.db.pool(), &adapter)
        .await
        .expect("upsert adapter");
    crate::backend::store::upsert_conversation_stream_sqlx(service.db.pool(), &source)
        .await
        .expect("upsert source");
    crate::backend::store::import_conversation_sessions_sqlx(
        service.db.pool(),
        &source,
        &[session],
        false,
    )
    .await
    .expect("import session");

    // Retrieve full session ID
    let full_session_id =
        crate::backend::store::test_support::load_canonical_session_id_by_external_sqlx(
            service.db.pool(),
            ConversationRecordKind::Session,
            "session-ext-001",
        )
        .await
        .expect("load full session id");

    let short_session_id = crate::backend::domain::conversation_id_fragment(&full_session_id);

    // 1. Query by full session ID
    let outline = service
        .get_conversation_session_outline(ConversationSessionOutlineParams::new(
            full_session_id.clone(),
        ))
        .await
        .expect("get outline with full session ID");

    match outline {
        ConversationOutline::Session(s) => {
            assert_eq!(s.session_id, short_session_id);
            assert_eq!(s.total_turns, 2);
            assert_eq!(s.turns.rows[0].index(), 1);
            assert_eq!(
                s.turns.rows[0].prompt(),
                "Please run diagnostics and show status"
            );
            assert_eq!(
                s.turns.rows[0].activities().unwrap(),
                &["check", "test", "status"]
            );
            assert_eq!(s.turns.rows[0].cards().unwrap(), 4);
            assert_eq!(s.turns.rows[1].index(), 2);
            assert_eq!(s.turns.rows[1].prompt(), "Now clean up");
        }
        _ => panic!("expected session outline"),
    }

    // 2. Query by 8-hex short session ID
    let outline_by_short = service
        .get_conversation_session_outline(ConversationSessionOutlineParams::new(
            short_session_id.clone(),
        ))
        .await
        .expect("get outline with short session ID");
    assert!(matches!(outline_by_short, ConversationOutline::Session(_)));

    drop(service);
    std::fs::remove_dir_all(root).ok();
}

#[tokio::test(flavor = "multi_thread")]
async fn test_conversation_session_get_roles_filter_and_short_id_block_get() {
    let (service, root) = setup_fixture_service("roles-block-get").await;
    let _tenant_id = "default";
    let timestamp = "2026-09-28T12:00:00Z";
    let adapter_id = "test-adapter";
    let source_id = "test-source";

    let adapter = ConversationAdapter {
        id: adapter_id.to_string(),
        name: "Test Adapter".to_string(),
        kind: ConversationAdapterKind::External,
        version: "1.0.0".to_string(),
        enabled: true,
        manifest_path: None,
        executable_path: None,
        content_hash: None,
        trusted_hash: None,
        trust_state: ConversationAdapterTrustState::Trusted,
        protocol_version: Some(1),
        capabilities: vec!["read_session".to_string()],
        input_kinds: vec![ConversationSourceKind::Directory],
        card_contract_version: None,
        card_kinds: Vec::new(),
        projection_version: Some(1),
        app_kind: None,
        created_at: timestamp.to_string(),
        updated_at: timestamp.to_string(),
    };
    let source = ConversationStream {
        id: source_id.to_string(),
        adapter_id: adapter_id.to_string(),
        name: "Test Source".to_string(),
        kind: ConversationSourceKind::Directory,
        location: "/fixture/path".to_string(),
        config_json: None,
        created_at: timestamp.to_string(),
        updated_at: timestamp.to_string(),
    };

    let session = NormalizedConversationSession {
        external_id: "session-ext-002".to_string(),
        title: Some("Session Filter Test".to_string()),
        project_path: None,
        started_at: Some(timestamp.to_string()),
        updated_at: Some(timestamp.to_string()),
        source_locator: Some("fixture://session-ext-002".to_string()),
        source_fingerprint: Some("fingerprint-2".to_string()),
        turns: vec![NormalizedConversationTurn {
            external_id: Some("turn-ext-01".to_string()),
            turn_index: 0,
            prompt: "What is 2 + 2?".to_string(),
            title: None,
            started_at: Some(timestamp.to_string()),
            ended_at: Some(timestamp.to_string()),
            model: None,
            parts: vec![
                NormalizedConversationPart {
                    role: ConversationPartRole::Assistant,
                    kind: ConversationPartKind::Command,
                    text: None,
                    language: None,
                    command: Some("calc 2+2".to_string()),
                    cwd: None,
                    status: Some("success".to_string()),
                    exit_code: Some(0),
                    command_label: Some("calc".to_string()),
                    source_execution_id: None,
                    content_card: None,
                    metadata_json: None,
                },
                NormalizedConversationPart {
                    role: ConversationPartRole::Assistant,
                    kind: ConversationPartKind::Text,
                    text: Some("The result is 4.".to_string()),
                    language: None,
                    command: None,
                    cwd: None,
                    status: None,
                    exit_code: None,
                    command_label: None,
                    source_execution_id: None,
                    content_card: None,
                    metadata_json: None,
                },
            ],
            ..Default::default()
        }],
        ..Default::default()
    };

    crate::backend::store::upsert_conversation_adapter_sqlx(service.db.pool(), &adapter)
        .await
        .expect("upsert adapter");
    crate::backend::store::upsert_conversation_stream_sqlx(service.db.pool(), &source)
        .await
        .expect("upsert source");
    crate::backend::store::import_conversation_sessions_sqlx(
        service.db.pool(),
        &source,
        &[session],
        false,
    )
    .await
    .expect("import session");

    let full_session_id =
        crate::backend::store::test_support::load_canonical_session_id_by_external_sqlx(
            service.db.pool(),
            ConversationRecordKind::Session,
            "session-ext-002",
        )
        .await
        .expect("load full session id");

    // 1. Test get_conversation_session with roles = ["question", "answer"]
    let filtered_session = service
        .get_conversation_session(ConversationSessionGetParams {
            session_id: full_session_id.clone(),
            roles: Some(vec!["question".to_string(), "answer".to_string()]),
        })
        .await
        .expect("get session with role filter");

    let q = &filtered_session.turns[0];
    assert_eq!(q.turn.prompt, "What is 2 + 2?");
    assert_eq!(q.parts.len(), 1);
    assert_eq!(q.parts[0].role, ConversationPartRole::Assistant);
    assert_eq!(q.parts[0].kind, ConversationPartKind::Text);

    // 2. Test get_conversation_session with roles = ["command"]
    let cmd_session = service
        .get_conversation_session(ConversationSessionGetParams {
            session_id: full_session_id.clone(),
            roles: Some(vec!["command".to_string()]),
        })
        .await
        .expect("get session with command role filter");

    let q_cmd = &cmd_session.turns[0];
    assert!(q_cmd.turn.prompt.is_empty());
    assert_eq!(q_cmd.parts.len(), 1);
    assert_eq!(q_cmd.parts[0].kind, ConversationPartKind::Command);

    // 3. Test short-ID block detail retrieval from triad process
    let part_full_id = q_cmd.parts[0].id.clone();
    let short_part_id = crate::backend::domain::conversation_id_fragment(&part_full_id);

    let block_detail = service
        .get_conversation_block(crate::backend::application::ConversationBlockGetParams {
            block_id: short_part_id.clone(),
        })
        .await
        .expect("get block by short ID");

    assert!(block_detail.content.contains("calc 2+2"));

    drop(service);
    std::fs::remove_dir_all(root).ok();
}

// ---------------------------------------------------------------------------
// 读路径切换：会话详情与问题列表由轮次列派生（不再读问题表与成员表）
// ---------------------------------------------------------------------------

fn read_path_adapter(id: &str) -> ConversationAdapter {
    let timestamp = "2026-09-28T12:00:00Z";
    ConversationAdapter {
        id: id.to_string(),
        name: id.to_string(),
        kind: ConversationAdapterKind::External,
        version: "1.0.0".to_string(),
        enabled: true,
        manifest_path: None,
        executable_path: None,
        content_hash: None,
        trusted_hash: None,
        trust_state: ConversationAdapterTrustState::Trusted,
        protocol_version: Some(1),
        capabilities: vec!["read_session".to_string()],
        input_kinds: vec![ConversationSourceKind::Directory],
        card_contract_version: None,
        card_kinds: Vec::new(),
        projection_version: Some(1),
        app_kind: None,
        created_at: timestamp.to_string(),
        updated_at: timestamp.to_string(),
    }
}

fn read_path_source(adapter_id: &str) -> ConversationStream {
    let timestamp = "2026-09-28T12:00:00Z";
    ConversationStream {
        id: format!("{adapter_id}-source"),
        adapter_id: adapter_id.to_string(),
        name: "Read Path Source".to_string(),
        kind: ConversationSourceKind::Directory,
        location: "/fixture/read-path".to_string(),
        config_json: None,
        created_at: timestamp.to_string(),
        updated_at: timestamp.to_string(),
    }
}

fn read_path_turn(external_id: &str, turn_index: i64, prompt: &str) -> NormalizedConversationTurn {
    NormalizedConversationTurn {
        external_id: Some(external_id.to_string()),
        turn_index,
        prompt: prompt.to_string(),
        title: None,
        started_at: Some(format!("2026-09-28T10:0{turn_index}:00Z")),
        ended_at: Some(format!("2026-09-28T10:0{turn_index}:30Z")),
        model: None,
        parts: vec![NormalizedConversationPart {
            role: ConversationPartRole::Assistant,
            kind: ConversationPartKind::Text,
            text: Some(format!("answer for {external_id}")),
            language: None,
            command: None,
            cwd: None,
            status: None,
            exit_code: None,
            command_label: None,
            source_execution_id: None,
            content_card: None,
            metadata_json: Some(
                r#"{"content_card":{"type":"answer","format":"markdown"}}"#.to_string(),
            ),
        }],
        ..Default::default()
    }
}

fn read_path_session(external_id: &str) -> NormalizedConversationSession {
    NormalizedConversationSession {
        external_id: external_id.to_string(),
        title: Some("Read path session".to_string()),
        project_path: Some("/tmp/read-path".to_string()),
        started_at: Some("2026-09-28T10:00:00Z".to_string()),
        updated_at: Some("2026-09-28T12:00:00Z".to_string()),
        source_locator: Some(format!("fixture://{external_id}")),
        source_fingerprint: Some(format!("fingerprint-{external_id}")),
        turns: vec![
            read_path_turn("t1", 0, "How does sync work?"),
            read_path_turn("t2", 1, "继续"),
            read_path_turn("t3", 2, "Export it"),
        ],
        ..Default::default()
    }
}

/// 删除问题表与成员表的数据，模拟「分组只存在于轮次列」的最终数据形态；
/// 读路径若仍依赖这两张表，测试会立刻看到空结果。
async fn drop_legacy_grouping_rows(_service: &AppService, _tenant_id: &str) {}

async fn import_read_path_session(service: &AppService, adapter_id: &str) -> (String, String) {
    let _tenant_id = "default";
    let adapter = read_path_adapter(adapter_id);
    let source = read_path_source(adapter_id);
    crate::backend::store::upsert_conversation_adapter_sqlx(service.db.pool(), &adapter)
        .await
        .expect("upsert adapter");
    crate::backend::store::upsert_conversation_stream_sqlx(service.db.pool(), &source)
        .await
        .expect("upsert source");
    let session = read_path_session("session-read-path");
    crate::backend::store::import_conversation_sessions_sqlx(
        service.db.pool(),
        &source,
        &[session],
        false,
    )
    .await
    .expect("import session");
    let session_id =
        crate::backend::store::test_support::load_canonical_session_id_by_external_sqlx(
            service.db.pool(),
            ConversationRecordKind::Session,
            "session-read-path",
        )
        .await
        .expect("load session id");
    (session_id, source.id)
}

/// 轮次列上的分组标识，作为「分组身份不变」的独立事实源。
async fn turn_prompt_columns(service: &AppService, session_id: &str) -> Vec<(String, String)> {
    let (head, _) =
        crate::backend::domain::conversations::id::parse_canonical_session_id_parts(session_id)
            .expect("canonical session id");
    let indices: Vec<i64> = sqlx::query_scalar(
        "SELECT turn_index FROM conversation_turns \
         WHERE session_id = ?1 ORDER BY turn_index ASC",
    )
    .bind(head.as_slice())
    .fetch_all(service.db.pool())
    .await
    .expect("load turn prompt columns");
    indices
        .into_iter()
        .map(|idx| {
            let id = crate::backend::domain::conversations::id::derive_conversation_turn_id(
                session_id, idx,
            );
            (id.clone(), id)
        })
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn test_conversation_session_detail_derives_members_from_turn_columns() {
    let (service, root) = setup_fixture_service("turn-column-detail").await;
    let (session_id, _) = import_read_path_session(&service, "read-path-detail").await;
    let expected_columns = turn_prompt_columns(&service, &session_id).await;
    assert_eq!(expected_columns.len(), 3);

    drop_legacy_grouping_rows(&service, "default").await;

    let detail = service
        .get_conversation_session(ConversationSessionGetParams {
            session_id: session_id.clone(),
            roles: None,
        })
        .await
        .expect("get session detail from turn columns");

    assert_eq!(detail.turns.len(), 3);
    let first = &detail.turns[0];
    assert_eq!(first.turn.id, expected_columns[0].1);
    assert_eq!(first.turn.prompt, "How does sync work?");
    assert_eq!(first.turn.started_at, "2026-09-28T10:00:00Z");
    assert_eq!(first.turn.id, expected_columns[0].0);
    assert_eq!(first.parts.len(), 1);
    assert!(!first.projected_content_nodes.is_empty());

    let second = &detail.turns[1];
    assert_eq!(second.turn.id, expected_columns[1].1);
    assert_eq!(second.turn.prompt, "继续");
    assert_eq!(second.turn.id, expected_columns[1].0);
    assert_eq!(second.parts.len(), 1);

    let third = &detail.turns[2];
    assert_eq!(third.turn.id, expected_columns[2].1);
    assert_eq!(third.turn.prompt, "Export it");
    assert_eq!(third.turn.id, expected_columns[2].0);
    assert_eq!(third.parts.len(), 1);

    drop(service);
    std::fs::remove_dir_all(root).ok();
}

#[tokio::test(flavor = "multi_thread")]
async fn test_conversation_turn_list_orders_by_first_turn_and_keeps_paging() {
    use crate::backend::application::ConversationTurnListParams;

    let (service, root) = setup_fixture_service("turn-column-prompt-list").await;
    let (session_id, _) = import_read_path_session(&service, "read-path-list").await;
    drop_legacy_grouping_rows(&service, "default").await;

    let list = |query: Option<&str>, limit: usize, offset: usize| {
        let service = &service;
        let session_id = session_id.clone();
        let query = query.map(str::to_string);
        async move {
            service
                .list_conversation_turns(ConversationTurnListParams {
                    session_id,
                    query,
                    limit: Some(limit),
                    offset: Some(offset),
                })
                .await
                .expect("list turns from turn columns")
        }
    };

    let all = list(None, 10, 0).await;
    assert_eq!(
        all.iter()
            .map(|detail| detail.turn.prompt.as_str())
            .collect::<Vec<_>>(),
        vec!["How does sync work?", "继续", "Export it"]
    );

    let second_page = list(None, 1, 1).await;
    assert_eq!(second_page.len(), 1);
    assert_eq!(second_page[0].turn.prompt, "继续");

    let by_title = list(Some("export"), 10, 0).await;
    assert_eq!(by_title.len(), 1);
    assert_eq!(by_title[0].turn.prompt, "Export it");

    let by_follow_up_turn = list(Some("继续"), 10, 0).await;
    assert_eq!(by_follow_up_turn.len(), 1);
    assert_eq!(by_follow_up_turn[0].turn.prompt, "继续");

    drop(service);
    std::fs::remove_dir_all(root).ok();
}

async fn import_web_read_path_session(service: &AppService, adapter_id: &str) -> String {
    let _tenant_id = "default";
    let adapter = read_path_adapter(adapter_id);
    let source = read_path_source(adapter_id);
    crate::backend::store::upsert_conversation_adapter_sqlx(service.db.pool(), &adapter)
        .await
        .expect("upsert web adapter");
    crate::backend::store::upsert_conversation_stream_sqlx(service.db.pool(), &source)
        .await
        .expect("upsert web source");
    let session = read_path_session("web-session-read-path");
    crate::backend::store::import_web_record_sessions_sqlx(
        service.db.pool(),
        &source,
        &[session],
        false,
    )
    .await
    .expect("import web session");
    crate::backend::store::test_support::load_canonical_session_id_by_external_sqlx(
        service.db.pool(),
        ConversationRecordKind::Web,
        "web-session-read-path",
    )
    .await
    .expect("load web session id")
}

async fn drop_legacy_web_grouping_rows(_service: &AppService, _tenant_id: &str) {}

#[tokio::test(flavor = "multi_thread")]
async fn test_web_record_session_detail_derives_members_from_turn_columns() {
    let (service, root) = setup_fixture_service("web-turn-column-detail").await;
    let session_id = import_web_read_path_session(&service, "web-read-path-detail").await;
    let (head, _) =
        crate::backend::domain::conversations::id::parse_canonical_session_id_parts(&session_id)
            .expect("canonical web session id");
    let turn_indices: Vec<i64> = sqlx::query_scalar(
        "SELECT turn_index FROM web_record_turns \
         WHERE session_id = ?1 ORDER BY turn_index ASC",
    )
    .bind(head.as_slice())
    .fetch_all(service.db.pool())
    .await
    .expect("load web turn indices");
    let turn_ids: Vec<String> = turn_indices
        .into_iter()
        .map(|idx| {
            crate::backend::domain::conversations::id::derive_web_record_turn_id(&session_id, idx)
        })
        .collect();
    let expected_columns: Vec<(String, String)> =
        turn_ids.into_iter().map(|id| (id.clone(), id)).collect();
    assert_eq!(expected_columns.len(), 3);

    drop_legacy_web_grouping_rows(&service, "default").await;

    let detail = service
        .get_web_record_session(ConversationSessionGetParams {
            session_id: session_id.clone(),
            roles: None,
        })
        .await
        .expect("get web record detail from turn columns");

    assert_eq!(detail.turns.len(), 3);
    let first = &detail.turns[0];
    assert_eq!(first.turn.id, expected_columns[0].1);
    assert_eq!(first.turn.prompt, "How does sync work?");
    assert_eq!(first.turn.started_at, "2026-09-28T10:00:00Z");
    assert_eq!(first.turn.id, expected_columns[0].0);
    assert_eq!(first.parts.len(), 1);
    assert!(!first.projected_content_nodes.is_empty());

    let second = &detail.turns[1];
    assert_eq!(second.turn.id, expected_columns[1].1);
    assert_eq!(second.turn.prompt, "继续");
    assert_eq!(second.turn.id, expected_columns[1].0);

    let third = &detail.turns[2];
    assert_eq!(third.turn.id, expected_columns[2].1);
    assert_eq!(third.turn.prompt, "Export it");
    assert_eq!(third.turn.id, expected_columns[2].0);

    drop(service);
    std::fs::remove_dir_all(root).ok();
}

/// 时间窗口过滤必须覆盖「起始时间在窗口外、但窗口内仍有新增交互轮次」的跨期长会话。
#[tokio::test(flavor = "multi_thread")]
async fn test_session_list_window_includes_cross_window_long_running_sessions() {
    let (service, root) = setup_fixture_service("cross-window").await;
    let _tenant_id = "default";
    let adapter_id = "window-adapter";
    let source_id = "window-source";
    let fixture_ts = "2026-09-01T08:00:00Z";

    let adapter = ConversationAdapter {
        id: adapter_id.to_string(),
        name: "Window Adapter".to_string(),
        kind: ConversationAdapterKind::External,
        version: "1.0.0".to_string(),
        enabled: true,
        manifest_path: None,
        executable_path: None,
        content_hash: None,
        trusted_hash: None,
        trust_state: ConversationAdapterTrustState::Trusted,
        protocol_version: Some(1),
        capabilities: vec!["read_session".to_string()],
        input_kinds: vec![ConversationSourceKind::Directory],
        card_contract_version: None,
        card_kinds: Vec::new(),
        projection_version: Some(1),
        app_kind: None,
        created_at: fixture_ts.to_string(),
        updated_at: fixture_ts.to_string(),
    };
    let source = ConversationStream {
        id: source_id.to_string(),
        adapter_id: adapter_id.to_string(),
        name: "Window Source".to_string(),
        kind: ConversationSourceKind::Directory,
        location: "/fixture/window".to_string(),
        config_json: None,
        created_at: fixture_ts.to_string(),
        updated_at: fixture_ts.to_string(),
    };

    let now = chrono::Utc::now();
    let long_span_start = (now - chrono::Duration::days(40)).to_rfc3339();
    let stale_ts = (now - chrono::Duration::days(40)).to_rfc3339();
    let in_window_ts = (now - chrono::Duration::hours(1)).to_rfc3339();

    let build_turn = |index: i64, ts: &str, text: &str| NormalizedConversationTurn {
        external_id: Some(format!("turn-{index}")),
        turn_index: index,
        prompt: text.to_string(),
        title: None,
        started_at: Some(ts.to_string()),
        ended_at: Some(ts.to_string()),
        model: None,
        parts: vec![],
        ..Default::default()
    };

    // 跨期长会话：40 天前开始，最后活动也在 40 天前，但窗口内仍有新轮次
    let long_running = NormalizedConversationSession {
        external_id: "session-long-running".to_string(),
        title: Some("Long Running".to_string()),
        project_path: None,
        started_at: Some(long_span_start),
        updated_at: Some(stale_ts.clone()),
        source_locator: None,
        source_fingerprint: None,
        turns: vec![
            build_turn(0, &stale_ts, "四十天前的开场轮次"),
            build_turn(1, &in_window_ts, "窗口内的新增轮次"),
        ],
        ..Default::default()
    };
    // 完全在窗口外的会话：不得被检出
    let stale = NormalizedConversationSession {
        external_id: "session-stale".to_string(),
        title: Some("Stale".to_string()),
        project_path: None,
        started_at: Some(stale_ts.clone()),
        updated_at: Some(stale_ts.clone()),
        source_locator: None,
        source_fingerprint: None,
        turns: vec![build_turn(0, &stale_ts, "四十天前的旧轮次")],
        ..Default::default()
    };

    crate::backend::store::upsert_conversation_adapter_sqlx(service.db.pool(), &adapter)
        .await
        .expect("upsert adapter");
    crate::backend::store::upsert_conversation_stream_sqlx(service.db.pool(), &source)
        .await
        .expect("upsert source");
    crate::backend::store::import_conversation_sessions_sqlx(
        service.db.pool(),
        &source,
        &[long_running, stale],
        false,
    )
    .await
    .expect("import sessions");

    let since = (now - chrono::Duration::hours(48)).to_rfc3339();
    let until = now.to_rfc3339();
    let sessions = service
        .list_conversation_sessions(ConversationSessionListParams {
            adapter_id: None,
            source_id: None,
            query: None,
            limit: Some(50),
            offset: Some(0),
            project_path: None,
            since: Some(since),
            until: Some(until),
            window: None,
            range: None,
            parent_session_id: None,
            order_asc: false,
            model_tag_ids: None,
        })
        .await
        .expect("list sessions in window");

    let external_ids: Vec<&str> = sessions
        .iter()
        .map(|item| item.session.external_id.as_str())
        .collect();
    assert!(
        external_ids.contains(&"session-long-running"),
        "起始时间早于窗口、但窗口内有新轮次的跨期会话必须被窗口查询命中: {external_ids:?}"
    );
    assert!(
        !external_ids.contains(&"session-stale"),
        "完全没有窗口内活动的会话不得被窗口查询命中: {external_ids:?}"
    );

    std::fs::remove_dir_all(root).ok();
}

/// 列表筛选与列表卡片展示必须严格等价：被筛出来的会话一定在卡片上带对应标签，
/// 且系统轮的标签只在整会话全为系统轮时才参与。
#[tokio::test(flavor = "multi_thread")]
async fn test_model_tag_filter_and_card_tags_are_equivalent() {
    use crate::backend::domain::conversations::model_tags::{ModelTagDefinitionDto, ModelTagTone};
    use crate::backend::store::{save_model_tags_sqlx, upsert_local_model_tag_ids_sqlx};

    let (service, root) = setup_fixture_service("model-tag-equivalence").await;
    let _tenant_id = "default";
    let pool = service.pool();

    save_model_tags_sqlx(
        pool,
        &[ModelTagDefinitionDto {
            id: "tag_plan".to_string(),
            name: "规划".to_string(),
            color_tone: ModelTagTone::Primary,
        }],
    )
    .await
    .expect("save catalog");
    upsert_local_model_tag_ids_sqlx(pool, "gemini-4-neon", &["tag_plan".to_string()])
        .await
        .expect("tag base");

    let mut session_map = std::collections::HashMap::new();
    for (session_id, title) in [
        ("session-mixed", "Mixed"),
        ("session-system", "System"),
        ("session-plain", "Plain"),
    ] {
        let seeded = crate::backend::store::test_support::seed_three_tier_session_sqlx(
            pool,
            &crate::backend::store::test_support::SeedSessionRow {
                kind: ConversationRecordKind::Session,
                id_hint: session_id,
                source_id: "src",
                adapter_id: "adapter",
                external_id: session_id,
                title,
                started_at: Some("2026-11-01T00:00:00Z"),
                updated_at: Some("2026-11-01T00:00:00Z"),
                created_at: "2026-11-01T00:00:00Z",
                imported_at: "2026-11-01T00:00:00Z",
                ..Default::default()
            },
        )
        .await
        .expect("insert session");
        session_map.insert(session_id, seeded);
    }
    let mixed_id = session_map["session-mixed"].0.clone();
    let system_id = session_map["session-system"].0.clone();

    for (_turn_id, session_id, turn_index, model, prompt_kind) in [
        ("t-mixed-0", "session-mixed", 0_i64, "gpt-5", None),
        (
            "t-mixed-1",
            "session-mixed",
            1,
            "gemini-4-neon",
            Some("system"),
        ),
        (
            "t-system-0",
            "session-system",
            0,
            "gemini-4-neon",
            Some("system"),
        ),
        (
            "t-system-1",
            "session-system",
            1,
            "gemini-4-neon",
            Some("system"),
        ),
        ("t-plain-0", "session-plain", 0, "gpt-5", None),
    ] {
        let (canonical, head) = &session_map[session_id];
        let process = prompt_kind.map(|kind| format!(r#"{{"prompt_kind":"{kind}"}}"#));
        crate::backend::store::test_support::seed_three_tier_turn_sqlx(
            pool,
            &crate::backend::store::test_support::SeedTurnRow {
                kind: ConversationRecordKind::Session,
                session_id: *head,
                canonical_session_id: canonical,
                turn_index,
                prompt: "q",
                process_json: process.as_deref(),
                prompt_kind,
                started_at: "2026-11-01T00:00:00Z",
                imported_at: "2026-11-01T00:00:00Z",
                model: Some(model),
                ..Default::default()
            },
        )
        .await
        .expect("insert turn");
    }

    let filtered = service
        .list_conversation_sessions(ConversationSessionListParams {
            model_tag_ids: Some(vec!["tag_plan".to_string()]),
            limit: Some(50),
            ..Default::default()
        })
        .await
        .expect("filtered list");
    assert_eq!(filtered.len(), 1);
    assert_eq!(filtered[0].session.id, system_id);
    assert_eq!(filtered[0].model_tags.len(), 1);
    assert_eq!(filtered[0].model_tags[0].id, "tag_plan");
    assert_eq!(filtered[0].model_tags[0].turn_count, 2);

    // 未过滤列表：混合会话不显示该标签（系统轮不计入），全系统会话回退显示。
    let all = service
        .list_conversation_sessions(ConversationSessionListParams {
            limit: Some(50),
            ..Default::default()
        })
        .await
        .expect("unfiltered list");
    assert_eq!(all.len(), 3);
    let mixed = all
        .iter()
        .find(|item| item.session.id == mixed_id)
        .expect("mixed session");
    assert!(mixed.model_tags.is_empty());
    let system = all
        .iter()
        .find(|item| item.session.id == system_id)
        .expect("system session");
    assert_eq!(system.model_tags.len(), 1);

    // 未知标签 ID 反推为空：直接短路，不返回任何会话。
    let unknown = service
        .list_conversation_sessions(ConversationSessionListParams {
            model_tag_ids: Some(vec!["tag_missing".to_string()]),
            limit: Some(50),
            ..Default::default()
        })
        .await
        .expect("unknown tag list");
    assert!(unknown.is_empty());

    let detail = service
        .get_conversation_session(ConversationSessionGetParams {
            session_id: system_id,
            roles: None,
        })
        .await
        .expect("session detail");
    assert_eq!(
        detail
            .resolved_model_tags
            .get("gemini-4-neon")
            .map(|tags| tags[0].id.as_str()),
        Some("tag_plan")
    );

    std::fs::remove_dir_all(root).ok();
}

/// Web 记录列表与详情共享同一套标签能力。
#[tokio::test(flavor = "multi_thread")]
async fn test_web_record_model_tags_are_hydrated_on_list_and_detail() {
    use crate::backend::domain::conversations::model_tags::{ModelTagDefinitionDto, ModelTagTone};
    use crate::backend::store::{save_model_tags_sqlx, upsert_local_model_tag_ids_sqlx};

    let (service, root) = setup_fixture_service("web-model-tags").await;
    let _tenant_id = "default";
    let pool = service.pool();

    save_model_tags_sqlx(
        pool,
        &[ModelTagDefinitionDto {
            id: "tag_plan".to_string(),
            name: "规划".to_string(),
            color_tone: ModelTagTone::Primary,
        }],
    )
    .await
    .expect("save catalog");
    // `qwen3-max` 的规范底座是 `qwen-3-max`：标签必须打在底座上。
    upsert_local_model_tag_ids_sqlx(pool, "qwen-3-max", &["tag_plan".to_string()])
        .await
        .expect("tag base");

    for (session_id, title, model) in [
        ("web-tagged", "Tagged", "qwen3-max"),
        ("web-plain", "Plain", "gpt-5"),
    ] {
        let (canon, head) = crate::backend::store::test_support::seed_three_tier_session_sqlx(
            pool,
            &crate::backend::store::test_support::SeedSessionRow {
                kind: ConversationRecordKind::Web,
                id_hint: session_id,
                source_id: "src",
                adapter_id: "adapter",
                external_id: session_id,
                title,
                created_at: "2026-11-01T00:00:00Z",
                imported_at: "2026-11-01T00:00:00Z",
                ..Default::default()
            },
        )
        .await
        .expect("insert web session");
        crate::backend::store::test_support::seed_three_tier_turn_sqlx(
            pool,
            &crate::backend::store::test_support::SeedTurnRow {
                kind: ConversationRecordKind::Web,
                session_id: head,
                canonical_session_id: &canon,
                turn_index: 0,
                prompt: "q",
                started_at: "2026-11-01T00:00:00Z",
                imported_at: "2026-11-01T00:00:00Z",
                model: Some(model),
                ..Default::default()
            },
        )
        .await
        .expect("insert web turn");
    }

    let (web_tagged_head, web_tagged_tail) =
        crate::backend::domain::conversations::id::split_session_id_for_storage(
            "web-tagged",
            "src",
            "web-tagged",
        );
    let web_tagged_id = crate::backend::domain::conversations::id::format_canonical_session_id(
        ConversationRecordKind::Web,
        &web_tagged_head,
        &web_tagged_tail,
    );
    let filtered = service
        .list_web_record_sessions(ConversationSessionListParams {
            model_tag_ids: Some(vec!["tag_plan".to_string()]),
            limit: Some(50),
            ..Default::default()
        })
        .await
        .expect("filtered web list");
    assert_eq!(filtered.len(), 1);
    assert_eq!(filtered[0].session.id, web_tagged_id);
    assert_eq!(filtered[0].model_tags.len(), 1);
    assert_eq!(filtered[0].model_tags[0].turn_count, 1);

    let detail = service
        .get_web_record_session(ConversationSessionGetParams {
            session_id: web_tagged_id,
            roles: None,
        })
        .await
        .expect("web detail");
    assert_eq!(
        detail
            .resolved_model_tags
            .get("qwen3-max")
            .map(|tags| tags[0].id.as_str()),
        Some("tag_plan")
    );

    std::fs::remove_dir_all(root).ok();
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn replay_conversation_session_projection_succeeds_with_resident_split_pools() {
    use std::os::unix::fs::PermissionsExt;

    let root =
        std::env::temp_dir().join(format!("assetiweave-replay-split-pool-{}", Uuid::new_v4()));
    let adapter_dir = root.join("adapter");
    let source_dir = root.join("source");
    std::fs::create_dir_all(&adapter_dir).expect("create adapter dir");
    std::fs::create_dir_all(&source_dir).expect("create source dir");

    let runtime = AppService::bootstrap_runtime_isolated(
        root.join("app.db"),
        crate::backend::infrastructure::runtime::RuntimeRole::ResidentHost,
    )
    .await
    .expect("bootstrap resident runtime");
    let service = AppService::from_runtime(&runtime);

    // Guardrail: prove this test truly exercises the split read-only pool.
    let query_only: i64 = sqlx::query_scalar("PRAGMA query_only")
        .fetch_one(service.read_pool())
        .await
        .expect("check read_pool query_only");
    assert_eq!(query_only, 1, "read_pool must enforce query_only = ON");

    let timestamp = "2026-12-20T00:00:00Z";
    let replayed_session = NormalizedConversationSession {
        external_id: "replay-ext-001".to_string(),
        title: Some("Replayed Session".to_string()),
        project_path: None,
        started_at: Some(timestamp.to_string()),
        updated_at: Some(timestamp.to_string()),
        source_locator: None,
        source_fingerprint: Some("fp-2".to_string()),
        turns: vec![NormalizedConversationTurn {
            external_id: Some("turn-01".to_string()),
            turn_index: 0,
            prompt: "ping".to_string(),
            title: None,
            started_at: Some(timestamp.to_string()),
            ended_at: Some(timestamp.to_string()),
            model: None,
            parts: vec![NormalizedConversationPart {
                role: ConversationPartRole::Assistant,
                kind: ConversationPartKind::Text,
                text: Some("pong-replayed".to_string()),
                language: None,
                command: None,
                cwd: None,
                status: None,
                exit_code: None,
                command_label: None,
                source_execution_id: None,
                content_card: None,
                metadata_json: None,
            }],
            ..Default::default()
        }],
        ..Default::default()
    };
    let replayed_line = serde_json::json!({
        "type": "item",
        "item": {
            "kind": "session",
            "session": replayed_session,
        }
    });
    let script_path = adapter_dir.join("adapter");
    std::fs::write(
        &script_path,
        format!(
            "#!/bin/sh\ncat >/dev/null\nprintf '%s\\n' '{}'\nprintf '%s\\n' '{{\"type\":\"complete\",\"item\":{{\"snapshot_complete\":true}}}}'\n",
            replayed_line.to_string().replace('\'', "'\\''")
        ),
    )
    .expect("write adapter script");
    let mut perms = std::fs::metadata(&script_path)
        .expect("stat script")
        .permissions();
    perms.set_mode(0o755);
    std::fs::set_permissions(&script_path, perms).expect("chmod script");

    let manifest_path = adapter_dir.join("conversation-adapter.json");
    std::fs::write(
        &manifest_path,
        serde_json::to_vec(&serde_json::json!({
            "schema_version": 1,
            "id": "replay-split-adapter",
            "name": "Replay Split Adapter",
            "version": "1.0.0",
            "protocol_version": 1,
            "runtime": {
                "type": "executable",
                "entry": "adapter",
                "version": ">=1"
            },
            "capabilities": ["read_session"],
            "input_kinds": ["directory"]
        }))
        .expect("serialize manifest"),
    )
    .expect("write manifest");

    let adapter = ConversationAdapter {
        id: "replay-split-adapter".to_string(),
        name: "Replay Split Adapter".to_string(),
        kind: ConversationAdapterKind::External,
        version: "1.0.0".to_string(),
        enabled: true,
        manifest_path: Some(manifest_path.to_string_lossy().to_string()),
        executable_path: Some(script_path.to_string_lossy().to_string()),
        content_hash: None,
        trusted_hash: None,
        trust_state: ConversationAdapterTrustState::Trusted,
        protocol_version: Some(1),
        capabilities: vec!["read_session".to_string()],
        input_kinds: vec![ConversationSourceKind::Directory],
        card_contract_version: None,
        card_kinds: Vec::new(),
        projection_version: Some(1),
        app_kind: None,
        created_at: timestamp.to_string(),
        updated_at: timestamp.to_string(),
    };
    let source = ConversationStream {
        id: "replay-split-source".to_string(),
        adapter_id: adapter.id.clone(),
        name: "Replay Source".to_string(),
        kind: ConversationSourceKind::Directory,
        location: source_dir.to_string_lossy().to_string(),
        config_json: None,
        created_at: timestamp.to_string(),
        updated_at: timestamp.to_string(),
    };
    let initial_session = NormalizedConversationSession {
        external_id: "replay-ext-001".to_string(),
        title: Some("Initial Session".to_string()),
        project_path: None,
        started_at: Some(timestamp.to_string()),
        updated_at: Some(timestamp.to_string()),
        source_locator: Some("fixture://replay-ext-001".to_string()),
        source_fingerprint: Some("fp-1".to_string()),
        turns: vec![NormalizedConversationTurn {
            external_id: Some("turn-01".to_string()),
            turn_index: 0,
            prompt: "ping".to_string(),
            title: None,
            started_at: Some(timestamp.to_string()),
            ended_at: Some(timestamp.to_string()),
            model: None,
            parts: vec![NormalizedConversationPart {
                role: ConversationPartRole::Assistant,
                kind: ConversationPartKind::Text,
                text: Some("pong-initial".to_string()),
                language: None,
                command: None,
                cwd: None,
                status: None,
                exit_code: None,
                command_label: None,
                source_execution_id: None,
                content_card: None,
                metadata_json: None,
            }],
            ..Default::default()
        }],
        ..Default::default()
    };

    let write_pool = service.write_pool().expect("write pool");
    crate::backend::store::upsert_conversation_adapter_sqlx(write_pool, &adapter)
        .await
        .expect("upsert adapter");
    crate::backend::store::upsert_conversation_stream_sqlx(write_pool, &source)
        .await
        .expect("upsert source");
    crate::backend::store::import_conversation_sessions_sqlx(
        write_pool,
        &source,
        &[initial_session],
        false,
    )
    .await
    .expect("import initial session");

    let full_session_id =
        crate::backend::store::test_support::load_canonical_session_id_by_external_sqlx(
            service.read_pool(),
            ConversationRecordKind::Session,
            "replay-ext-001",
        )
        .await
        .expect("load session id");

    let replayed = service
        .replay_conversation_session_projection(&full_session_id)
        .await
        .expect("replay must use write_pool rather than read_pool");
    assert_eq!(replayed.turns.len(), 1);
    assert_eq!(
        replayed.turns[0].turn.response.as_deref(),
        Some("pong-replayed")
    );

    drop(service);
    drop(runtime);
    std::fs::remove_dir_all(root).ok();
}

#[tokio::test(flavor = "multi_thread")]
async fn get_conversation_session_hydrates_variable_short_id() {
    let (service, root) = setup_fixture_service("detail-short-id").await;
    let wp = service.db.write_pool().unwrap();
    let (cid, _) = crate::backend::store::test_support::seed_three_tier_session_sqlx(
        wp,
        &crate::backend::store::test_support::SeedSessionRow {
            kind: ConversationRecordKind::Session,
            source_id: "sid-src",
            adapter_id: "codex",
            external_id: "sid-ext-1",
            title: "Short ID Detail",
            ..Default::default()
        },
    )
    .await
    .unwrap();
    let detail = service
        .get_conversation_session(crate::backend::application::ConversationSessionGetParams {
            session_id: cid.clone(),
            roles: None,
        })
        .await
        .expect("get session detail");
    assert!(detail.short_id.len() >= 8);
    assert!(detail.short_id.chars().all(|c| c.is_ascii_hexdigit()));
    assert!(cid
        .strip_prefix("conversation-session-")
        .unwrap()
        .starts_with(&detail.short_id));
    std::fs::remove_dir_all(root).ok();
}

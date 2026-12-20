use super::*;
use crate::backend::application::AppService;
use crate::backend::domain::{
    ConversationAdapter, ConversationAdapterKind, ConversationAdapterTrustState,
    ConversationContentCardDescriptor, ConversationPartKind, ConversationPartRole,
    ConversationSourceKind, ConversationStream, NormalizedConversationPart,
    NormalizedConversationSession, NormalizedConversationTurn,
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
async fn test_conversation_outline_and_card_get_full_suite() {
    let (service, root) = setup_fixture_service("outline-suite").await;
    let pool = service.db.pool();
    let _tenant_id = "default";

    let adapter_id = "test-adapter-outline";
    let source_id = "test-source-outline";
    let timestamp = "2026-10-21T10:00:00Z";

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
        external_id: "session-ext-outline-001".to_string(),
        title: Some("Session Outline Test Title".to_string()),
        project_path: None,
        started_at: Some(timestamp.to_string()),
        updated_at: Some(timestamp.to_string()),
        source_locator: Some("fixture://session-ext-outline-001".to_string()),
        source_fingerprint: Some("fingerprint-outline-1".to_string()),
        turns: vec![
            NormalizedConversationTurn {
                external_id: Some("turn-ext-outline-01".to_string()),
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
                external_id: Some("turn-ext-outline-02".to_string()),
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

    crate::backend::store::upsert_conversation_adapter_sqlx(pool, &adapter)
        .await
        .expect("upsert adapter");
    crate::backend::store::upsert_conversation_stream_sqlx(pool, &source)
        .await
        .expect("upsert source");
    crate::backend::store::import_conversation_sessions_sqlx(pool, &source, &[session], false)
        .await
        .expect("import session");

    let full_session_id =
        crate::backend::store::test_support::load_canonical_session_id_by_external_sqlx(
            pool,
            ConversationRecordKind::Session,
            "session-ext-outline-001",
        )
        .await
        .expect("load full session id");

    let short_session_id = crate::backend::domain::conversation_id_fragment(&full_session_id);

    // 1. Query outline by full session ID
    let outline_session = service
        .get_conversation_outline(ConversationOutlineParams::new(full_session_id.clone()))
        .await
        .expect("get outline with full session ID");

    match &outline_session {
        ConversationOutline::Session(s) => {
            assert_eq!(s.session_id, short_session_id);
            assert_eq!(s.total_turns, 2);
            assert_eq!(
                s.turns.columns,
                vec![
                    "index",
                    "turn_id",
                    "prompt",
                    "activities",
                    "cards",
                    "started_at",
                ]
            );
            assert_eq!(s.turns.rows.len(), 2);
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
            assert_eq!(s.turns.rows[1].cards().unwrap(), 1);
        }
        _ => panic!("expected ConversationOutline::Session"),
    }

    // 2. Query outline by 8-hex short session ID
    let outline_short = service
        .get_conversation_outline(ConversationOutlineParams::new(short_session_id.clone()))
        .await
        .expect("get outline with short session ID");

    match outline_short {
        ConversationOutline::Session(s) => {
            assert_eq!(s.session_id, short_session_id);
            assert_eq!(s.total_turns, 2);
        }
        _ => panic!("expected ConversationOutline::Session"),
    }

    // Load full turn 1 ID from database
    let full_turn_id =
        crate::backend::domain::conversations::id::derive_conversation_turn_id(&full_session_id, 0);
    let short_turn_id = crate::backend::domain::conversation_id_fragment(&full_turn_id);

    // 3. Query outline by Turn ID
    let outline_turn = service
        .get_conversation_outline(ConversationOutlineParams::new(short_turn_id.clone()))
        .await
        .expect("get outline with turn ID");

    match &outline_turn {
        ConversationOutline::Turn(t) => {
            assert_eq!(t.session_id, short_session_id);
            assert_eq!(t.turn_id, short_turn_id);
            assert_eq!(t.turn_index, 1);
            assert_eq!(t.total_turns, 2);
            assert_eq!(t.prompt, "Please run diagnostics and show status");
            assert_eq!(t.started_at, Some(timestamp.to_string()));
            assert_eq!(
                t.cards.columns,
                vec![
                    "order",
                    "card_id",
                    "kind",
                    "label",
                    "status",
                    "chars",
                    "child_session_id"
                ]
            );
            assert_eq!(t.cards.rows.len(), 4);
            assert_eq!(t.cards.rows[0].order, 1);
            assert_eq!(t.cards.rows[0].label.as_deref(), Some("check"));
            assert_eq!(t.cards.rows[1].order, 2);
            assert_eq!(t.cards.rows[1].label.as_deref(), Some("test"));
            assert_eq!(t.cards.rows[2].order, 3);
            assert_eq!(t.cards.rows[2].label.as_deref(), Some("status"));
            assert_eq!(t.cards.rows[3].order, 4);
            assert_eq!(t.cards.rows[3].label, None);
        }
        _ => panic!("expected ConversationOutline::Turn"),
    }

    // Derive full part 2 (cargo test) ID (12-char default card short ID since #491)
    let full_part_id = crate::backend::domain::derive_conversation_part_id(&full_turn_id, 1);
    let short_part_id = crate::backend::domain::conversation_card_id_fragment(&full_part_id);
    assert_eq!(short_part_id.len(), 12);

    // 4. Query outline by Card ID
    let outline_card = service
        .get_conversation_outline(ConversationOutlineParams::new(short_part_id.clone()))
        .await
        .expect("get outline with card ID");

    match &outline_card {
        ConversationOutline::Card(c) => {
            assert_eq!(c.session_id, short_session_id);
            assert_eq!(c.turn_id, short_turn_id);
            assert_eq!(c.turn_index, 1);
            assert_eq!(c.target.card_id, short_part_id);
            assert_eq!(c.target.order, 2);
            assert_eq!(c.target.label.as_deref(), Some("test"));
            assert_eq!(
                c.neighborhood.columns,
                vec!["order", "card_id", "kind", "label", "is_target"]
            );
            assert_eq!(c.neighborhood.rows.len(), 3);
            assert_eq!(c.neighborhood.rows[0].order, 1);
            assert!(!c.neighborhood.rows[0].is_target);
            assert_eq!(c.neighborhood.rows[1].order, 2);
            assert!(c.neighborhood.rows[1].is_target);
            assert_eq!(c.neighborhood.rows[2].order, 3);
            assert!(!c.neighborhood.rows[2].is_target);
        }
        _ => panic!("expected ConversationOutline::Card"),
    }

    // 5. Query card get by card ID
    let card_detail = service
        .get_conversation_card(ConversationCardGetParams {
            card_id: short_part_id.clone(),
        })
        .await
        .expect("get conversation card");

    assert_eq!(card_detail.card_id, short_part_id);
    assert_eq!(card_detail.session_id, short_session_id);
    assert_eq!(card_detail.turn_id, short_turn_id);
    assert_eq!(card_detail.label.as_deref(), Some("test"));
    assert_eq!(card_detail.content, "cargo test");

    // 6. Test JSON serialization and round-trip
    let json_session = serde_json::to_string(&outline_session).expect("serialize session outline");
    assert!(json_session.contains("\"level\":\"session\""));
    assert!(json_session.contains(
        "\"columns\":[\"index\",\"turn_id\",\"prompt\",\"activities\",\"cards\",\"started_at\"]"
    ));
    assert!(!json_session.contains("\"stats\""));
    assert!(!json_session.contains("\"title\""));
    assert!(!json_session.contains("\"answer_id\""));
    // 伪轮次字段必须从 JSON 契约里彻底消失，而不只是置空。
    for forbidden in ["turn_kind", "agent_role", "parent_turn_id"] {
        assert!(
            !json_session.contains(forbidden),
            "{forbidden} must not appear in the session outline contract"
        );
    }

    // 6.1 Row 序列化必须能无损回读
    if let ConversationOutline::Session(s) = &outline_session {
        let row = &s.turns.rows[0];
        let round_trip: SessionTurnRow =
            serde_json::from_str(&serde_json::to_string(row).unwrap()).unwrap();
        assert_eq!(&round_trip, row);
    } else {
        panic!("expected session outline");
    }

    // 7. Test Detail Level: Prompts
    let outline_questions = service
        .get_conversation_outline(ConversationOutlineParams {
            id: full_session_id.clone(),
            detail_level: ConversationOutlineDetailLevel::Prompts,
            layer: None,
        })
        .await
        .expect("get outline with prompts mode");
    if let ConversationOutline::Session(s) = &outline_questions {
        assert_eq!(
            s.turns.columns,
            vec!["index", "turn_id", "prompt", "started_at"]
        );
        assert_eq!(s.turns.rows.len(), 2);
        assert_eq!(s.turns.rows[0].index(), 1);
        assert_eq!(
            s.turns.rows[0].prompt(),
            "Please run diagnostics and show status"
        );
        let q_val = serde_json::to_value(&s.turns.rows[0]).unwrap();
        assert_eq!(
            q_val,
            serde_json::json!([
                1,
                s.turns.rows[0].turn_id(),
                "Please run diagnostics and show status",
                timestamp
            ])
        );
    } else {
        panic!("expected session outline");
    }

    // 8. Test layer outline (Prompt + 回答摘要)
    let outline_qa = service
        .get_conversation_outline(
            ConversationOutlineParams::new(full_session_id.clone()).with_layer("outline"),
        )
        .await
        .expect("get outline with outline layer");
    if let ConversationOutline::Session(s) = &outline_qa {
        assert_eq!(
            s.turns.columns,
            vec!["index", "turn_id", "prompt", "answer", "started_at"]
        );
        assert_eq!(s.turns.rows.len(), 2);
        let qa_val = serde_json::to_value(&s.turns.rows[0]).unwrap();
        assert!(qa_val.is_array());
        assert_eq!(qa_val.as_array().unwrap().len(), 5);
    } else {
        panic!("expected session outline");
    }

    // 9. Test Detail Level: Full
    let outline_full = service
        .get_conversation_outline(ConversationOutlineParams {
            id: full_session_id.clone(),
            detail_level: ConversationOutlineDetailLevel::Full,
            layer: None,
        })
        .await
        .expect("get outline with full mode");
    if let ConversationOutline::Session(s) = &outline_full {
        assert_eq!(
            s.turns.columns,
            vec![
                "index",
                "turn_id",
                "prompt",
                "activities",
                "cards",
                "answer",
                "started_at",
            ]
        );
        assert_eq!(s.turns.rows.len(), 2);
        let full_val = serde_json::to_value(&s.turns.rows[0]).unwrap();
        assert!(full_val.is_array());
        assert_eq!(full_val.as_array().unwrap().len(), 7);
    } else {
        panic!("expected session outline");
    }

    let json_turn = serde_json::to_string(&outline_turn).expect("serialize turn outline");
    assert!(json_turn.contains("\"level\":\"turn\""));
    assert!(json_turn.contains(
        "\"columns\":[\"order\",\"card_id\",\"kind\",\"label\",\"status\",\"chars\",\"child_session_id\"]"
    ));

    let json_card = serde_json::to_string(&outline_card).expect("serialize card outline");
    assert!(json_card.contains("\"level\":\"card\""));
    assert!(json_card.contains("\"is_target\""));
    assert!(json_card.contains("true"));

    // 10. Non-existent ID returns NotFound
    let not_found = service
        .get_conversation_outline(ConversationOutlineParams {
            id: "non-existent-99999999".to_string(),
            detail_level: ConversationOutlineDetailLevel::Default,
            layer: None,
        })
        .await;
    assert!(matches!(not_found, Err(AppError::NotFound(_))));

    drop(service);
    std::fs::remove_dir_all(root).ok();
}

/// 父子会话单缝验证：大纲面包屑、activities 委派段、列表检索向上归集、卡片检索溯源。
#[tokio::test(flavor = "multi_thread")]
async fn test_subagent_parent_child_outline_and_search_breadcrumbs() {
    use crate::backend::application::{ConversationSearchParams, ConversationSessionListParams};

    const UNIQUE_TOKEN: &str = "UNIQUE_SUBAGENT_ERROR_TOKEN_9921";
    let (service, root) = setup_fixture_service("subagent-outline").await;
    let pool = service.db.pool();
    let tenant_id = "default";
    let timestamp = "2026-11-09T08:00:00Z";

    let adapter = ConversationAdapter {
        id: "subagent-adapter".to_string(),
        name: "Subagent Adapter".to_string(),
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
        card_contract_version: Some(1),
        card_kinds: Vec::new(),
        projection_version: Some(1),
        app_kind: None,
        created_at: timestamp.to_string(),
        updated_at: timestamp.to_string(),
    };
    let source = ConversationStream {
        id: "subagent-source".to_string(),
        adapter_id: adapter.id.clone(),
        name: "Subagent Source".to_string(),
        kind: ConversationSourceKind::Directory,
        location: "/fixture/subagent".to_string(),
        config_json: None,
        created_at: timestamp.to_string(),
        updated_at: timestamp.to_string(),
    };
    crate::backend::store::upsert_conversation_adapter_sqlx(pool, &adapter)
        .await
        .expect("upsert adapter");
    crate::backend::store::upsert_conversation_stream_sqlx(pool, &source)
        .await
        .expect("upsert source");

    // 父会话：1 个真实人类轮次 = 1 个 Turn，轮内保留一个轻量委派锚点 Part。
    let parent = NormalizedConversationSession {
        external_id: "parent-session-outline".to_string(),
        title: Some("父会话".to_string()),
        started_at: Some(timestamp.to_string()),
        updated_at: Some(timestamp.to_string()),
        source_locator: Some("fixture://parent-session-outline".to_string()),
        turns: vec![NormalizedConversationTurn {
            external_id: Some("turn-parent-1".to_string()),
            turn_index: 0,
            prompt: "查一下检索为什么漏召回".to_string(),
            started_at: Some(timestamp.to_string()),
            parts: vec![
                NormalizedConversationPart {
                    role: ConversationPartRole::Assistant,
                    kind: ConversationPartKind::Command,
                    text: None,
                    language: None,
                    command: Some("cargo test -p asset_core".to_string()),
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
                    kind: ConversationPartKind::Subagent,
                    text: Some("「委派任务」定位列表检索漏召回的根因。".to_string()),
                    language: None,
                    command: None,
                    cwd: None,
                    status: Some("completed".to_string()),
                    exit_code: None,
                    command_label: None,
                    source_execution_id: None,
                    content_card: None,
                    metadata_json: Some(
                        serde_json::json!({
                            "child_external_id": "subagent-explore-1",
                            "agent_role": "Explore",
                            "title": "检索并归集",
                            "report_summary": "列表检索没把子会话的命中向上归集。",
                        })
                        .to_string(),
                    ),
                },
            ],
            ..Default::default()
        }],
        ..Default::default()
    };

    // 子代理会话：独立行、不可见，父子关系由 execution_purpose 承载。
    let child = NormalizedConversationSession {
        external_id: "subagent-explore-1".to_string(),
        title: Some("Explore 子代理".to_string()),
        started_at: Some(timestamp.to_string()),
        updated_at: Some(timestamp.to_string()),
        source_locator: Some("fixture://parent-session-outline#subagent:explore-1".to_string()),
        execution_origin: Some("subagent".to_string()),
        execution_purpose: Some(
            serde_json::json!({
                "parent_external_id": "parent-session-outline",
                "agent_role": "Explore",
                "parent_turn_index": 1,
            })
            .to_string(),
        ),
        turns: vec![NormalizedConversationTurn {
            external_id: Some("turn-child-1".to_string()),
            turn_index: 0,
            prompt: "定位列表检索漏召回的根因".to_string(),
            started_at: Some(timestamp.to_string()),
            parts: vec![
                NormalizedConversationPart {
                    role: ConversationPartRole::Tool,
                    kind: ConversationPartKind::Tool,
                    text: Some(format!(
                        "工具输出：{UNIQUE_TOKEN} at list_conversation_sessions_filtered_sqlx"
                    )),
                    language: None,
                    command: None,
                    cwd: None,
                    status: Some("failure".to_string()),
                    exit_code: Some(1),
                    command_label: None,
                    source_execution_id: None,
                    content_card: None,
                    metadata_json: None,
                },
                NormalizedConversationPart {
                    role: ConversationPartRole::Assistant,
                    kind: ConversationPartKind::Text,
                    text: Some(format!("根因已定位：{UNIQUE_TOKEN} 只匹配了主会话自身。")),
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

    crate::backend::store::import_conversation_sessions_sqlx(
        pool,
        &source,
        &[parent, child],
        false,
    )
    .await
    .expect("import parent and child sessions");

    let parent_id = session_id_by_external_id(pool, tenant_id, "parent-session-outline").await;
    let child_id = session_id_by_external_id(pool, tenant_id, "subagent-explore-1").await;
    let parent_short = crate::backend::domain::conversation_id_fragment(&parent_id);
    let child_short = crate::backend::domain::conversation_id_fragment(&child_id);

    // 1. 父会话大纲：没有伪轮次，activities 末尾带委派段。
    let parent_outline = service
        .get_conversation_outline(ConversationOutlineParams::new(parent_id.clone()))
        .await
        .expect("parent outline");
    let ConversationOutline::Session(session) = parent_outline else {
        panic!("expected session outline");
    };
    assert_eq!(session.session_id, parent_short);
    assert_eq!(session.parent_session_id, None, "父会话没有上游面包屑");
    assert_eq!(
        session.turns.columns,
        vec![
            "index",
            "turn_id",
            "prompt",
            "activities",
            "cards",
            "started_at"
        ]
    );
    assert_eq!(session.turns.rows.len(), 1, "1 次人类提问 = 1 个 Turn");
    let activities = session.turns.rows[0].activities().expect("activities");
    assert_eq!(activities.first().map(String::as_str), Some("test"));
    let expected_activity = format!("Subagent(Explore -> {child_short})");
    assert_eq!(
        activities.last().map(String::as_str),
        Some(expected_activity.as_str())
    );
    let parent_turn_short = session.turns.rows[0].turn_id().to_string();
    let outline_json =
        serde_json::to_string(&ConversationOutline::Session(session)).expect("serialize outline");
    for forbidden in ["turn_kind", "agent_role", "parent_turn_id"] {
        assert!(
            !outline_json.contains(forbidden),
            "{forbidden} must not survive in the outline contract"
        );
    }

    // 2. 子会话大纲：顶层透出父会话短 ID 与角色面包屑。
    let child_outline = service
        .get_conversation_outline(ConversationOutlineParams::new(child_short.clone()))
        .await
        .expect("child outline by short id");
    let ConversationOutline::Session(child_session) = child_outline else {
        panic!("expected session outline");
    };
    assert_eq!(child_session.session_id, child_short);
    assert_eq!(
        child_session.parent_session_id.as_deref(),
        Some(parent_short.as_str())
    );
    assert_eq!(child_session.agent_role.as_deref(), Some("Explore"));

    // 3. Turn 级卡片列表：委派锚点携带 child_session_id。
    let turn_outline = service
        .get_conversation_outline(ConversationOutlineParams::new(parent_turn_short))
        .await
        .expect("turn outline");
    let ConversationOutline::Turn(turn) = turn_outline else {
        panic!("expected turn outline");
    };
    assert!(turn
        .cards
        .columns
        .iter()
        .any(|column| column == "child_session_id"));
    let anchor_card = turn
        .cards
        .rows
        .iter()
        .find(|row| row.child_session_id.is_some())
        .expect("subagent anchor card");
    assert_eq!(
        anchor_card.child_session_id.as_deref(),
        Some(child_short.as_str())
    );
    assert!(anchor_card.kind.ends_with("subagent"));
    assert_eq!(anchor_card.label.as_deref(), Some("检索并归集"));

    // 4. 列表检索：只在子会话内部出现的词，必须把父会话顶上来。
    let list = service
        .list_conversation_sessions(ConversationSessionListParams {
            query: Some(UNIQUE_TOKEN.to_string()),
            ..Default::default()
        })
        .await
        .expect("list by body keyword");
    assert_eq!(list.len(), 1, "只能返回可见的父会话");
    assert_eq!(list[0].session.id, parent_id);

    // 4.1 委派锚点的角色 / 标题 / 汇报摘要属于过程明细，按 ADR-0023 不再进入检索语料。
    let list_by_anchor_attr = service
        .list_conversation_sessions(ConversationSessionListParams {
            query: Some("检索并归集".to_string()),
            ..Default::default()
        })
        .await
        .expect("list by anchor attrs");
    assert!(
        list_by_anchor_attr.is_empty(),
        "委派明细不得成为检索入口，否则搜索会被过程噪音淹没"
    );

    // 5. --parent 过滤：按父会话枚举子代理会话。
    let children = service
        .list_conversation_sessions(ConversationSessionListParams {
            parent_session_id: Some(parent_short.clone()),
            ..Default::default()
        })
        .await
        .expect("list children");
    assert_eq!(children.len(), 1);
    assert_eq!(children[0].session.id, child_id);
    assert!(!children[0].session.user_visible);

    // 5.1 `--parent` 叠加 `--query`：仍按子会话自身正文过滤，且不再二次向上归集。
    let children_by_body = service
        .list_conversation_sessions(ConversationSessionListParams {
            parent_session_id: Some(parent_short.clone()),
            query: Some(UNIQUE_TOKEN.to_string()),
            ..Default::default()
        })
        .await
        .expect("list children by body keyword");
    assert_eq!(children_by_body.len(), 1);
    assert_eq!(children_by_body[0].session.id, child_id);
    let children_no_match = service
        .list_conversation_sessions(ConversationSessionListParams {
            parent_session_id: Some(parent_short.clone()),
            query: Some("NO_SUCH_TOKEN_IN_CHILD_BODY".to_string()),
            ..Default::default()
        })
        .await
        .expect("list children by missing keyword");
    assert!(children_no_match.is_empty());

    // 6. 卡片检索：命中子会话内部时附带父会话溯源。
    let search = service
        .search_conversation_records(ConversationSearchParams {
            record_kind: Some("session".to_string()),
            adapter_id: None,
            source_id: None,
            project_path: None,
            query: UNIQUE_TOKEN.to_string(),
            content_types: Vec::new(),
            card_kinds: Vec::new(),
            semantic_roles: Vec::new(),
            include_prompts: None,
            include_cards: None,
            include_answers: None,
            since: None,
            until: None,
            timeline: false,
            limit: Some(10),
            offset: Some(0),
            search_options: None,
        })
        .await
        .expect("search inside subagent session");
    assert!(!search.hits.is_empty(), "子会话内部必须可被检索命中");
    for hit in &search.hits {
        assert_eq!(hit.session.session.id, child_id);
        assert_eq!(hit.parent_session_id.as_deref(), Some(parent_id.as_str()));
        assert_eq!(hit.parent_turn_index, Some(1));
    }

    drop(service);
    std::fs::remove_dir_all(root).ok();
}

#[test]
fn test_truncate_answer_summary() {
    // 1. Text <= 500 characters
    let short_text = "Hello world";
    assert_eq!(truncate_answer_summary(short_text), "Hello world");

    let exact_500: String = (0..500).map(|_| 'a').collect();
    assert_eq!(truncate_answer_summary(&exact_500), exact_500);

    // 2. Text > 500 characters
    let chars_520: String = (0..200)
        .map(|_| 'a')
        .chain((0..20).map(|_| 'b'))
        .chain((0..300).map(|_| 'c'))
        .collect();
    assert_eq!(chars_520.chars().count(), 520);
    let digested = truncate_answer_summary(&chars_520);
    assert_eq!(
        digested,
        format!("{}... [省略 20 字] ...{}", "a".repeat(200), "c".repeat(300))
    );

    // 3. Multi-byte Unicode (Chinese chars)
    let cn_600: String = (0..200)
        .map(|_| '前')
        .chain((0..100).map(|_| '中'))
        .chain((0..300).map(|_| '后'))
        .collect();
    assert_eq!(cn_600.chars().count(), 600);
    let cn_digested = truncate_answer_summary(&cn_600);
    assert_eq!(
        cn_digested,
        format!(
            "{}... [省略 100 字] ...{}",
            "前".repeat(200),
            "后".repeat(300)
        )
    );
}

async fn session_id_by_external_id(
    pool: &sqlx::SqlitePool,
    _tenant_id: &str,
    external_id: &str,
) -> String {
    crate::backend::store::test_support::load_canonical_session_id_by_external_sqlx(
        pool,
        ConversationRecordKind::Session,
        external_id,
    )
    .await
    .expect("load session id")
}

fn make_text_part(text: &str) -> NormalizedConversationPart {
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
        content_card: None,
        metadata_json: None,
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn test_answer_summary_and_batch_outline_suite() {
    let (service, root) = setup_fixture_service("batch-suite").await;
    let pool = service.db.pool();
    let _tenant_id = "default";
    let timestamp = "2026-11-04T12:00:00Z";

    let adapter = ConversationAdapter {
        id: "adapter-batch".to_string(),
        name: "Batch Adapter".to_string(),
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
        id: "source-batch".to_string(),
        adapter_id: "adapter-batch".to_string(),
        name: "Batch Source".to_string(),
        kind: ConversationSourceKind::Directory,
        location: "/fixture/batch".to_string(),
        config_json: None,
        created_at: timestamp.to_string(),
        updated_at: timestamp.to_string(),
    };

    crate::backend::store::upsert_conversation_adapter_sqlx(pool, &adapter)
        .await
        .expect("upsert adapter");
    crate::backend::store::upsert_conversation_stream_sqlx(pool, &source)
        .await
        .expect("upsert source");

    // Session 1 has a long answer > 500 chars
    let long_answer: String = (0..200)
        .map(|_| 'A')
        .chain((0..100).map(|_| 'X'))
        .chain((0..300).map(|_| 'Z'))
        .collect();

    let session1 = NormalizedConversationSession {
        external_id: "sess-batch-001".to_string(),
        title: Some("Session Batch 1".to_string()),
        project_path: None,
        started_at: Some(timestamp.to_string()),
        updated_at: Some(timestamp.to_string()),
        source_locator: Some("fixture://sess-batch-001".to_string()),
        source_fingerprint: Some("fp-1".to_string()),
        turns: vec![NormalizedConversationTurn {
            external_id: Some("turn-batch-1".to_string()),
            turn_index: 0,
            prompt: "Explain quantum computing".to_string(),
            title: None,
            started_at: Some(timestamp.to_string()),
            ended_at: Some(timestamp.to_string()),
            model: None,
            parts: vec![make_text_part(&long_answer)],
            ..Default::default()
        }],
        ..Default::default()
    };

    let session2 = NormalizedConversationSession {
        external_id: "sess-batch-002".to_string(),
        title: Some("Session Batch 2".to_string()),
        project_path: None,
        started_at: Some(timestamp.to_string()),
        updated_at: Some(timestamp.to_string()),
        source_locator: Some("fixture://sess-batch-002".to_string()),
        source_fingerprint: Some("fp-2".to_string()),
        turns: vec![NormalizedConversationTurn {
            external_id: Some("turn-batch-2".to_string()),
            turn_index: 0,
            prompt: "What is 2+2?".to_string(),
            title: None,
            started_at: Some(timestamp.to_string()),
            ended_at: Some(timestamp.to_string()),
            model: None,
            parts: vec![make_text_part("4")],
            ..Default::default()
        }],
        ..Default::default()
    };

    crate::backend::store::import_conversation_sessions_sqlx(
        pool,
        &source,
        &[session1, session2],
        false,
    )
    .await
    .expect("import sessions");

    let s1_id = crate::backend::store::test_support::load_canonical_session_id_by_external_sqlx(
        pool,
        ConversationRecordKind::Session,
        "sess-batch-001",
    )
    .await
    .expect("load session 1 id");

    let s2_id = crate::backend::store::test_support::load_canonical_session_id_by_external_sqlx(
        pool,
        ConversationRecordKind::Session,
        "sess-batch-002",
    )
    .await
    .expect("load session 2 id");

    // 1. outline 层：总 QA <= 48 KiB 时全文不截断一次直出（#491）
    let digest_outline = service
        .get_conversation_outline(ConversationOutlineParams {
            id: s1_id.clone(),
            detail_level: ConversationOutlineDetailLevel::Default,
            layer: Some("outline".to_string()),
        })
        .await
        .expect("get digest outline");

    match digest_outline {
        ConversationOutline::Session(s) => {
            assert_eq!(s.turns.rows.len(), 1);
            let ans = s.turns.rows[0].answer().expect("has answer");
            assert_eq!(ans.chars().count(), 600);
            assert!(ans.starts_with(&"A".repeat(200)));
            assert!(ans.ends_with(&"Z".repeat(300)));
            assert_eq!(s.turns.rows[0].prompt(), "Explain quantum computing");
        }
        _ => panic!("expected session outline"),
    }

    // 2. Test get_conversation_outlines with single ID: returns Session outline directly
    let single_batch = service
        .get_conversation_outlines(
            std::slice::from_ref(&s1_id),
            ConversationOutlineDetailLevel::Prompts,
        )
        .await
        .expect("single id outline");
    assert!(matches!(single_batch, ConversationOutline::Session(_)));

    // 3. Test get_conversation_outlines with multiple IDs: returns Batch outline
    let multi_batch = service
        .get_conversation_outlines(
            &[s1_id.clone(), s2_id.clone()],
            ConversationOutlineDetailLevel::Prompts,
        )
        .await
        .expect("multi id outline");
    match multi_batch {
        ConversationOutline::Batch { items, truncated } => {
            assert_eq!(items.len(), 2);
            assert!(!truncated);
        }
        _ => panic!("expected batch outline"),
    }

    // 4. Test budget guardrail degradation:
    // Create sessions with very large answers totaling > 64KB
    let huge_answer = "H".repeat(40 * 1024); // 40KB
    let session_huge_1 = NormalizedConversationSession {
        external_id: "sess-huge-001".to_string(),
        title: Some("Session Huge 1".to_string()),
        source_locator: Some("fixture://sess-huge-001".to_string()),
        turns: vec![NormalizedConversationTurn {
            external_id: Some("turn-huge-1".to_string()),
            turn_index: 0,
            prompt: "Q1".to_string(),
            parts: vec![make_text_part(&huge_answer)],
            ..Default::default()
        }],
        ..Default::default()
    };
    let session_huge_2 = NormalizedConversationSession {
        external_id: "sess-huge-002".to_string(),
        title: Some("Session Huge 2".to_string()),
        source_locator: Some("fixture://sess-huge-002".to_string()),
        turns: vec![NormalizedConversationTurn {
            external_id: Some("turn-huge-2".to_string()),
            turn_index: 0,
            prompt: "Q2".to_string(),
            parts: vec![make_text_part(&huge_answer)],
            ..Default::default()
        }],
        ..Default::default()
    };
    crate::backend::store::import_conversation_sessions_sqlx(
        pool,
        &source,
        &[session_huge_1, session_huge_2],
        false,
    )
    .await
    .expect("import huge sessions");

    let h1_id = crate::backend::store::test_support::load_canonical_session_id_by_external_sqlx(
        pool,
        ConversationRecordKind::Session,
        "sess-huge-001",
    )
    .await
    .expect("load huge session 1 id");

    let h2_id = crate::backend::store::test_support::load_canonical_session_id_by_external_sqlx(
        pool,
        ConversationRecordKind::Session,
        "sess-huge-002",
    )
    .await
    .expect("load huge session 2 id");

    // With full answers, total JSON size of two 40KB sessions will exceed 64KB
    let huge_batch = service
        .get_conversation_outlines(
            &[h1_id.clone(), h2_id.clone()],
            ConversationOutlineDetailLevel::Full,
        )
        .await
        .expect("huge qa batch outline");

    match huge_batch {
        ConversationOutline::Batch { items, truncated } => {
            assert_eq!(items.len(), 2);
            assert!(
                truncated,
                "expected output budget degradation to set truncated: true"
            );
            if let ConversationOutline::Session(s) = &items[0] {
                let ans = s.turns.rows[0].answer().unwrap();
                assert!(
                    ans.contains("... [省略 "),
                    "answer should be degraded to answer_summary"
                );
            } else {
                panic!("expected session outline");
            }
        }
        _ => panic!("expected batch outline"),
    }

    // With --full, total JSON size of two 40KB sessions will also exceed 64KB
    let huge_batch_full = service
        .get_conversation_outlines(&[h1_id, h2_id], ConversationOutlineDetailLevel::Full)
        .await
        .expect("huge full batch outline");

    match huge_batch_full {
        ConversationOutline::Batch { items, truncated } => {
            assert_eq!(items.len(), 2);
            assert!(
                truncated,
                "expected output budget degradation to set truncated: true in Full mode"
            );
            if let ConversationOutline::Session(s) = &items[0] {
                let ans = s.turns.rows[0].answer().unwrap();
                assert!(
                    ans.contains("... [省略 "),
                    "full answer should be degraded to answer_summary"
                );
            } else {
                panic!("expected session outline");
            }
        }
        _ => panic!("expected batch outline"),
    }

    drop(service);
    std::fs::remove_dir_all(root).ok();
}

#[tokio::test(flavor = "multi_thread")]
async fn test_conversation_outline_layer_exploration() {
    let (service, root) = setup_fixture_service("layer-exploration").await;
    let pool = service.db.pool();
    let _tenant_id = "default";

    let adapter_id = "test-adapter-layer";
    let source_id = "test-source-layer";
    let timestamp = "2026-10-21T10:00:00Z";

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
        external_id: "sess-layer-001".to_string(),
        title: Some("Layer Exploration Title".to_string()),
        project_path: None,
        started_at: Some(timestamp.to_string()),
        updated_at: Some(timestamp.to_string()),
        source_locator: Some("fixture://sess-layer-001".to_string()),
        source_fingerprint: Some("fingerprint-layer-1".to_string()),
        turns: vec![NormalizedConversationTurn {
            external_id: Some("turn-ext-layer-01".to_string()),
            turn_index: 0,
            prompt: "Please inspect project and implement feature".to_string(),
            title: None,
            started_at: Some(timestamp.to_string()),
            ended_at: Some(timestamp.to_string()),
            model: None,
            parts: vec![
                NormalizedConversationPart {
                    role: ConversationPartRole::Assistant,
                    kind: ConversationPartKind::FileChange,
                    text: None,
                    language: None,
                    command: None,
                    cwd: None,
                    status: None,
                    exit_code: None,
                    command_label: Some("src/model.rs".to_string()),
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
                    command_label: Some("cargo test".to_string()),
                    source_execution_id: None,
                    content_card: None,
                    metadata_json: None,
                },
                NormalizedConversationPart {
                    role: ConversationPartRole::Assistant,
                    kind: ConversationPartKind::Text,
                    text: Some("1. Create schema\n2. Run tests".to_string()),
                    language: None,
                    command: None,
                    cwd: None,
                    status: None,
                    exit_code: None,
                    command_label: Some("Feature roadmap".to_string()),
                    source_execution_id: None,
                    content_card: Some(ConversationContentCardDescriptor {
                        schema_version: 1,
                        kind: "plan".to_string(),
                        semantic_role: Some("plan".to_string()),
                        renderer: None,
                    }),
                    metadata_json: None,
                },
                NormalizedConversationPart {
                    role: ConversationPartRole::Assistant,
                    kind: ConversationPartKind::Text,
                    text: Some("ambient ast scanning".to_string()),
                    language: None,
                    command: None,
                    cwd: None,
                    status: None,
                    exit_code: None,
                    command_label: Some("Ambient AST".to_string()),
                    source_execution_id: None,
                    content_card: Some(ConversationContentCardDescriptor {
                        schema_version: 1,
                        kind: "antigravity.ambient".to_string(),
                        semantic_role: Some("ambient".to_string()),
                        renderer: None,
                    }),
                    metadata_json: None,
                },
                NormalizedConversationPart {
                    role: ConversationPartRole::Assistant,
                    kind: ConversationPartKind::Text,
                    text: Some("Operation succeeded with all tests passing.".to_string()),
                    language: None,
                    command: None,
                    cwd: None,
                    status: None,
                    exit_code: None,
                    command_label: None,
                    source_execution_id: None,
                    content_card: Some(ConversationContentCardDescriptor {
                        schema_version: 1,
                        kind: "result".to_string(),
                        semantic_role: Some("result".to_string()),
                        renderer: None,
                    }),
                    metadata_json: None,
                },
            ],
            ..Default::default()
        }],
        ..Default::default()
    };

    crate::backend::store::upsert_conversation_adapter_sqlx(pool, &adapter)
        .await
        .expect("upsert adapter");
    crate::backend::store::upsert_conversation_stream_sqlx(pool, &source)
        .await
        .expect("upsert source");
    crate::backend::store::import_conversation_sessions_sqlx(pool, &source, &[session], false)
        .await
        .expect("import session");

    let full_session_id =
        crate::backend::store::test_support::load_canonical_session_id_by_external_sqlx(
            pool,
            ConversationRecordKind::Session,
            "sess-layer-001",
        )
        .await
        .expect("load session id");

    // 1. Layer outline (L1): answer_mode: Digest, roles: [], default_mode: None
    let outline_l1 = service
        .get_conversation_outline(
            ConversationOutlineParams::new(&full_session_id).with_layer("outline"),
        )
        .await
        .expect("outline L1");
    if let ConversationOutline::Session(s) = &outline_l1 {
        assert_eq!(
            s.turns.columns,
            vec!["index", "turn_id", "prompt", "answer", "started_at"]
        );
        assert_eq!(s.turns.rows.len(), 1);
        let row_val = serde_json::to_value(&s.turns.rows[0]).unwrap();
        assert_eq!(row_val.as_array().unwrap().len(), 5);
    } else {
        panic!("expected session outline");
    }

    // 2. Layer process (L2): answer_mode: None, roles: [FileChange, Plan, Command, Subagent]
    // Ambient & Result excluded from activities
    let outline_l2 = service
        .get_conversation_outline(
            ConversationOutlineParams::new(&full_session_id).with_layer("process"),
        )
        .await
        .expect("outline L2");
    if let ConversationOutline::Session(s) = &outline_l2 {
        assert_eq!(
            s.turns.columns,
            vec![
                "index",
                "turn_id",
                "prompt",
                "activities",
                "cards",
                "started_at"
            ]
        );
        assert_eq!(s.turns.rows.len(), 1);
        let acts = s.turns.rows[0].activities().expect("has activities");
        assert!(acts.contains(&"src/model.rs".to_string()));
        assert!(acts.contains(&"cargo test".to_string()));
        assert!(acts.contains(&"Feature roadmap".to_string()));
        // Ambient and Result must NOT be in process activities
        assert!(!acts.contains(&"Ambient AST".to_string()));
        assert!(!acts.contains(&"Operation succeeded with all tests passing.".to_string()));
    } else {
        panic!("expected session outline");
    }

    // 3. Layer detail (L3): default_mode: Some(Full)
    // All cards (including Ambient and Result) are included
    let outline_l3 = service
        .get_conversation_outline(
            ConversationOutlineParams::new(&full_session_id).with_layer("detail"),
        )
        .await
        .expect("outline L3");
    if let ConversationOutline::Session(s) = &outline_l3 {
        assert_eq!(
            s.turns.columns,
            vec![
                "index",
                "turn_id",
                "prompt",
                "activities",
                "cards",
                "started_at"
            ]
        );
        let acts = s.turns.rows[0].activities().expect("has activities");
        // All 5 cards are included
        assert_eq!(acts.len(), 5);
        assert!(acts.contains(&"ambient ast scanning".to_string()));
        assert!(acts.contains(&"Operation succeeded with all tests passing.".to_string()));
    } else {
        panic!("expected session outline");
    }

    // 4. Unknown layer returns Validation error with available layers hint
    let err = service
        .get_conversation_outline(
            ConversationOutlineParams::new(&full_session_id).with_layer("invalid_layer_xyz"),
        )
        .await
        .expect_err("unknown layer must fail");
    assert!(matches!(err, AppError::Validation(_)));
    let err_msg = err.to_string();
    assert!(err_msg.contains("Unknown layer 'invalid_layer_xyz'"));
    assert!(err_msg.contains("outline"));
    assert!(err_msg.contains("process"));
    assert!(err_msg.contains("detail"));

    drop(service);
    std::fs::remove_dir_all(root).ok();
}

#[tokio::test]
async fn outline_strips_shells_and_applies_48k_adaptive_qa_budget() {
    let (service, root) = setup_fixture_service("outline-491").await;
    let pool = service.pool();

    let adapter = ConversationAdapter {
        id: "ad-491".to_string(),
        name: "AD 491".to_string(),
        kind: ConversationAdapterKind::External,
        version: "1.0.0".to_string(),
        enabled: true,
        manifest_path: None,
        executable_path: None,
        content_hash: None,
        trusted_hash: None,
        trust_state: ConversationAdapterTrustState::Trusted,
        protocol_version: Some(1),
        capabilities: vec!["conversations.read".to_string()],
        input_kinds: vec![ConversationSourceKind::Directory],
        card_contract_version: Some(1),
        card_kinds: Vec::new(),
        projection_version: Some(1),
        app_kind: None,
        created_at: "2026-12-20T00:00:00Z".to_string(),
        updated_at: "2026-12-20T00:00:00Z".to_string(),
    };
    crate::backend::store::upsert_conversation_adapter_sqlx(pool, &adapter)
        .await
        .expect("upsert adapter");
    let source = ConversationStream {
        id: "src-491".to_string(),
        adapter_id: "ad-491".to_string(),
        name: "SRC 491".to_string(),
        kind: ConversationSourceKind::Directory,
        location: "/tmp/src-491".to_string(),
        config_json: None,
        created_at: "2026-12-20T00:00:00Z".to_string(),
        updated_at: "2026-12-20T00:00:00Z".to_string(),
    };
    crate::backend::store::upsert_conversation_stream_sqlx(pool, &source)
        .await
        .expect("upsert stream");

    let medium_answer = "M".repeat(2_000);
    let small_session = NormalizedConversationSession {
        external_id: "s-491-small".to_string(),
        title: Some("Small Shell Session".to_string()),
        source_locator: Some("fixture://s-491-small".to_string()),
        turns: vec![
            NormalizedConversationTurn {
                external_id: Some("t-1".to_string()),
                turn_index: 0,
                prompt: "# AGENTS.md instructions for /Users/dev/repo\n\n<INSTRUCTIONS>\nUse Rust.\n</INSTRUCTIONS>\n\nReal question".to_string(),
                parts: vec![make_text_part(&medium_answer)],
                ..Default::default()
            },
            NormalizedConversationTurn {
                external_id: Some("t-2".to_string()),
                turn_index: 1,
                prompt: "<codex_internal_context source=\"goal\">\nKeep going\n</codex_internal_context>".to_string(),
                parts: vec![make_text_part("Short follow-up")],
                ..Default::default()
            },
        ],
        ..Default::default()
    };
    let large_answer = "L".repeat(60 * 1024);
    let large_session = NormalizedConversationSession {
        external_id: "s-491-large".to_string(),
        title: Some("Large Over-Budget Session".to_string()),
        source_locator: Some("fixture://s-491-large".to_string()),
        turns: vec![NormalizedConversationTurn {
            external_id: Some("t-big-1".to_string()),
            turn_index: 0,
            prompt: "Analyze massive trace".to_string(),
            parts: vec![
                NormalizedConversationPart {
                    role: ConversationPartRole::Tool,
                    kind: ConversationPartKind::Command,
                    text: Some("cargo bench output 12345".to_string()),
                    language: None,
                    command: Some("cargo bench".to_string()),
                    cwd: None,
                    status: Some("success".to_string()),
                    exit_code: Some(0),
                    command_label: Some("bench".to_string()),
                    source_execution_id: None,
                    content_card: None,
                    metadata_json: None,
                },
                make_text_part(&large_answer),
            ],
            ..Default::default()
        }],
        ..Default::default()
    };
    crate::backend::store::import_conversation_sessions_sqlx(
        pool,
        &source,
        &[small_session, large_session],
        false,
    )
    .await
    .expect("import 491 sessions");

    let small_id = crate::backend::store::test_support::load_canonical_session_id_by_external_sqlx(
        pool,
        ConversationRecordKind::Session,
        "s-491-small",
    )
    .await
    .expect("small id");
    let small_outline = service
        .get_conversation_outline(ConversationOutlineParams::new(small_id).with_layer("outline"))
        .await
        .expect("small outline");
    match small_outline {
        ConversationOutline::Session(s) => {
            assert_eq!(s.turns.rows[0].prompt(), "Real question");
            assert_eq!(s.turns.rows[0].answer().unwrap().chars().count(), 2_000);
            assert!(s.turns.rows[1]
                .prompt()
                .starts_with("[folded: codex_internal_context ("));
        }
        _ => panic!("expected session outline"),
    }

    let large_id = crate::backend::store::test_support::load_canonical_session_id_by_external_sqlx(
        pool,
        ConversationRecordKind::Session,
        "s-491-large",
    )
    .await
    .expect("large id");
    let large_outline = service
        .get_conversation_outline(ConversationOutlineParams::new(large_id).with_layer("outline"))
        .await
        .expect("large outline");
    match large_outline {
        ConversationOutline::Session(s) => {
            let ans = s.turns.rows[0].answer().expect("trimmed answer");
            assert!(
                ans.contains("answer_card_id="),
                "missing answer_card_id: {ans}"
            );
            assert!(
                ans.contains("detail_chars=11"),
                "missing detail_chars (must exclude answer body): {ans}"
            );
            let start = ans.find("answer_card_id=").unwrap() + "answer_card_id=".len();
            let cid = ans[start..].split([' ', '|', ']']).next().unwrap();
            assert_eq!(
                cid.len(),
                12,
                "answer_card_id must default to 12 chars: {cid}"
            );
            let card = service
                .get_conversation_card(ConversationCardGetParams {
                    card_id: cid.to_string(),
                })
                .await
                .expect("answer_card_id must resolve via card get");
            assert_eq!(card.content.len(), large_answer.len());
        }
        _ => panic!("expected session outline"),
    }

    drop(service);
    std::fs::remove_dir_all(root).ok();
}

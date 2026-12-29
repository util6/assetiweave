use uuid::Uuid;

use crate::test_support::AppService;

#[tokio::test]
async fn backlog_groups_by_folded_project_tracks_watermarks_and_filters_slug() {
    let tmp = std::env::temp_dir().join(format!("aiw-backlog-t02-{}", Uuid::new_v4()));
    let db_dir = tmp.join("db");
    std::fs::create_dir_all(&db_dir).unwrap();
    let service = AppService::open_with_db_path(db_dir.join("app.db"))
        .await
        .unwrap();
    let pool = service.db.pool();

    let adapter = conversations::ConversationAdapter {
        id: "adapter-bl".to_string(),
        name: "Backlog".to_string(),
        kind: conversations::ConversationAdapterKind::External,
        version: "1.0.0".to_string(),
        enabled: true,
        manifest_path: None,
        executable_path: None,
        content_hash: None,
        trusted_hash: None,
        trust_state: conversations::ConversationAdapterTrustState::Trusted,
        protocol_version: Some(1),
        capabilities: vec!["read_session".to_string()],
        input_kinds: vec![conversations::ConversationSourceKind::Directory],
        card_contract_version: None,
        card_kinds: Vec::new(),
        projection_version: Some(1),
        app_kind: None,
        created_at: "2026-12-20T00:00:00Z".to_string(),
        updated_at: "2026-12-20T00:00:00Z".to_string(),
    };
    let source = conversations::ConversationStream {
        id: "src-bl".to_string(),
        adapter_id: "adapter-bl".to_string(),
        name: "BL".to_string(),
        kind: conversations::ConversationSourceKind::Directory,
        location: "/fixture/bl".to_string(),
        config_json: None,
        created_at: "2026-12-20T00:00:00Z".to_string(),
        updated_at: "2026-12-20T00:00:00Z".to_string(),
    };
    conversations::upsert_conversation_adapter_sqlx(pool, &adapter)
        .await
        .unwrap();
    conversations::upsert_conversation_stream_sqlx(pool, &source)
        .await
        .unwrap();

    let turns = |prefix: &str, count: u32| {
        (0..count)
            .map(|i| conversations::NormalizedConversationTurn {
                external_id: Some(format!("{prefix}-t{i}")),
                turn_index: i as i64,
                prompt: format!("turn {i}"),
                title: None,
                started_at: Some("2026-12-20T10:00:00Z".to_string()),
                ended_at: Some("2026-12-20T10:00:00Z".to_string()),
                model: None,
                parts: vec![],
                ..Default::default()
            })
            .collect()
    };

    conversations::import_conversation_sessions_sqlx(
        pool,
        &source,
        &[
            conversations::NormalizedConversationSession {
                external_id: "s-main".to_string(),
                title: Some("Main".to_string()),
                project_path: Some("~/code-space/alpha".to_string()),
                started_at: Some("2026-12-20T09:00:00Z".to_string()),
                updated_at: Some("2026-12-20T09:00:00Z".to_string()),
                source_locator: None,
                source_fingerprint: None,
                turns: turns("s-main", 3),
                execution_origin: Some("user".to_string()),
                execution_purpose: None,
                user_visible: Some(true),
            },
            conversations::NormalizedConversationSession {
                external_id: "s-wt".to_string(),
                title: Some("WT".to_string()),
                project_path: Some("~/.t3/worktrees/alpha/t3-123".to_string()),
                started_at: Some("2026-12-20T10:00:00Z".to_string()),
                updated_at: Some("2026-12-20T10:00:00Z".to_string()),
                source_locator: None,
                source_fingerprint: None,
                turns: turns("s-wt", 2),
                execution_origin: Some("user".to_string()),
                execution_purpose: None,
                user_visible: Some(true),
            },
            conversations::NormalizedConversationSession {
                external_id: "s-beta".to_string(),
                title: Some("Beta".to_string()),
                project_path: Some("~/code-space/beta".to_string()),
                started_at: Some("2026-12-20T11:00:00Z".to_string()),
                updated_at: Some("2026-12-20T11:00:00Z".to_string()),
                source_locator: None,
                source_fingerprint: None,
                turns: turns("s-beta", 1),
                execution_origin: Some("user".to_string()),
                execution_purpose: None,
                user_visible: Some(true),
            },
        ],
        false,
    )
    .await
    .unwrap();

    let main_id = conversations::test_support::load_canonical_session_id_by_external_sqlx(
        pool,
        conversations::ConversationRecordKind::Session,
        "s-main",
    )
    .await
    .unwrap();
    service
        .advance_memory_session_watermark("code-space-alpha", &main_id, 1)
        .await
        .unwrap();

    let view = service.get_memory_cognition_backlog(None).await.unwrap();
    assert_eq!(view.total_pending_sessions, 3);
    assert_eq!(view.total_pending_projects, 2);
    assert_eq!(view.projects[0].project_slug, "code-space-alpha");
    assert_eq!(view.projects[0].project_title, "alpha");
    assert_eq!(view.projects[0].pending_session_count, 2);
    assert_eq!(view.projects[0].pending_turn_count, 4); // (3 - 1) + 2
    assert_eq!(view.projects[0].sessions[0].title, "Main");
    assert_eq!(view.projects[0].sessions[0].current_watermark, 1);
    assert_eq!(view.projects[0].sessions[1].title, "WT");
    assert_eq!(view.projects[0].sessions[1].current_watermark, 0);

    let filtered = service
        .get_memory_cognition_backlog(Some("code-space-beta"))
        .await
        .unwrap();
    assert_eq!(filtered.total_pending_sessions, 1);
    assert_eq!(filtered.total_pending_projects, 1);
    assert_eq!(filtered.projects[0].project_slug, "code-space-beta");

    std::fs::remove_dir_all(tmp).ok();
}

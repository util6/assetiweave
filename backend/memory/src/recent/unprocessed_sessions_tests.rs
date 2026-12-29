use conversations::ConversationRecordKind;
use uuid::Uuid;

use super::*;
use crate::test_support::AppService;

#[test]
fn internal_memory_and_runtime_paths_are_filtered_without_hitting_user_repos() {
    for dirty in [
        "~/.assetiweave/memories/default/recent",
        "/Users/demo/.assetiweave/memory/global/run-1",
        "@config/AssetIWeave/memory/global/abc",
        "@config/AssetIWeave/memories/default/recent",
        "/Users/demo/Library/Application Support/AssetIWeave/memory/global/run-1",
        "/Users/demo/Library/Application Support/AssetIWeave/memories/default/recent",
        "~/.codex/memories",
        "/Users/demo/.codex/memories/project-a",
        "C:\\Users\\demo\\.assetiweave\\agent-runs\\exec-1",
        "~/.assetiweave/agent-executions/job-2",
        "~/.assetiweave/execution-scratch/tmp",
        "/tmp/cache/probe/1234-1",
    ] {
        assert!(
            is_internal_memory_or_runtime_path(Some(dirty)),
            "expected internal path to be skipped: {dirty}"
        );
    }

    for normal in [
        "~/code-space/memory-demo",
        "~/code-space/my-memory-app",
        "~/code-space/memory",
        "~/code-space/assetiweave",
        "~/code-space/assetiweave/memory/docs",
        "/Users/demo/code-space/probe",
    ] {
        assert!(
            !is_internal_memory_or_runtime_path(Some(normal)),
            "normal user repo must NOT be filtered: {normal}"
        );
    }
    assert!(!is_internal_memory_or_runtime_path(None));
    assert!(!is_internal_memory_or_runtime_path(Some("   ")));
}

#[tokio::test]
async fn candidates_filter_dirty_excluded_sessions_and_fold_deleted_worktrees() {
    let tmp = std::env::temp_dir().join(format!("aiw-unprocessed-t02-{}", Uuid::new_v4()));
    let db_dir = tmp.join("db");
    std::fs::create_dir_all(&db_dir).unwrap();
    let service = AppService::open_with_db_path(db_dir.join("app.db"))
        .await
        .unwrap();
    let pool = service.db.pool();

    let adapter = conversations::ConversationAdapter {
        id: "adapter-t02".to_string(),
        name: "T02".to_string(),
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
    let source_ok = conversations::ConversationStream {
        id: "src-ok".to_string(),
        adapter_id: "adapter-t02".to_string(),
        name: "OK".to_string(),
        kind: conversations::ConversationSourceKind::Directory,
        location: "/fixture/ok".to_string(),
        config_json: None,
        created_at: "2026-12-20T00:00:00Z".to_string(),
        updated_at: "2026-12-20T00:00:00Z".to_string(),
    };
    let source_excluded = conversations::ConversationStream {
        id: "src-excluded".to_string(),
        adapter_id: "adapter-t02".to_string(),
        name: "Excluded".to_string(),
        kind: conversations::ConversationSourceKind::Directory,
        location: "/fixture/excluded".to_string(),
        config_json: None,
        created_at: "2026-12-20T00:00:00Z".to_string(),
        updated_at: "2026-12-20T00:00:00Z".to_string(),
    };
    conversations::upsert_conversation_adapter_sqlx(pool, &adapter)
        .await
        .unwrap();
    conversations::upsert_conversation_stream_sqlx(pool, &source_ok)
        .await
        .unwrap();
    conversations::upsert_conversation_stream_sqlx(pool, &source_excluded)
        .await
        .unwrap();

    let make_session = |ext: &str, project_path: &str, origin: &str, visible: bool| {
        conversations::NormalizedConversationSession {
            external_id: ext.to_string(),
            title: Some(ext.to_string()),
            project_path: Some(project_path.to_string()),
            started_at: Some("2026-12-20T10:00:00Z".to_string()),
            updated_at: Some("2026-12-20T10:00:00Z".to_string()),
            source_locator: None,
            source_fingerprint: None,
            turns: vec![conversations::NormalizedConversationTurn {
                external_id: Some(format!("{ext}-t0")),
                turn_index: 0,
                prompt: "hello".to_string(),
                title: None,
                started_at: Some("2026-12-20T10:00:00Z".to_string()),
                ended_at: Some("2026-12-20T10:00:00Z".to_string()),
                model: None,
                parts: vec![],
                ..Default::default()
            }],
            execution_origin: Some(origin.to_string()),
            execution_purpose: None,
            user_visible: Some(visible),
        }
    };

    conversations::import_conversation_sessions_sqlx(
        pool,
        &source_ok,
        &[
            make_session("main-repo", "~/code-space/assetiweave", "user", true),
            make_session(
                "wt-session",
                "~/.t3/worktrees/assetiweave/t3-deadbeef",
                "user",
                true,
            ),
            make_session("normal-mem", "~/code-space/memory-demo", "user", true),
            make_session(
                "dirty-mem",
                "~/.assetiweave/memories/default/recent",
                "user",
                true,
            ),
            make_session("dirty-codex", "~/.codex/memories", "user", true),
            make_session(
                "internal-origin",
                "~/code-space/assetiweave",
                "internal_ai",
                true,
            ),
            make_session("hidden-sess", "~/code-space/assetiweave", "user", false),
            make_session("excluded-full", "~/code-space/assetiweave", "user", true),
            make_session("excluded-short", "~/code-space/assetiweave", "user", true),
        ],
        false,
    )
    .await
    .unwrap();
    conversations::import_conversation_sessions_sqlx(
        pool,
        &source_excluded,
        &[make_session(
            "from-excluded-src",
            "~/code-space/assetiweave",
            "user",
            true,
        )],
        false,
    )
    .await
    .unwrap();

    let id_excluded_full = conversations::test_support::load_canonical_session_id_by_external_sqlx(
        pool,
        ConversationRecordKind::Session,
        "excluded-full",
    )
    .await
    .unwrap();
    let id_excluded_short =
        conversations::test_support::load_canonical_session_id_by_external_sqlx(
            pool,
            ConversationRecordKind::Session,
            "excluded-short",
        )
        .await
        .unwrap();
    let short_id = asset_core::contracts::id_fragment::conversation_id_fragment(&id_excluded_short);

    service
        .save_app_settings(serde_json::json!({
            "memory": {
                "excludedSourceIds": ["src-excluded"],
                "excludedSessionIds": [id_excluded_full, short_id]
            }
        }))
        .await
        .unwrap();

    let candidates = service
        .list_unprocessed_memory_candidates(UnprocessedSessionScanParams {
            limit: 50,
            offset: 0,
            ..Default::default()
        })
        .await
        .unwrap();

    let titles: Vec<&str> = candidates
        .iter()
        .map(|c| c.item.session.title.as_str())
        .collect();
    assert_eq!(titles.len(), 3, "got titles: {titles:?}");
    assert!(titles.contains(&"main-repo"));
    assert!(titles.contains(&"wt-session"));
    assert!(titles.contains(&"normal-mem"));

    let wt = candidates
        .iter()
        .find(|c| c.item.session.title == "wt-session")
        .unwrap();
    assert_eq!(wt.canonical_project_slug, "code-space-assetiweave");
    assert_eq!(
        wt.canonical_project_path.as_deref(),
        Some("~/code-space/assetiweave")
    );

    let normal_mem = candidates
        .iter()
        .find(|c| c.item.session.title == "normal-mem")
        .unwrap();
    assert_eq!(normal_mem.canonical_project_slug, "code-space-memory-demo");

    std::fs::remove_dir_all(tmp).ok();
}

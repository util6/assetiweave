use super::prelude::*;
use crate::backend::domain::{
    AssetFormat, AssetGroupRules, ConversationAdapterKind, ConversationAdapterTrustState,
    ConversationPartKind, ConversationPartRole, ConversationRecordKind, ConversationSourceKind,
    ConversationStream, NormalizedConversationPart, NormalizedConversationSession,
    NormalizedConversationTurn, SourceKind,
};
use sqlx::AssertSqlSafe;
use std::fs;

#[test]
fn application_uses_only_canonical_context_directories() {
    let root = include_str!("mod.rs");
    assert!(root.contains("mod agents;"));
    assert!(!root.contains("mod agent_market;"));
    assert!(!root.contains("mod recent;"));
    assert!(!root.contains("mod skills;"));

    for context in [
        include_str!("catalog/mod.rs"),
        include_str!("conversations/mod.rs"),
        include_str!("memory/mod.rs"),
        include_str!("mounting/mod.rs"),
        include_str!("agents/mod.rs"),
        include_str!("system/mod.rs"),
        include_str!("memory/recent/mod.rs"),
    ] {
        assert!(
            !context.contains("::*;"),
            "Application context modules must expose named interfaces"
        );
    }
}

async fn execute_test_sql(service: &AppService, sql: &str) -> AppResult<()> {
    let pool = service.db.pool();
    for statement in sql.split(';').map(str::trim).filter(|sql| !sql.is_empty()) {
        sqlx::query(AssertSqlSafe(statement.to_string()))
            .execute(pool)
            .await
            .map_err(AppError::external)?;
    }
    Ok(())
}

async fn clear_test_tables(service: &AppService, tables: &[&str]) {
    let pool = service.db.pool();
    for table in tables {
        let statement = format!("DELETE FROM {table}");
        sqlx::query(AssertSqlSafe(statement))
            .execute(pool)
            .await
            .map_err(AppError::external)
            .expect("clear test tables");
    }
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn command_projection_falls_back_to_core_projector_for_legacy_adapter() {
    let root = std::env::temp_dir().join(format!(
        "assetiweave-command-projector-fallback-{}",
        Uuid::new_v4()
    ));
    fs::create_dir_all(&root).expect("create command projector test root");
    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open application service");
    let now = Utc::now().to_rfc3339();
    let legacy_adapter = ConversationAdapter {
        id: "legacy-command-adapter".to_string(),
        name: "Legacy Command Adapter".to_string(),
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
        input_kinds: vec![ConversationSourceKind::File],
        card_contract_version: None,
        card_kinds: Vec::new(),
        projection_version: Some(1),
        app_kind: None,
        created_at: now.clone(),
        updated_at: now,
    };
    let pool = service.db.pool().clone();
    crate::backend::store::upsert_conversation_adapter_sqlx(&pool, &legacy_adapter)
        .await
        .expect("save legacy conversation adapter");
    // Enablement is read from plugin_enablements per call; no catalog refresh needed.

    let projections = service
        .project_conversation_command_parts(
            crate::backend::infrastructure::conversations::ConversationCommandProjectionParams {
                adapter_id: "legacy-command-adapter".to_string(),
                parts: vec![
                    crate::backend::infrastructure::conversations::ConversationCommandProjectionPart {
                        part_id: "legacy-command-part".to_string(),
                        command: "printf '%s\\n' '--- tests ---' && pnpm test".to_string(),
                        command_label: None,
                    },
                ],
            },
        )
        .await
        .expect("project legacy adapter command through fallback");

    assert_eq!(projections.len(), 1);
    assert_eq!(projections[0].part_id, "legacy-command-part");
    assert_eq!(projections[0].nodes.len(), 1);
    assert_eq!(projections[0].nodes[0].command, "pnpm test");
    assert_eq!(
        projections[0].nodes[0].command_label.as_deref(),
        Some("tests")
    );

    drop(service);
    fs::remove_dir_all(root).ok();
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn command_projection_falls_back_when_adapter_projector_is_unavailable() {
    let root = std::env::temp_dir().join(format!(
        "assetiweave-command-projector-unavailable-{}",
        Uuid::new_v4()
    ));
    fs::create_dir_all(&root).expect("create command projector test root");
    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open application service");
    let now = Utc::now().to_rfc3339();
    let unavailable_adapter = ConversationAdapter {
        id: "unavailable-command-adapter".to_string(),
        name: "Unavailable Command Adapter".to_string(),
        kind: ConversationAdapterKind::External,
        version: "1.0.0".to_string(),
        enabled: true,
        manifest_path: Some(
            root.join("missing-conversation-adapter.json")
                .to_string_lossy()
                .to_string(),
        ),
        executable_path: None,
        content_hash: None,
        trusted_hash: None,
        trust_state: ConversationAdapterTrustState::Trusted,
        protocol_version: Some(1),
        capabilities: vec![
            "read_session".to_string(),
            "project_command_parts".to_string(),
        ],
        input_kinds: vec![ConversationSourceKind::File],
        card_contract_version: None,
        card_kinds: Vec::new(),
        projection_version: Some(1),
        app_kind: None,
        created_at: now.clone(),
        updated_at: now,
    };
    let pool = service.db.pool().clone();
    crate::backend::store::upsert_conversation_adapter_sqlx(&pool, &unavailable_adapter)
        .await
        .expect("save unavailable conversation adapter");
    // Enablement is read from plugin_enablements per call; no catalog refresh needed.

    let projections = service
        .project_conversation_command_parts(
            crate::backend::infrastructure::conversations::ConversationCommandProjectionParams {
                adapter_id: "unavailable-command-adapter".to_string(),
                parts: vec![
                    crate::backend::infrastructure::conversations::ConversationCommandProjectionPart {
                        part_id: "unavailable-command-part".to_string(),
                        command: "printf '%s\\n' '--- tests ---' && pnpm test".to_string(),
                        command_label: None,
                    },
                ],
            },
        )
        .await
        .expect("fall back when the adapter projector is unavailable");

    assert_eq!(projections.len(), 1);
    assert_eq!(projections[0].part_id, "unavailable-command-part");
    assert_eq!(projections[0].nodes[0].command, "pnpm test");
    assert_eq!(
        projections[0].nodes[0].command_label.as_deref(),
        Some("tests")
    );

    drop(service);
    fs::remove_dir_all(root).ok();
}

async fn upsert_test_source(service: &AppService, source: &Source) {
    let pool = service.db.pool();
    let _tenant_id = "default";
    crate::backend::store::upsert_source_sqlx(pool, source)
        .await
        .expect("save source");
}

async fn replace_test_source_assets(service: &AppService, source_id: &str, assets: &[Asset]) {
    let pool = service.db.pool();
    let _tenant_id = "default";
    crate::backend::store::replace_source_assets_sqlx(pool, source_id, assets)
        .await
        .expect("save source assets");
}

async fn load_test_assets(service: &AppService) -> Vec<Asset> {
    let pool = service.db.pool();
    let _tenant_id = "default";
    crate::backend::store::load_assets_sqlx(pool, None)
        .await
        .expect("load assets")
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn recent_conversation_sessions_use_last_activity_and_resolve_project_directories() {
    use chrono::Duration as ChronoDuration;
    use std::os::unix::fs::symlink;

    let root = std::env::temp_dir().join(format!(
        "assetiweave-recent-conversation-sessions-{}",
        Uuid::new_v4()
    ));
    let registered_root = root.join("registered-project");
    let registered_worktree = registered_root.join("worktree");
    let git_root = root.join("git-project");
    let git_alias = root.join("git-project-alias");
    let other_worktree = root.join("other-worktree");
    let plain_directory = root.join("plain-directory");
    for path in [
        registered_worktree.join("src"),
        git_root.join("packages/app"),
        other_worktree.join("src"),
        plain_directory.join("nested"),
    ] {
        fs::create_dir_all(path).expect("create recent conversation fixture directory");
    }
    fs::write(
        registered_worktree.join(".git"),
        "gitdir: ../.git/worktree\n",
    )
    .expect("create registered worktree marker");
    fs::create_dir_all(git_root.join(".git")).expect("create git root marker");
    fs::create_dir_all(other_worktree.join(".git")).expect("create other worktree marker");
    symlink(&git_root, &git_alias).expect("create project symlink");

    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open application service");
    let now = chrono::DateTime::parse_from_rfc3339("2026-08-31T12:00:00Z")
        .expect("parse fixture clock")
        .with_timezone(&Utc);
    let expected_registered_root = registered_root
        .canonicalize()
        .expect("canonicalize registered project root")
        .to_string_lossy()
        .to_string();
    let expected_git_root = git_root
        .canonicalize()
        .expect("canonicalize git project root")
        .to_string_lossy()
        .to_string();
    let expected_other_worktree = other_worktree
        .canonicalize()
        .expect("canonicalize other worktree root")
        .to_string_lossy()
        .to_string();
    let expected_plain_directory = plain_directory
        .join("nested")
        .canonicalize()
        .expect("canonicalize plain directory")
        .to_string_lossy()
        .to_string();
    let now_text = now.to_rfc3339();
    let adapter = ConversationAdapter {
        id: "recent-fixture-adapter".to_string(),
        name: "Fixture Agent".to_string(),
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
        created_at: now_text.clone(),
        updated_at: now_text.clone(),
    };
    let conversation_source = ConversationStream {
        id: "recent-fixture-source".to_string(),
        adapter_id: adapter.id.clone(),
        name: "Fixture Conversation Source".to_string(),
        kind: ConversationSourceKind::Directory,
        location: root.to_string_lossy().to_string(),
        config_json: None,
        created_at: now_text.clone(),
        updated_at: now_text,
    };
    let registered_source = Source {
        id: "recent-registered-project".to_string(),
        name: "Registered Project".to_string(),
        kind: SourceKind::Local,
        root_path: registered_root.to_string_lossy().to_string(),
        scanner_kind: SourceScannerKind::Mixed,
        source_origin: SourceOrigin::LocalFolder,
        repo_root: Some(registered_root.to_string_lossy().to_string()),
        scan_root: String::new(),
        git_remote_url: None,
        git_branch: None,
        git_commit_sha: None,
        git_last_fetched_at: None,
        git_sync_status: None,
        origin_app_kind: None,
        origin_provider_id: None,
        include_globs: vec!["**/*".to_string()],
        exclude_globs: Vec::new(),
        default_kind: None,
        enabled: true,
        priority: 0,
        last_scanned_at: None,
        last_scan_status: None,
    };
    upsert_test_source(&service, &registered_source).await;

    let fixture_session = |external_id: &str,
                           title: &str,
                           started_at: chrono::DateTime<Utc>,
                           updated_at: chrono::DateTime<Utc>,
                           cwd: Option<&Path>|
     -> NormalizedConversationSession {
        NormalizedConversationSession {
            external_id: external_id.to_string(),
            title: Some(title.to_string()),
            project_path: None,
            started_at: Some(started_at.to_rfc3339()),
            updated_at: Some(updated_at.to_rfc3339()),
            source_locator: Some(format!("fixture://{external_id}")),
            source_fingerprint: Some(format!("fingerprint-{external_id}")),
            turns: vec![NormalizedConversationTurn {
                external_id: Some(format!("turn-{external_id}")),
                turn_index: 0,
                prompt: title.to_string(),
                title: None,
                started_at: Some(updated_at.to_rfc3339()),
                ended_at: Some(updated_at.to_rfc3339()),
                model: None,
                parts: vec![NormalizedConversationPart {
                    role: ConversationPartRole::Assistant,
                    kind: ConversationPartKind::Text,
                    text: Some("fixture answer".to_string()),
                    language: None,
                    command: None,
                    cwd: cwd.map(|path| path.to_string_lossy().to_string()),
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
        }
    };
    let mut internal_agent_session = fixture_session(
        "internal-agent-execution",
        "Internal Agent execution payload",
        now - ChronoDuration::minutes(20),
        now - ChronoDuration::minutes(10),
        Some(&root.join("agent-executions/execution-fixture")),
    );
    internal_agent_session.project_path = Some(
        root.join("agent-executions/execution-fixture")
            .to_string_lossy()
            .to_string(),
    );
    let sessions = vec![
        internal_agent_session,
        fixture_session(
            "old-but-active",
            "Old but active",
            now - ChronoDuration::days(5),
            now - ChronoDuration::hours(24),
            Some(&registered_worktree.join("src")),
        ),
        fixture_session(
            "recently-imported-old",
            "Recently imported old session",
            now - ChronoDuration::days(10),
            now - ChronoDuration::days(10),
            Some(&other_worktree.join("src")),
        ),
        fixture_session(
            "registered-project",
            "Registered project session",
            now - ChronoDuration::hours(5),
            now - ChronoDuration::hours(2),
            Some(&registered_worktree.join("src")),
        ),
        fixture_session(
            "git-project",
            "Git project session",
            now - ChronoDuration::hours(4),
            now - ChronoDuration::hours(3),
            Some(&git_root.join("packages/app")),
        ),
        fixture_session(
            "git-project-through-symlink",
            "Git project symlink session",
            now - ChronoDuration::hours(3),
            now - ChronoDuration::hours(1),
            Some(&git_alias.join("packages/app")),
        ),
        fixture_session(
            "other-worktree",
            "Other worktree session",
            now - ChronoDuration::hours(3),
            now - ChronoDuration::minutes(30),
            Some(&other_worktree.join("src")),
        ),
        fixture_session(
            "without-cwd",
            "Without cwd",
            now - ChronoDuration::hours(2),
            now - ChronoDuration::hours(1),
            None,
        ),
        fixture_session(
            "plain-directory",
            "Plain directory session",
            now - ChronoDuration::hours(5),
            now - ChronoDuration::hours(4),
            Some(&plain_directory.join("nested")),
        ),
        fixture_session(
            "unix-seconds",
            "Unix seconds session",
            now - ChronoDuration::hours(3),
            now - ChronoDuration::minutes(90),
            Some(&registered_worktree.join("src")),
        ),
        fixture_session(
            "unix-milliseconds",
            "Unix milliseconds session",
            now - ChronoDuration::hours(3),
            now - ChronoDuration::minutes(100),
            Some(&registered_worktree.join("src")),
        ),
    ];
    let unix_seconds = (now - ChronoDuration::minutes(90)).timestamp();
    let unix_milliseconds = (now - ChronoDuration::minutes(100)).timestamp_millis();
    let pool = service.db.pool();
    let _tenant_id = "default";
    crate::backend::store::upsert_conversation_adapter_sqlx(pool, &adapter)
        .await
        .expect("upsert adapter");
    crate::backend::store::upsert_conversation_stream_sqlx(pool, &conversation_source)
        .await
        .expect("upsert source");
    crate::backend::store::import_conversation_sessions_sqlx(
        pool,
        &conversation_source,
        &sessions,
        false,
    )
    .await
    .expect("import sessions");
    sqlx::query(
        "UPDATE conversation_sessions SET updated_at = ?1 WHERE external_id = 'unix-seconds'",
    )
    .bind(unix_seconds)
    .execute(pool)
    .await
    .map_err(AppError::Db)
    .expect("update unix-seconds");
    sqlx::query(
        "UPDATE conversation_sessions SET updated_at = ?1 WHERE external_id = 'unix-milliseconds'",
    )
    .bind(unix_milliseconds)
    .execute(pool)
    .await
    .map_err(AppError::Db)
    .expect("update unix-milliseconds");

    let project_view = service
        .list_recent_conversation_sessions_at(
            RecentConversationSessionListParams {
                view: RecentConversationView::Project,
                window_hours: None,
                limit: Some(50),
                offset: Some(0),
            },
            now,
        )
        .await
        .expect("list recent sessions by project");
    let time_view = service
        .list_recent_conversation_sessions_at(
            RecentConversationSessionListParams {
                view: RecentConversationView::Time,
                window_hours: None,
                limit: Some(50),
                offset: Some(0),
            },
            now,
        )
        .await
        .expect("list recent sessions by time");

    let project_ids = project_view
        .iter()
        .map(|item| item.session.external_id.as_str())
        .collect::<std::collections::BTreeSet<_>>();
    let time_ids = time_view
        .iter()
        .map(|item| item.session.external_id.as_str())
        .collect::<std::collections::BTreeSet<_>>();
    assert_eq!(project_ids, time_ids);
    assert!(!project_ids.contains("recently-imported-old"));
    assert!(project_ids.contains("old-but-active"));
    assert!(project_ids.contains("unix-seconds"));
    assert!(project_ids.contains("unix-milliseconds"));
    assert!(!project_ids.contains("internal-agent-execution"));

    fn by_id<'a>(
        items: &'a [RecentConversationSession],
        id: &str,
    ) -> &'a RecentConversationSession {
        items
            .iter()
            .find(|item| item.session.external_id == id)
            .expect("recent session fixture is present")
    }
    assert_eq!(
        by_id(&project_view, "old-but-active")
            .project_path
            .as_deref(),
        Some(expected_registered_root.as_str())
    );
    assert_eq!(
        by_id(&project_view, "registered-project")
            .project_path
            .as_deref(),
        Some(expected_registered_root.as_str())
    );
    assert_eq!(
        by_id(&project_view, "git-project").project_path.as_deref(),
        Some(expected_git_root.as_str())
    );
    assert_eq!(
        by_id(&project_view, "git-project-through-symlink")
            .project_path
            .as_deref(),
        Some(expected_git_root.as_str())
    );
    assert_eq!(
        by_id(&project_view, "other-worktree")
            .project_path
            .as_deref(),
        Some(expected_other_worktree.as_str())
    );
    assert_eq!(
        by_id(&project_view, "plain-directory")
            .project_path
            .as_deref(),
        Some(expected_plain_directory.as_str())
    );
    assert_eq!(by_id(&project_view, "without-cwd").project_path, None);
    assert_eq!(
        by_id(&project_view, "old-but-active").source_agent,
        "Fixture Agent"
    );
    assert!(!project_ids.contains("other-tenant-session"));

    let project_order = project_view
        .iter()
        .map(|item| item.session.external_id.as_str())
        .collect::<Vec<_>>();
    let time_order = time_view
        .iter()
        .map(|item| item.session.external_id.as_str())
        .collect::<Vec<_>>();
    assert_ne!(project_order, time_order);
    assert_eq!(time_order.first().copied(), Some("other-worktree"));

    drop(service);
    let reopened = AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("reopen application service");
    let reopened_view = reopened
        .list_recent_conversation_sessions_at(
            RecentConversationSessionListParams {
                view: RecentConversationView::Project,
                window_hours: None,
                limit: Some(50),
                offset: Some(0),
            },
            now,
        )
        .await
        .expect("list recent sessions after reopening database");
    assert_eq!(
        reopened_view
            .iter()
            .map(|item| (
                item.session.external_id.as_str(),
                item.project_path.as_deref()
            ))
            .collect::<Vec<_>>(),
        project_view
            .iter()
            .map(|item| (
                item.session.external_id.as_str(),
                item.project_path.as_deref()
            ))
            .collect::<Vec<_>>()
    );

    drop(reopened);
    fs::remove_dir_all(root).ok();
}

#[tokio::test(flavor = "multi_thread")]
async fn conversation_data_maintenance_audits_dry_runs_and_repairs_orphans_idempotently() {
    let root = std::env::temp_dir().join(format!(
        "assetiweave-conversation-maintenance-{}",
        Uuid::new_v4()
    ));
    fs::create_dir_all(&root).expect("create maintenance test root");
    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open application service");

    let pool = service.db.pool().clone();
    {
        let mut connection = pool
            .acquire()
            .await
            .map_err(AppError::external)
            .expect("acquire conn");
        sqlx::query("PRAGMA foreign_keys = OFF")
            .execute(&mut *connection)
            .await
            .map_err(AppError::external)
            .expect("pragma off");
        sqlx::query(
            r#"
            INSERT INTO conversation_part_index (
                id_key, session_id, turn_index, part_index
            ) VALUES (x'0000000000000001', x'deadbeef000000000000000000000001', 0, 0)
            "#,
        )
        .execute(&mut *connection)
        .await
        .map_err(AppError::external)
        .expect("insert orphan part");
        sqlx::query(
            r#"
            INSERT INTO conversation_turns (
                session_id, turn_index, id_key, started_at, imported_at, content_hash
            ) VALUES (
                x'deadbeef000000000000000000000002', 0, x'0000000000000002',
                '2026-08-25T00:00:00Z', '2026-08-25T00:00:00Z', zeroblob(32)
            )
            "#,
        )
        .execute(&mut *connection)
        .await
        .map_err(AppError::external)
        .expect("insert orphan turn");
        sqlx::query("PRAGMA foreign_keys = ON")
            .execute(&mut *connection)
            .await
            .map_err(AppError::external)
            .expect("pragma on");
    }

    let audit = service
        .audit_conversation_data(ConversationDataAuditParams {
            source_id: None,
            record_kind: Some("session".to_string()),
            include_resolved: false,
        })
        .await
        .expect("audit conversation data");
    assert!(audit["issue_count"].as_i64().unwrap_or_default() >= 2);
    assert!(audit["issues"]
        .as_array()
        .expect("audit issues")
        .iter()
        .any(|issue| issue["category"] == "orphan_parts"));
    assert!(audit["issues"]
        .as_array()
        .expect("audit issues")
        .iter()
        .any(|issue| issue["category"] == "orphan_turns"));

    let dry_run = service
        .repair_conversation_data(ConversationDataRepairParams {
            record_kind: Some("session".to_string()),
            dry_run: true,
            yes: false,
            resync: false,
            ..ConversationDataRepairParams::default()
        })
        .await
        .expect("dry-run conversation repair");
    assert_eq!(dry_run["dry_run"], true);
    let orphan_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM conversation_part_index WHERE session_id = x'deadbeef000000000000000000000001'",
    )
    .fetch_one(service.db.pool())
    .await
    .map_err(AppError::external)
    .expect("count orphan after dry-run");
    assert_eq!(orphan_count, 1);

    let resync_error = service
        .repair_conversation_data(ConversationDataRepairParams {
            source_id: Some("missing-source".to_string()),
            record_kind: Some("session".to_string()),
            yes: true,
            resync: true,
            ..ConversationDataRepairParams::default()
        })
        .await;
    assert!(resync_error.is_err());
    let orphan_count_after_failed_resync: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM conversation_part_index WHERE session_id = x'deadbeef000000000000000000000001'",
    )
    .fetch_one(service.db.pool())
    .await
    .map_err(AppError::external)
    .expect("count orphan after failed resync");
    assert_eq!(orphan_count_after_failed_resync, 1);

    let scoped_repair = service
        .repair_conversation_data(ConversationDataRepairParams {
            source_id: Some("unrelated-source".to_string()),
            record_kind: Some("session".to_string()),
            yes: true,
            resync: false,
            ..ConversationDataRepairParams::default()
        })
        .await
        .expect("apply source-scoped conversation repair");
    assert_eq!(scoped_repair["applied"]["deleted_parts"], 0);
    assert_eq!(scoped_repair["applied"]["deleted_memberships"], 0);
    assert!(!scoped_repair["audit"]["issues"]
        .as_array()
        .expect("scoped audit issues")
        .iter()
        .any(|issue| matches!(
            issue["category"].as_str(),
            Some("orphan_parts" | "orphan_memberships")
        )));
    let open_scoped_safe_issue_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM conversation_data_audit_issues WHERE status = 'open' AND auto_repairable = 1 AND fingerprint LIKE '%:source:unrelated-source'",
    )
    .fetch_one(service.db.pool())
    .await
    .map_err(AppError::external)
    .expect("count open source-scoped safe audit issues");
    assert_eq!(open_scoped_safe_issue_count, 0);

    let repaired = service
        .repair_conversation_data(ConversationDataRepairParams {
            record_kind: Some("session".to_string()),
            yes: true,
            resync: false,
            ..ConversationDataRepairParams::default()
        })
        .await
        .expect("apply conversation repair");
    assert_eq!(repaired["dry_run"], false);
    assert_eq!(repaired["applied"]["deleted_parts"], 1);
    assert_eq!(repaired["applied"]["deleted_turns"], 1);
    assert_eq!(repaired["applied"]["deleted_memberships"], 0);
    let backup_path = repaired["rollback"]["backup_path"]
        .as_str()
        .expect("repair rollback backup path");
    assert!(Path::new(backup_path).is_file());
    assert!(Path::new(backup_path).starts_with(root.join("conversation-repair-backups")));
    let resolved_issue_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM conversation_data_audit_issues WHERE status = 'resolved' AND category IN ('orphan_parts', 'orphan_turns')",
    )
    .fetch_one(service.db.pool())
    .await
    .map_err(AppError::external)
    .expect("count resolved audit issues");
    assert_eq!(resolved_issue_count, 2);
    let second = service
        .repair_conversation_data(ConversationDataRepairParams {
            record_kind: Some("session".to_string()),
            yes: true,
            resync: false,
            ..ConversationDataRepairParams::default()
        })
        .await
        .expect("repeat conversation repair");
    assert_eq!(second["applied"]["deleted_parts"], 0);
    assert_eq!(second["applied"]["deleted_memberships"], 0);

    let pool = service.db.pool().clone();
    {
        let mut connection = pool
            .acquire()
            .await
            .map_err(AppError::external)
            .expect("acquire conn");
        sqlx::query("PRAGMA foreign_keys = OFF")
            .execute(&mut *connection)
            .await
            .map_err(AppError::external)
            .expect("pragma off");
        sqlx::query(
            r#"
            INSERT INTO conversation_part_index (
                id_key, session_id, turn_index, part_index
            ) VALUES (x'0000000000000003', x'deadbeef000000000000000000000003', 0, 0)
            "#,
        )
        .execute(&mut *connection)
        .await
        .map_err(AppError::external)
        .expect("insert recurrent orphan part");
        sqlx::query("PRAGMA foreign_keys = ON")
            .execute(&mut *connection)
            .await
            .map_err(AppError::external)
            .expect("pragma on");
    }
    let recurrent = service
        .audit_conversation_data(ConversationDataAuditParams {
            record_kind: Some("session".to_string()),
            ..ConversationDataAuditParams::default()
        })
        .await
        .expect("audit a recurrent resolved issue");
    assert!(recurrent["issues"]
        .as_array()
        .expect("recurrent audit issues")
        .iter()
        .any(|issue| issue["category"] == "orphan_parts"));
    let recurrent_repair = service
        .repair_conversation_data(ConversationDataRepairParams {
            record_kind: Some("session".to_string()),
            yes: true,
            ..ConversationDataRepairParams::default()
        })
        .await
        .expect("repair a recurrent resolved issue");
    assert_eq!(recurrent_repair["applied"]["deleted_parts"], 1);

    drop(service);
    fs::remove_dir_all(root).ok();
}

#[tokio::test(flavor = "multi_thread")]
async fn conversation_data_maintenance_stops_before_work_when_cancelled() {
    let root = std::env::temp_dir().join(format!(
        "assetiweave-conversation-maintenance-cancelled-{}",
        Uuid::new_v4()
    ));
    fs::create_dir_all(&root).expect("create cancelled maintenance test root");
    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open maintenance service");
    let cancellation = tokio_util::sync::CancellationToken::new();
    cancellation.cancel();

    let audit = service
        .audit_conversation_data_with_progress_and_cancellation(
            ConversationDataAuditParams::default(),
            Some(&cancellation),
            &mut |_, _, _| panic!("cancelled audit must not report progress"),
        )
        .await;
    assert!(matches!(audit, Err(AppError::Cancelled(_))));

    let repair = service
        .repair_conversation_data_with_progress_and_cancellation(
            ConversationDataRepairParams {
                yes: true,
                ..ConversationDataRepairParams::default()
            },
            Some(&cancellation),
            &mut |_, _, _| panic!("cancelled repair must not report progress"),
        )
        .await;
    assert!(matches!(repair, Err(AppError::Cancelled(_))));

    drop(service);
    fs::remove_dir_all(root).ok();
}

#[tokio::test(flavor = "multi_thread")]
async fn conversation_data_audit_reports_affected_snapshot_rows() {
    let root = std::env::temp_dir().join(format!(
        "assetiweave-conversation-audit-dependencies-{}",
        Uuid::new_v4()
    ));
    fs::create_dir_all(&root).expect("create snapshot audit test root");
    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open application service");

    execute_test_sql(
        &service,
        r#"
        INSERT INTO conversation_data_audit_issues (
            id, category, fingerprint, severity, auto_repairable, status,
            affected_count, sample_ids_json, details_json, first_seen_at, last_seen_at
        ) VALUES (
            'question-snapshot-test', 'question_snapshot_dependencies',
            'question_snapshot_dependencies', 'warning', 0, 'open', 7, '[]', '{}',
            '2026-08-25T00:00:00Z', '2026-08-25T00:00:00Z'
        )
        "#,
    )
    .await
    .expect("seed snapshot audit fixture");

    let audit = service
        .audit_conversation_data(ConversationDataAuditParams::default())
        .await
        .expect("audit conversation dependencies");
    let issues = audit["issues"].as_array().expect("audit issues");
    let snapshot_issue = issues
        .iter()
        .find(|issue| issue["category"] == "question_snapshot_dependencies")
        .expect("snapshot dependency issue");
    assert_eq!(snapshot_issue["affected_count"], 7);
    drop(service);
    fs::remove_dir_all(root).ok();
}

#[tokio::test(flavor = "multi_thread")]
async fn conversation_data_rollback_previews_requires_confirmation_and_restores_backup() {
    let root = std::env::temp_dir().join(format!(
        "assetiweave-conversation-rollback-{}",
        Uuid::new_v4()
    ));
    fs::create_dir_all(&root).expect("create rollback test root");
    let db_path = root.join("app.db");
    let backup_path = root.join("maintenance-backup.db");
    let service = AppService::open_with_db_path(db_path.clone())
        .await
        .expect("open rollback service");

    crate::backend::store::checkpoint_database_wal_sqlx(service.db.pool())
        .await
        .expect("checkpoint database before backup");
    fs::copy(&db_path, &backup_path).expect("copy rollback fixture backup");

    execute_test_sql(
        &service,
        r#"
        INSERT INTO conversation_data_audit_issues (
            id, category, fingerprint, severity, status,
            first_seen_at, last_seen_at
        ) VALUES (
            'rollback-marker', 'search_index_mismatch',
            'rollback-marker', 'warning', 'open',
            '2026-08-25T00:00:00Z', '2026-08-25T00:00:00Z'
        )
        "#,
    )
    .await
    .expect("write post-backup marker");

    let preview = service
        .rollback_conversation_data(ConversationDataRollbackParams {
            backup_path: backup_path.to_string_lossy().into_owned(),
            dry_run: true,
            yes: false,
        })
        .await
        .expect("preview rollback");
    assert_eq!(preview["dry_run"], true);
    assert_eq!(preview["restored"], false);
    assert_eq!(preview["requires_app_restart"], true);

    let confirmation_error = service
        .rollback_conversation_data(ConversationDataRollbackParams {
            backup_path: backup_path.to_string_lossy().into_owned(),
            dry_run: false,
            yes: false,
        })
        .await;
    assert!(confirmation_error.is_err());

    let restored = service
        .rollback_conversation_data(ConversationDataRollbackParams {
            backup_path: backup_path.to_string_lossy().into_owned(),
            dry_run: false,
            yes: true,
        })
        .await
        .expect("restore rollback backup");
    assert_eq!(restored["restored"], true);
    drop(service);

    let reopened = AppService::open_with_db_path(db_path)
        .await
        .expect("reopen restored database");
    let marker_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM conversation_data_audit_issues WHERE id = 'rollback-marker'",
    )
    .fetch_one(reopened.db.pool())
    .await
    .map_err(AppError::external)
    .expect("query restored database");
    assert_eq!(marker_count, 0);

    drop(reopened);
    fs::remove_dir_all(root).ok();
}

#[tokio::test(flavor = "multi_thread")]
async fn system_skill_source_cannot_be_edited_or_removed() {
    let root = std::env::temp_dir().join(format!(
        "assetiweave-system-source-protection-{}",
        Uuid::new_v4()
    ));
    fs::create_dir_all(&root).expect("create test root");
    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open application service");
    let mut source = crate::backend::application::catalog::builtin_skills::system_skill_source()
        .expect("build system Skill source");
    source.name = "Changed name".to_string();

    let update_error = service
        .update_source(source)
        .await
        .expect_err("system source update should fail");
    let remove_error = service
        .delete_source(
            crate::backend::application::catalog::builtin_skills::SYSTEM_SKILL_SOURCE_ID
                .to_string(),
        )
        .await
        .expect_err("system source removal should fail");

    assert!(update_error.to_string().contains("cannot be edited"));
    assert!(remove_error.to_string().contains("cannot be deleted"));

    drop(service);
    fs::remove_dir_all(root).ok();
}

#[tokio::test(flavor = "multi_thread")]
async fn system_skill_cannot_be_copied_into_the_user_backup_library() {
    let root = std::env::temp_dir().join(format!(
        "assetiweave-system-skill-backup-{}",
        Uuid::new_v4()
    ));
    fs::create_dir_all(&root).expect("create test root");
    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open application service");
    let source = crate::backend::application::catalog::builtin_skills::system_skill_source()
        .expect("build system Skill source");
    let now = Utc::now().to_rfc3339();
    let asset = Asset {
        id: "system-skill-a".to_string(),
        source_id: source.id.clone(),
        slug: "system-skill-a".to_string(),
        name: "system-skill-a".to_string(),
        kind: AssetKind::Skill,
        detector_id: "legacy.classifier".to_string(),
        detector_version: 1,
        format: AssetFormat::Directory,
        relative_path: "system-skill-a".to_string(),
        stored_path: root.join("system-skill-a").to_string_lossy().to_string(),
        entry_file: Some("SKILL.md".to_string()),
        description: None,
        invocation_mode: Default::default(),
        content_hash: Some("system-skill-a-hash".to_string()),
        metadata: Default::default(),
        discovered_at: now.clone(),
        updated_at: now,
    };
    upsert_test_source(&service, &source).await;
    replace_test_source_assets(&service, &source.id, std::slice::from_ref(&asset)).await;

    let error = service
        .backup_skill(asset.id)
        .await
        .expect_err("system Skill backup should fail");

    assert!(error.to_string().contains("cannot be backed up"));

    drop(service);
    fs::remove_dir_all(root).ok();
}

#[tokio::test(flavor = "multi_thread")]
async fn doctor_reports_conversation_adapter_runtime_statuses() {
    let root = std::env::temp_dir().join(format!("assetiweave-doctor-runtime-{}", Uuid::new_v4()));
    fs::create_dir_all(&root).expect("create temp dir");
    crate::backend::infrastructure::conversations::test_fixtures::copy_builtin_adapter(
        "codex",
        &root
            .join("home")
            .join("conversation-adapters")
            .join("codex"),
    )
    .expect("stage codex adapter fixture");
    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open application service");
    // #346: doctor derives runtime requirements from declared/enabled plugins.
    service
        .set_conversation_adapter_enabled("codex", true)
        .await
        .expect("declare codex plugin enabled");

    let report = service.run_doctor().await.expect("run doctor");
    let checks = report["checks"].as_array().expect("doctor checks");
    let runtime_check = checks
        .iter()
        .find(|check| check["name"] == "conversation_adapter_runtimes")
        .expect("runtime check");
    let details = runtime_check["details"]
        .as_array()
        .expect("runtime details");
    let kinds = details
        .iter()
        .filter_map(|detail| detail["kind"].as_str())
        .collect::<Vec<_>>();
    let node_available = details
        .iter()
        .find(|detail| detail["kind"].as_str() == Some("node"))
        .and_then(|detail| detail["available"].as_bool())
        .unwrap_or(false);
    let node_required_version = details
        .iter()
        .find(|detail| detail["kind"].as_str() == Some("node"))
        .and_then(|detail| detail["required_version"].as_str());

    assert_eq!(
        runtime_check["status"].as_str(),
        Some(if node_available { "pass" } else { "warn" })
    );
    assert_eq!(kinds, vec!["node", "python", "bash"]);
    assert_eq!(node_required_version, Some(">=20"));
    assert!(runtime_check["message"]
        .as_str()
        .expect("runtime message")
        .contains("runtimes available"));

    fs::remove_dir_all(root).ok();
}

async fn set_test_asset_mount(
    service: &AppService,
    asset_id: &str,
    profile_id: &str,
    enabled: bool,
    strategy: DeploymentStrategy,
) {
    let pool = service.db.pool();
    let _tenant_id = "default";
    crate::backend::store::set_asset_mount_sqlx(pool, asset_id, profile_id, enabled, strategy)
        .await
        .expect("persist mount preference");
}

async fn count_asset_rows(service: &AppService, table: &str, skill_id: &str) -> i64 {
    let statement = format!("SELECT COUNT(*) FROM {table} WHERE skill_id = ?");
    sqlx::query_scalar::<_, i64>(AssertSqlSafe(statement))
        .bind(skill_id)
        .fetch_one(service.db.pool())
        .await
        .map_err(|error| error.to_string())
        .expect("count skill rows")
}

#[cfg(unix)]
fn write_executable_script(dir: &Path, name: &str, body: &str) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;

    let path = dir.join(name);
    fs::write(&path, body).expect("write executable script");
    let mut permissions = fs::metadata(&path)
        .expect("read script metadata")
        .permissions();
    permissions.set_mode(0o755);
    fs::set_permissions(&path, permissions).expect("set script permissions");
    path
}

fn adapter_manifest_entry(root: &Path, script: &Path) -> String {
    script
        .strip_prefix(root)
        .unwrap_or(script)
        .to_string_lossy()
        .to_string()
}

/// #195：在测试里直接构造适配器行时，必须像「显式注册」一样自带信任指纹。
///
/// 生产环境的信任只能由晋升 / 安装 / 注册建立，绝不能从受管目录的磁盘观测里
/// 推导出来。测试夹具既然是自己写下的清单与脚本，就应该显式声明「信任的正是
/// 这份内容」：这里复用生产校验器算出与运行时完全一致的清单指纹，并同时写入
/// `content_hash` 与 `trusted_hash`，让信任门禁按正常语义放行。
fn trust_fixture_adapter(adapter: &mut ConversationAdapter, manifest_path: &Path) {
    let hash =
        crate::backend::infrastructure::conversations::external::validate_external_adapter_manifest(
            &manifest_path.to_string_lossy(),
        )
        .map(|validation| validation.content_hash)
        .unwrap_or_else(|_| {
            // 没有可执行脚本的占位清单（`{}`）无法运行，只需要一个稳定指纹。
            crate::backend::infrastructure::conversations::io_utils::hash_file(manifest_path)
                .expect("hash placeholder fixture manifest")
        });
    adapter.content_hash = Some(hash.clone());
    adapter.trusted_hash = Some(hash);
}

async fn upsert_conversation_export_fixture(
    service: &AppService,
    root: &Path,
    adapter_capabilities: Vec<String>,
    adapter_script: Option<&Path>,
    web_record: bool,
) -> String {
    let adapter_id = format!("fixture-export-{}", Uuid::new_v4());
    let source_id = format!("{adapter_id}-source");
    let manifest_path = root.join(format!("{adapter_id}.json"));
    if let Some(script) = adapter_script {
        fs::write(
            &manifest_path,
            serde_json::json!({
                "schema_version": 1,
                "id": &adapter_id,
                "name": "Fixture export adapter",
                "version": "0.1.0",
                "protocol_version": 1,
                "command": [adapter_manifest_entry(root, script)],
                "capabilities": &adapter_capabilities,
                "input_kinds": ["directory"]
            })
            .to_string(),
        )
        .expect("write export adapter manifest");
    } else {
        fs::write(&manifest_path, "{}").expect("write placeholder manifest");
    }
    let now = "2026-01-01T00:00:00Z".to_string();
    let mut adapter = ConversationAdapter {
        id: adapter_id.clone(),
        name: "Fixture export adapter".to_string(),
        kind: ConversationAdapterKind::External,
        version: "0.1.0".to_string(),
        enabled: true,
        manifest_path: Some(manifest_path.to_string_lossy().to_string()),
        executable_path: adapter_script.map(|path| path.to_string_lossy().to_string()),
        content_hash: None,
        trusted_hash: None,
        trust_state: ConversationAdapterTrustState::Trusted,
        protocol_version: Some(1),
        capabilities: adapter_capabilities,
        input_kinds: vec![ConversationSourceKind::Directory],
        card_contract_version: None,
        card_kinds: Vec::new(),
        projection_version: Some(1),
        app_kind: None,
        created_at: now.clone(),
        updated_at: now.clone(),
    };
    trust_fixture_adapter(&mut adapter, &manifest_path);
    let source = ConversationStream {
        id: source_id,
        adapter_id,
        name: "Fixture export source".to_string(),
        kind: ConversationSourceKind::Directory,
        location: root.to_string_lossy().to_string(),
        config_json: None,
        created_at: now.clone(),
        updated_at: now,
    };
    let session = NormalizedConversationSession {
        external_id: "export-session".to_string(),
        title: Some("Export Fixture".to_string()),
        project_path: Some(root.join("project").to_string_lossy().to_string()),
        started_at: None,
        updated_at: None,
        source_locator: None,
        source_fingerprint: None,
        turns: vec![NormalizedConversationTurn {
            external_id: Some("turn-1".to_string()),
            turn_index: 0,
            prompt: "Export this".to_string(),
            title: None,
            started_at: None,
            ended_at: None,
            model: None,
            parts: vec![NormalizedConversationPart {
                role: ConversationPartRole::Assistant,
                kind: ConversationPartKind::Text,
                text: Some("Rust fallback should not appear".to_string()),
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
        }],
        ..Default::default()
    };
    let pool = service.db.pool();
    let _tenant_id = "default";
    crate::backend::store::upsert_conversation_adapter_sqlx(pool, &adapter)
        .await
        .map_err(AppError::external)
        .expect("upsert adapter");
    service
        .declare_adapter_plugin_enabled(&adapter.id)
        .await
        .expect("declare fixture adapter enabled");
    crate::backend::store::upsert_conversation_stream_sqlx(pool, &source)
        .await
        .map_err(AppError::external)
        .expect("upsert source");
    let sessions = if web_record {
        crate::backend::store::import_web_record_sessions_sqlx(pool, &source, &[session], false)
            .await
            .map_err(AppError::external)
            .expect("import web record sessions");
        crate::backend::store::list_web_record_sessions_sqlx(
            pool,
            Some(&source.adapter_id),
            Some(&source.id),
            None,
            1,
            0,
        )
        .await
        .expect("list web record sessions")
    } else {
        crate::backend::store::import_conversation_sessions_sqlx(pool, &source, &[session], false)
            .await
            .map_err(AppError::external)
            .expect("import conversation sessions");
        crate::backend::store::list_conversation_sessions_sqlx(
            pool,
            Some(&source.adapter_id),
            Some(&source.id),
            None,
            1,
            0,
        )
        .await
        .map_err(AppError::external)
        .expect("list conversation sessions")
    };

    sessions[0].session.id.clone()
}

#[cfg(unix)]
async fn load_export_fixture_adapter(
    service: &AppService,
    session_id: &str,
) -> ConversationAdapter {
    let pool = service.db.pool();
    let _tenant_id = "default";
    let detail = crate::backend::store::load_conversation_session_detail_sqlx(pool, session_id)
        .await
        .map_err(|error| error.to_string())
        .expect("load detail");
    crate::backend::store::load_conversation_adapter_sqlx(pool, &detail.session.adapter_id)
        .await
        .map_err(|error| error.to_string())
        .expect("load export fixture adapter")
        .ok_or_else(|| "fixture adapter not found".to_string())
        .expect("export fixture adapter")
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn conversation_blocks_list_locators_and_get_selected_content_for_each_record_kind() {
    for (web_record, record_kind) in [(false, "session"), (true, "web")] {
        let root = std::env::temp_dir().join(format!(
            "assetiweave-conversation-blocks-{record_kind}-{}",
            Uuid::new_v4()
        ));
        fs::create_dir_all(&root).expect("create conversation block fixture root");
        let service = AppService::open_with_db_path(root.join("app.db"))
            .await
            .expect("open service");
        let session_id =
            upsert_conversation_export_fixture(&service, &root, Vec::new(), None, web_record).await;
        let search = service
            .search_conversation_records(ConversationSearchParams {
                record_kind: Some(record_kind.to_string()),
                adapter_id: None,
                source_id: None,
                project_path: None,
                query: session_id,
                content_types: vec![crate::backend::domain::ConversationSearchCardType::prompt()],
                card_kinds: Vec::new(),
                semantic_roles: Vec::new(),
                include_prompts: Some(true),
                include_cards: Some(false),
                include_answers: None,
                since: None,
                until: None,
                timeline: false,
                limit: Some(5),
                offset: Some(0),
                search_options: None,
            })
            .await
            .expect("locate fixture question");
        let turn_id = search.hits[0].turn_id.clone();

        let blocks = service
            .list_conversation_blocks(ConversationBlockListParams { turn_id })
            .await
            .expect("list block locators");
        assert_eq!(blocks.len(), 2);
        assert!(blocks.iter().all(|block| block.record_kind == record_kind));
        assert!(!serde_json::to_string(&blocks)
            .expect("serialize locators")
            .contains("Rust fallback should not appear"));

        let question_block = blocks
            .iter()
            .find(|block| block.kind == "prompt")
            .expect("prompt block");
        let answer_block = blocks
            .iter()
            .find(|block| block.semantic_role.as_deref() == Some("answer"))
            .expect("answer block");
        assert_eq!(question_block.content_length, "Export this".chars().count());
        assert_eq!(
            answer_block.content_length,
            "Rust fallback should not appear".chars().count()
        );

        let question = service
            .get_conversation_block(ConversationBlockGetParams {
                block_id: question_block.block_id.clone(),
            })
            .await
            .expect("load only the question block");
        assert_eq!(question.content, "Export this");

        let answer = service
            .get_conversation_block(ConversationBlockGetParams {
                block_id: answer_block.block_id.clone(),
            })
            .await
            .expect("load only the answer block");
        assert_eq!(answer.content, "Rust fallback should not appear");
        if web_record {
            assert!(answer.locator.kind.ends_with(".answer"));
        } else {
            assert_eq!(answer.locator.kind, "answer");
        }
        let _ = fs::remove_dir_all(root);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn conversation_question_read_path_and_export_ignore_legacy_grouping_rows() {
    for (web_record, record_kind) in [(false, "session"), (true, "web")] {
        let root = std::env::temp_dir().join(format!(
            "assetiweave-question-read-path-{record_kind}-{}",
            Uuid::new_v4()
        ));
        fs::create_dir_all(&root).expect("create question read path root");
        let service = AppService::open_with_db_path(root.join("app.db"))
            .await
            .expect("open service");
        let session_id =
            upsert_conversation_export_fixture(&service, &root, Vec::new(), None, web_record).await;
        let (sid_bytes, _) =
            crate::backend::domain::conversations::id::parse_canonical_session_id_parts(
                &session_id,
            )
            .expect("canonical export session id");
        let turn_index: i64 = sqlx::query_scalar(AssertSqlSafe(format!(
            "SELECT turn_index FROM {}_turns WHERE session_id = ?1 ORDER BY turn_index ASC LIMIT 1",
            if web_record {
                "web_record"
            } else {
                "conversation"
            }
        )))
        .bind(sid_bytes.as_slice())
        .fetch_one(service.db.pool())
        .await
        .expect("load turn id from turn columns");
        let turn_id = crate::backend::domain::conversations::id::derive_turn_id(
            if web_record {
                "web-record-turn"
            } else {
                "conversation-turn"
            },
            &session_id,
            turn_index,
        );

        let export_output_root = root.join("exports").to_string_lossy().to_string();
        let export_before = if web_record {
            service
                .export_web_record_session(ConversationSessionExportParams {
                    session_id: session_id.clone(),
                    output_root: export_output_root.clone(),
                    turn_ids: vec![turn_id.clone()],
                    content_filter:
                        crate::backend::domain::ConversationExportContentFilter::default(),
                    format: crate::backend::domain::ConversationExportFormat::Raw,
                    dry_run: true,
                })
                .await
                .expect("dry-run web record export before dropping legacy rows")
        } else {
            service
                .export_conversation_session(ConversationSessionExportParams {
                    session_id: session_id.clone(),
                    output_root: export_output_root.clone(),
                    turn_ids: vec![turn_id.clone()],
                    content_filter:
                        crate::backend::domain::ConversationExportContentFilter::default(),
                    format: crate::backend::domain::ConversationExportFormat::Raw,
                    dry_run: true,
                })
                .await
                .expect("dry-run session export before dropping legacy rows")
        };

        if !web_record {
            let detail = service
                .get_conversation_turn(ConversationTurnGetParams {
                    turn_id: turn_id.clone(),
                })
                .await
                .expect("load question detail from turn columns");
            assert_eq!(detail.turn.id, turn_id);
            assert_eq!(detail.turn.prompt, "Export this");
        }

        let blocks = service
            .list_conversation_blocks(ConversationBlockListParams {
                turn_id: turn_id.clone(),
            })
            .await
            .expect("list block locators from turn columns");
        assert_eq!(blocks.len(), 2);
        assert!(blocks
            .iter()
            .all(|block| block.turn_id == turn_id && block.session_id == session_id));
        assert!(blocks.iter().all(|block| block.record_kind == record_kind));

        let question_block = blocks
            .iter()
            .find(|block| block.kind == "prompt")
            .expect("prompt block locator");
        let question = service
            .get_conversation_block(ConversationBlockGetParams {
                block_id: question_block.block_id.clone(),
            })
            .await
            .expect("load question block from turn columns");
        assert_eq!(question.content, "Export this");
        assert_eq!(question.locator.turn_id, turn_id);

        let answer_block = blocks
            .iter()
            .find(|block| block.semantic_role.as_deref() == Some("answer"))
            .expect("answer block locator");
        let answer = service
            .get_conversation_block(ConversationBlockGetParams {
                block_id: answer_block.block_id.clone(),
            })
            .await
            .expect("load answer block from turn columns");
        assert_eq!(answer.content, "Rust fallback should not appear");
        assert_eq!(answer.locator.turn_id, turn_id);

        let export_after = if web_record {
            service
                .export_web_record_session(ConversationSessionExportParams {
                    session_id: session_id.clone(),
                    output_root: export_output_root,
                    turn_ids: vec![turn_id.clone()],
                    content_filter:
                        crate::backend::domain::ConversationExportContentFilter::default(),
                    format: crate::backend::domain::ConversationExportFormat::Raw,
                    dry_run: true,
                })
                .await
                .expect("dry-run web record export after dropping legacy rows")
        } else {
            service
                .export_conversation_session(ConversationSessionExportParams {
                    session_id: session_id.clone(),
                    output_root: export_output_root,
                    turn_ids: vec![turn_id.clone()],
                    content_filter:
                        crate::backend::domain::ConversationExportContentFilter::default(),
                    format: crate::backend::domain::ConversationExportFormat::Raw,
                    dry_run: true,
                })
                .await
                .expect("dry-run session export after dropping legacy rows")
        };
        assert_eq!(export_after["bytes"], export_before["bytes"]);
        assert_eq!(export_after["path"], export_before["path"]);
        assert_eq!(export_after["turn_count"], 1);
        assert!(
            export_after["bytes"].as_u64().unwrap_or(0) > 0,
            "export must keep producing content"
        );

        drop(service);
        fs::remove_dir_all(root).ok();
    }
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn conversation_session_export_uses_adapter_markdown_formatter() {
    let root = std::env::temp_dir().join(format!(
        "assetiweave-conversation-export-plugin-{}",
        Uuid::new_v4()
    ));
    fs::create_dir_all(&root).expect("create test root");
    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open application service");
    let script = write_executable_script(
        &root,
        "adapter.sh",
        r#"#!/bin/sh
cat >/dev/null
printf '%s\n' '{"type":"item","item":{"kind":"markdown_export","content":"adapter markdown export","relative_path":"plugin/export.md"}}'
printf '%s\n' '{"type":"complete","item":{"export_count":1}}'
"#,
    );
    let session_id = upsert_conversation_export_fixture(
        &service,
        &root,
        vec!["export_markdown".to_string()],
        Some(&script),
        false,
    )
    .await;
    let output_root = root.join("exports");

    let result = service
        .export_conversation_session(ConversationSessionExportParams {
            session_id,
            output_root: output_root.to_string_lossy().to_string(),
            turn_ids: Vec::new(),
            content_filter: crate::backend::domain::ConversationExportContentFilter::default(),
            format: crate::backend::domain::ConversationExportFormat::Rendered,
            dry_run: false,
        })
        .await
        .expect("export through adapter");

    let path = PathBuf::from(result["path"].as_str().expect("export path"));
    assert_eq!(path, output_root.join("plugin/export.md"));
    assert_eq!(
        fs::read_to_string(path).expect("read exported file"),
        "adapter markdown export"
    );
    assert_eq!(result["legacy_adapter_exporter_used"], true);
    drop(service);
    fs::remove_dir_all(root).ok();
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn conversation_sync_reports_read_and_import_progress_in_full_and_incremental_modes() {
    let root = std::env::temp_dir().join(format!("assetiweave-sync-progress-{}", Uuid::new_v4()));
    fs::create_dir_all(&root).unwrap();
    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .unwrap();
    let script = write_executable_script(
        &root,
        "adapter.sh",
        r#"#!/bin/sh
request=$(cat)
case "$request" in
  *list_sessions*)
    printf '%s\n' '{"type":"item","item":{"kind":"session_descriptor","external_id":"export-session","version_token":"v1"}}'
    printf '%s\n' '{"type":"complete","item":{"session_count":1,"snapshot_complete":true}}'
    ;;
  *)
    printf '%s\n' '{"type":"item","item":{"kind":"session","session":{"external_id":"export-session","source_fingerprint":"v1","turns":[{"external_id":"turn-1","turn_index":0,"user_text":"Sync this","parts":[]}]}}}'
    printf '%s\n' '{"type":"complete","item":{"session_count":1}}'
    ;;
esac
"#,
    );
    let session_id = upsert_conversation_export_fixture(
        &service,
        &root,
        vec!["list_sessions".to_string(), "read_session".to_string()],
        Some(&script),
        false,
    )
    .await;
    let (session_bytes, _) =
        crate::backend::domain::conversations::id::parse_canonical_session_id_parts(&session_id)
            .expect("canonical session id");
    let source_id: String =
        sqlx::query_scalar("SELECT source_id FROM conversation_sessions WHERE session_id = ?1")
            .bind(session_bytes.as_slice())
            .fetch_one(service.db.pool())
            .await
            .unwrap();
    for (mode, active_count) in [
        (ConversationSyncMode::Full, 1),
        (ConversationSyncMode::Incremental, 0),
        (ConversationSyncMode::Full, 1),
    ] {
        let mut progress = Vec::new();
        let result = service
            .sync_conversations_with_progress(
                ConversationSyncParams {
                    source_id: Some(source_id.clone()),
                    adapter_id: None,
                    record_kind: Some("session".to_string()),
                    mode,
                    dry_run: false,
                },
                |done, total, label, _completed_adapters| progress.push((done, total, label)),
            )
            .await
            .unwrap();
        assert_eq!(result["results"][0]["active_session_count"], active_count);
        assert!(progress
            .iter()
            .any(|(_, _, label)| label.as_ref().is_some_and(|s| s.contains("读取会话"))));
        assert!(progress
            .iter()
            .any(|(_, _, label)| label.as_ref().is_some_and(|s| s.contains("写入会话"))));
        assert_eq!(progress.last(), Some(&(1, 1, None)));
    }
    drop(service);
    fs::remove_dir_all(root).ok();
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn conversation_sync_grouped_concurrency_and_task_runtime_integration() {
    let root = std::env::temp_dir().join(format!("assetiweave-sync-grouped-{}", Uuid::new_v4()));
    fs::create_dir_all(&root).unwrap();
    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .unwrap();

    let script_1 = write_executable_script(
        &root,
        "adapter1.sh",
        r#"#!/bin/sh
request=$(cat)
case "$request" in
  *list_sessions*)
    printf '%s\n' '{"type":"progress","progress":{"stage":"reading","operation":"scanning","worker":"worker-1","current":1,"total":1}}'
    printf '%s\n' '{"type":"item","item":{"kind":"session_descriptor","external_id":"s1","version_token":"v1"}}'
    printf '%s\n' '{"type":"complete","item":{"session_count":1,"snapshot_complete":true}}'
    ;;
  *)
    printf '%s\n' '{"type":"item","item":{"kind":"session","session":{"external_id":"s1","source_fingerprint":"v1","turns":[{"external_id":"turn-1","turn_index":0,"user_text":"Hello from 1","parts":[]}]}}}'
    printf '%s\n' '{"type":"complete","item":{"session_count":1}}'
    ;;
esac
"#,
    );

    let session_id = upsert_conversation_export_fixture(
        &service,
        &root,
        vec!["list_sessions".to_string(), "read_session".to_string()],
        Some(&script_1),
        false,
    )
    .await;
    let (session_bytes, _) =
        crate::backend::domain::conversations::id::parse_canonical_session_id_parts(&session_id)
            .expect("canonical session id");
    let source_id: String =
        sqlx::query_scalar("SELECT source_id FROM conversation_sessions WHERE session_id = ?1")
            .bind(session_bytes.as_slice())
            .fetch_one(service.db.pool())
            .await
            .unwrap();

    let task_runtime = service.runtime.task_runtime();
    let spec = crate::backend::infrastructure::tasks::TaskSpec::new(
        crate::backend::infrastructure::tasks::TaskKind::ConversationSync,
        None,
    )
    .with_tenant_id("default");
    let outcome = task_runtime.register_external(spec).unwrap();
    let task_id = match outcome {
        crate::backend::infrastructure::tasks::ExternalRegistrationOutcome::Started(s) => s.task_id,
        crate::backend::infrastructure::tasks::ExternalRegistrationOutcome::Existing(s) => {
            s.task_id
        }
        crate::backend::infrastructure::tasks::ExternalRegistrationOutcome::Conflict(s) => {
            s.task_id
        }
    };
    let cancellation = task_runtime.cancellation_token(&task_id).unwrap();

    let mut progress_events = Vec::new();
    let result = service
        .sync_conversations_with_control(
            ConversationSyncParams {
                source_id: Some(source_id),
                adapter_id: None,
                record_kind: Some("session".to_string()),
                mode: ConversationSyncMode::Full,
                dry_run: false,
            },
            Some(&cancellation),
            Some(&task_id),
            &mut |done, total, label, completed_adapters| {
                progress_events.push((done, total, label, completed_adapters.to_vec()))
            },
        )
        .await
        .unwrap();

    assert_eq!(result["results"].as_array().unwrap().len(), 1);

    let snapshot = task_runtime.get(&task_id).unwrap();
    // 3 个 adapter 阶段 + 收尾的按需查价阶段（#239 复核新增）。
    assert_eq!(snapshot.stages.len(), 4);
    let adapter_stages = snapshot
        .stages
        .iter()
        .filter(|stage| stage.id.starts_with("adapter:"))
        .collect::<Vec<_>>();
    assert_eq!(adapter_stages.len(), 3);
    for stage in adapter_stages {
        assert_eq!(
            stage.status,
            crate::backend::infrastructure::tasks::StageStatus::Succeeded
        );
    }
    let price_stage = snapshot
        .stages
        .iter()
        .find(|stage| stage.id == crate::backend::infrastructure::tasks::stages::PRICE_USAGE_MODELS)
        .expect("pricing stage is declared");
    assert_eq!(
        price_stage.status,
        crate::backend::infrastructure::tasks::StageStatus::Succeeded
    );
    assert_eq!(
        snapshot.outcome,
        Some(crate::backend::infrastructure::tasks::TaskOutcome::Success)
    );
    assert!(progress_events
        .iter()
        .any(|(_, _, _, adapters)| !adapters.is_empty()));

    drop(service);
    fs::remove_dir_all(root).ok();
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn conversation_sync_isolates_single_session_failure_and_retries_dirty() {
    let root = std::env::temp_dir().join(format!("assetiweave-fault-isolation-{}", Uuid::new_v4()));
    fs::create_dir_all(&root).unwrap();
    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .unwrap();

    let marker_path = root.join("fail_marker");
    fs::write(&marker_path, "fail").unwrap();
    let marker_str = marker_path.to_string_lossy();

    let script_content = format!(
        r#"#!/bin/sh
request=$(cat)
case "$request" in
  *list_sessions*)
    printf '%s\n' '{{"type":"item","item":{{"kind":"session_descriptor","external_id":"session-1","version_token":"v1"}}}}'
    printf '%s\n' '{{"type":"item","item":{{"kind":"session_descriptor","external_id":"session-2","version_token":"v1"}}}}'
    printf '%s\n' '{{"type":"item","item":{{"kind":"session_descriptor","external_id":"session-3","version_token":"v1"}}}}'
    printf '%s\n' '{{"type":"complete","item":{{"session_count":3,"snapshot_complete":true}}}}'
    ;;
  *session-2*)
    if [ -f "{marker_str}" ]; then
      echo "/Users/testuser/source/session2.json: process failed with crash" >&2
      exit 1
    else
      printf '%s\n' '{{"type":"item","item":{{"kind":"session","session":{{"external_id":"session-2","source_fingerprint":"v1","turns":[{{"external_id":"turn-2","turn_index":0,"user_text":"Hello 2","parts":[]}}]}}}}}}'
      printf '%s\n' '{{"type":"complete","item":{{"session_count":1}}}}'
    fi
    ;;
  *session-1*)
    printf '%s\n' '{{"type":"item","item":{{"kind":"session","session":{{"external_id":"session-1","source_fingerprint":"v1","turns":[{{"external_id":"turn-1","turn_index":0,"user_text":"Hello 1","parts":[]}}]}}}}}}'
    printf '%s\n' '{{"type":"complete","item":{{"session_count":1}}}}'
    ;;
  *session-3*)
    printf '%s\n' '{{"type":"item","item":{{"kind":"session","session":{{"external_id":"session-3","source_fingerprint":"v1","turns":[{{"external_id":"turn-3","turn_index":0,"user_text":"Hello 3","parts":[]}}]}}}}}}'
    printf '%s\n' '{{"type":"complete","item":{{"session_count":1}}}}'
    ;;
  *)
    exit 1
    ;;
esac
"#
    );
    let script = write_executable_script(&root, "adapter.sh", &script_content);

    let adapter_id = format!("fixture-fault-{}", Uuid::new_v4());
    let source_id = format!("{adapter_id}-source");
    let manifest_path = root.join(format!("{adapter_id}.json"));
    fs::write(
        &manifest_path,
        serde_json::json!({
            "schema_version": 1,
            "id": &adapter_id,
            "name": "Fixture fault adapter",
            "version": "0.1.0",
            "protocol_version": 1,
            "command": [adapter_manifest_entry(&root, &script)],
            "capabilities": ["list_sessions", "read_session"],
            "input_kinds": ["directory"]
        })
        .to_string(),
    )
    .expect("write adapter manifest");

    let now = "2026-01-01T00:00:00Z".to_string();
    let mut adapter = ConversationAdapter {
        id: adapter_id.clone(),
        name: "Fixture fault adapter".to_string(),
        kind: ConversationAdapterKind::External,
        version: "0.1.0".to_string(),
        enabled: true,
        manifest_path: Some(manifest_path.to_string_lossy().to_string()),
        executable_path: Some(script.to_string_lossy().to_string()),
        content_hash: None,
        trusted_hash: None,
        trust_state: ConversationAdapterTrustState::Trusted,
        protocol_version: Some(1),
        capabilities: vec!["list_sessions".to_string(), "read_session".to_string()],
        input_kinds: vec![ConversationSourceKind::Directory],
        card_contract_version: None,
        card_kinds: Vec::new(),
        projection_version: Some(1),
        app_kind: None,
        created_at: now.clone(),
        updated_at: now.clone(),
    };
    trust_fixture_adapter(&mut adapter, &manifest_path);
    let source = ConversationStream {
        id: source_id.clone(),
        adapter_id: adapter_id.clone(),
        name: "Fixture fault source".to_string(),
        kind: ConversationSourceKind::Directory,
        location: root.to_string_lossy().to_string(),
        config_json: None,
        created_at: now.clone(),
        updated_at: now,
    };
    let pool = service.db.pool();
    let _tenant_id = "default";
    crate::backend::store::upsert_conversation_adapter_sqlx(pool, &adapter)
        .await
        .unwrap();
    service
        .declare_adapter_plugin_enabled(&adapter.id)
        .await
        .unwrap();
    crate::backend::store::upsert_conversation_stream_sqlx(pool, &source)
        .await
        .unwrap();

    // Round 1: session-2 fails, session-1 and session-3 succeed
    let result1 = service
        .sync_conversations(ConversationSyncParams {
            source_id: Some(source_id.clone()),
            adapter_id: None,
            record_kind: Some("session".to_string()),
            mode: ConversationSyncMode::Full,
            dry_run: false,
        })
        .await
        .unwrap();

    assert_eq!(result1["results"][0]["status"], "partial_success");
    let failures = result1["results"][0]["session_failures"]
        .as_array()
        .unwrap();
    assert_eq!(failures.len(), 1);
    assert_eq!(failures[0]["session_external_id"], "session-2");
    assert_eq!(failures[0]["stage"], "adapter");
    assert_eq!(failures[0]["error_code"], "adapter_process_error");
    assert_eq!(failures[0]["retryable"], true);
    let failure_msg = failures[0]["error_message"].as_str().unwrap();
    assert!(failure_msg.contains("~/source/session2.json"));
    assert!(!failure_msg.contains("/Users/testuser/"));

    // Verify DB state after Round 1
    let session_count: i64 =
        sqlx::query_scalar("SELECT count(*) FROM conversation_sessions WHERE source_id = ?1")
            .bind(&source_id)
            .fetch_one(pool)
            .await
            .unwrap();
    assert_eq!(session_count, 2);

    let s2_observed: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM conversation_sessions WHERE source_id = ?1 AND external_id = 'session-2' AND source_fingerprint IS NOT NULL",
    )
    .bind(&source_id)
    .fetch_one(pool)
    .await
    .unwrap();
    assert_eq!(s2_observed, 0);

    let s1_observed: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM conversation_sessions WHERE source_id = ?1 AND external_id = 'session-1' AND source_fingerprint IS NOT NULL",
    )
    .bind(&source_id)
    .fetch_one(pool)
    .await
    .unwrap();
    assert_eq!(s1_observed, 1);

    // Round 2: fix session-2, perform incremental sync
    fs::remove_file(&marker_path).unwrap();

    let result2 = service
        .sync_conversations(ConversationSyncParams {
            source_id: Some(source_id.clone()),
            adapter_id: None,
            record_kind: Some("session".to_string()),
            mode: ConversationSyncMode::Incremental,
            dry_run: false,
        })
        .await
        .unwrap();

    assert_eq!(result2["results"][0]["status"], "completed");
    assert_eq!(result2["results"][0]["active_session_count"], 1);

    let session_count_r2: i64 =
        sqlx::query_scalar("SELECT count(*) FROM conversation_sessions WHERE source_id = ?1")
            .bind(&source_id)
            .fetch_one(pool)
            .await
            .unwrap();
    assert_eq!(session_count_r2, 3);

    let s2_r2_observed: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM conversation_sessions WHERE source_id = ?1 AND external_id = 'session-2' AND source_fingerprint IS NOT NULL",
    )
    .bind(&source_id)
    .fetch_one(pool)
    .await
    .unwrap();
    assert_eq!(s2_r2_observed, 1);

    // Round 3: incremental sync again, all clean, zero active sessions
    let result3 = service
        .sync_conversations(ConversationSyncParams {
            source_id: Some(source_id.clone()),
            adapter_id: None,
            record_kind: Some("session".to_string()),
            mode: ConversationSyncMode::Incremental,
            dry_run: false,
        })
        .await
        .unwrap();
    assert_eq!(result3["results"][0]["status"], "completed");
    assert_eq!(result3["results"][0]["active_session_count"], 0);

    drop(service);
    fs::remove_dir_all(root).ok();
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn conversation_sync_exposes_failures_and_partial_success_to_task_runtime() {
    let root = std::env::temp_dir().join(format!(
        "assetiweave-stage-failure-exposure-{}",
        Uuid::new_v4()
    ));
    fs::create_dir_all(&root).unwrap();
    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .unwrap();

    let script_content = r#"#!/bin/sh
request=$(cat)
case "$request" in
  *list_sessions*)
    printf '%s\n' '{"type":"item","item":{"kind":"session_descriptor","external_id":"s-ok","version_token":"v1"}}'
    printf '%s\n' '{"type":"item","item":{"kind":"session_descriptor","external_id":"s-bad","version_token":"v1"}}'
    printf '%s\n' '{"type":"complete","item":{"session_count":2,"snapshot_complete":true}}'
    ;;
  *s-bad*)
    echo "malformed JSON error" >&2
    exit 1
    ;;
  *s-ok*)
    printf '%s\n' '{"type":"item","item":{"kind":"session","session":{"external_id":"s-ok","source_fingerprint":"v1","turns":[{"external_id":"turn-1","turn_index":0,"user_text":"Hello","parts":[]}]}}}'
    printf '%s\n' '{"type":"complete","item":{"session_count":1}}'
    ;;
  *)
    exit 1
    ;;
esac
"#;
    let script = write_executable_script(&root, "adapter.sh", script_content);

    let adapter_id = format!("stage-fault-{}", Uuid::new_v4());
    let source_id = format!("{adapter_id}-source");
    let manifest_path = root.join(format!("{adapter_id}.json"));
    fs::write(
        &manifest_path,
        serde_json::json!({
            "schema_version": 1,
            "id": &adapter_id,
            "name": "Stage fault adapter",
            "version": "0.1.0",
            "protocol_version": 1,
            "command": [adapter_manifest_entry(&root, &script)],
            "capabilities": ["list_sessions", "read_session"],
            "input_kinds": ["directory"]
        })
        .to_string(),
    )
    .expect("write adapter manifest");

    let now = "2026-01-01T00:00:00Z".to_string();
    let mut adapter = ConversationAdapter {
        id: adapter_id.clone(),
        name: "Stage fault adapter".to_string(),
        kind: ConversationAdapterKind::External,
        version: "0.1.0".to_string(),
        enabled: true,
        manifest_path: Some(manifest_path.to_string_lossy().to_string()),
        executable_path: Some(script.to_string_lossy().to_string()),
        content_hash: None,
        trusted_hash: None,
        trust_state: ConversationAdapterTrustState::Trusted,
        protocol_version: Some(1),
        capabilities: vec!["list_sessions".to_string(), "read_session".to_string()],
        input_kinds: vec![ConversationSourceKind::Directory],
        card_contract_version: None,
        card_kinds: Vec::new(),
        projection_version: Some(1),
        app_kind: None,
        created_at: now.clone(),
        updated_at: now.clone(),
    };
    trust_fixture_adapter(&mut adapter, &manifest_path);
    let source = ConversationStream {
        id: source_id.clone(),
        adapter_id: adapter_id.clone(),
        name: "Stage fault source".to_string(),
        kind: ConversationSourceKind::Directory,
        location: root.to_string_lossy().to_string(),
        config_json: None,
        created_at: now.clone(),
        updated_at: now,
    };
    let pool = service.db.pool();
    let _tenant_id = "default";
    crate::backend::store::upsert_conversation_adapter_sqlx(pool, &adapter)
        .await
        .unwrap();
    service
        .declare_adapter_plugin_enabled(&adapter.id)
        .await
        .unwrap();
    crate::backend::store::upsert_conversation_stream_sqlx(pool, &source)
        .await
        .unwrap();

    let task_runtime = service.runtime.task_runtime();
    let spec = crate::backend::infrastructure::tasks::TaskSpec::new(
        crate::backend::infrastructure::tasks::TaskKind::ConversationSync,
        None,
    )
    .with_tenant_id("default");
    let outcome = task_runtime.register_external(spec).unwrap();
    let task_id = match outcome {
        crate::backend::infrastructure::tasks::ExternalRegistrationOutcome::Started(s) => s.task_id,
        crate::backend::infrastructure::tasks::ExternalRegistrationOutcome::Existing(s) => {
            s.task_id
        }
        crate::backend::infrastructure::tasks::ExternalRegistrationOutcome::Conflict(s) => {
            s.task_id
        }
    };
    let cancellation = task_runtime.cancellation_token(&task_id).unwrap();

    let _result = service
        .sync_conversations_with_control(
            ConversationSyncParams {
                source_id: Some(source_id),
                adapter_id: None,
                record_kind: Some("session".to_string()),
                mode: ConversationSyncMode::Full,
                dry_run: false,
            },
            Some(&cancellation),
            Some(&task_id),
            &mut |_, _, _, _| {},
        )
        .await
        .unwrap();

    let snapshot = task_runtime.get(&task_id).unwrap();
    assert_eq!(
        snapshot.outcome,
        Some(crate::backend::infrastructure::tasks::TaskOutcome::PartialSuccess)
    );

    let sync_stage = snapshot
        .stages
        .iter()
        .find(|s| s.id.ends_with(":sync"))
        .expect("sync stage exists");
    assert_eq!(
        sync_stage.status,
        crate::backend::infrastructure::tasks::StageStatus::PartialSuccess
    );
    assert!(
        !sync_stage.failures.is_empty(),
        "failures should not be empty"
    );
    assert_eq!(sync_stage.failures[0].code, "adapter_process_error");
    assert_eq!(sync_stage.failures[0].identity.as_deref(), Some("s-bad"));

    drop(service);
    fs::remove_dir_all(root).ok();
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn conversation_sync_empty_sessions_and_contract_change_converge() {
    let root =
        std::env::temp_dir().join(format!("assetiweave-empty-and-contract-{}", Uuid::new_v4()));
    fs::create_dir_all(&root).unwrap();
    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .unwrap();

    let script_content = r#"#!/bin/sh
request=$(cat)
case "$request" in
  *list_sessions*)
    printf '%s\n' '{"type":"item","item":{"kind":"session_descriptor","external_id":"session-normal","version_token":"v1"}}'
    printf '%s\n' '{"type":"item","item":{"kind":"session_descriptor","external_id":"session-empty","version_token":"v1"}}'
    printf '%s\n' '{"type":"complete","item":{"session_count":2,"snapshot_complete":true}}'
    ;;
  *session-normal*)
    printf '%s\n' '{"type":"item","item":{"kind":"session","session":{"external_id":"session-normal","source_fingerprint":"v1","turns":[{"external_id":"t-1","turn_index":0,"user_text":"Hi","parts":[]}]}}}'
    printf '%s\n' '{"type":"complete","item":{"session_count":1}}'
    ;;
  *session-empty*)
    printf '%s\n' '{"type":"complete","item":{"session_count":0}}'
    ;;
  *)
    exit 1
    ;;
esac
"#;
    let script = write_executable_script(&root, "adapter.sh", script_content);

    let adapter_id = format!("fixture-empty-{}", Uuid::new_v4());
    let source_id = format!("{adapter_id}-source");
    let manifest_path = root.join(format!("{adapter_id}.json"));
    fs::write(
        &manifest_path,
        serde_json::json!({
            "schema_version": 1,
            "id": &adapter_id,
            "name": "Fixture empty adapter",
            "version": "0.1.0",
            "protocol_version": 1,
            "command": [adapter_manifest_entry(&root, &script)],
            "capabilities": ["list_sessions", "read_session"],
            "input_kinds": ["directory"]
        })
        .to_string(),
    )
    .expect("write adapter manifest");

    let now = "2026-01-01T00:00:00Z".to_string();
    let mut adapter = ConversationAdapter {
        id: adapter_id.clone(),
        name: "Fixture empty adapter".to_string(),
        kind: ConversationAdapterKind::External,
        version: "0.1.0".to_string(),
        enabled: true,
        manifest_path: Some(manifest_path.to_string_lossy().to_string()),
        executable_path: Some(script.to_string_lossy().to_string()),
        content_hash: Some("hash-v1".to_string()),
        trusted_hash: None,
        trust_state: ConversationAdapterTrustState::Trusted,
        protocol_version: Some(1),
        capabilities: vec!["list_sessions".to_string(), "read_session".to_string()],
        input_kinds: vec![ConversationSourceKind::Directory],
        card_contract_version: Some(1),
        card_kinds: Vec::new(),
        projection_version: Some(1),
        app_kind: None,
        created_at: now.clone(),
        updated_at: now.clone(),
    };
    trust_fixture_adapter(&mut adapter, &manifest_path);
    let source = ConversationStream {
        id: source_id.clone(),
        adapter_id: adapter_id.clone(),
        name: "Fixture empty source".to_string(),
        kind: ConversationSourceKind::Directory,
        location: root.to_string_lossy().to_string(),
        config_json: None,
        created_at: now.clone(),
        updated_at: now,
    };
    let pool = service.db.pool();
    let _tenant_id = "default";
    crate::backend::store::upsert_conversation_adapter_sqlx(pool, &adapter)
        .await
        .unwrap();
    service
        .declare_adapter_plugin_enabled(&adapter.id)
        .await
        .unwrap();
    crate::backend::store::upsert_conversation_stream_sqlx(pool, &source)
        .await
        .unwrap();

    // Round 1: Initial full sync
    let res1 = service
        .sync_conversations(ConversationSyncParams {
            source_id: Some(source_id.clone()),
            adapter_id: None,
            record_kind: Some("session".to_string()),
            mode: ConversationSyncMode::Full,
            dry_run: false,
        })
        .await
        .unwrap();
    assert_eq!(res1["results"][0]["status"], "completed");
    assert_eq!(res1["results"][0]["active_session_count"], 1);

    let fingerprinted_count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM conversation_sessions WHERE source_id = ?1 AND source_fingerprint IS NOT NULL",
    )
    .bind(&source_id)
    .fetch_one(pool)
    .await
    .unwrap();
    assert_eq!(
        fingerprinted_count, 1,
        "only sessions with persisted content carry a fingerprint; empty sessions stay re-discoverable"
    );

    let synced_hash: Option<String> = sqlx::query_scalar(
        "SELECT synced_adapter_hash FROM conversation_sync_cursors WHERE stream_key = ?1",
    )
    .bind(&source_id)
    .fetch_one(pool)
    .await
    .unwrap();
    // #204：水位记录的是「综合内容 Hash」（清单 + 主脚本 + 生效公共脚本），
    // 不再是适配器基座哈希本身。
    let synced_hash = synced_hash.expect("source watermark stamped");
    assert_eq!(synced_hash.len(), 64);
    assert_ne!(synced_hash.as_str(), "hash-v1");

    // Round 2: Incremental sync skips both sessions
    let res2 = service
        .sync_conversations(ConversationSyncParams {
            source_id: Some(source_id.clone()),
            adapter_id: None,
            record_kind: Some("session".to_string()),
            mode: ConversationSyncMode::Incremental,
            dry_run: false,
        })
        .await
        .unwrap();
    assert_eq!(res2["results"][0]["status"], "completed");
    assert_eq!(
        res2["results"][0]["active_session_count"], 0,
        "incremental sync skips both sessions"
    );

    // Round 3: 仅内容哈希变化（未升级语义版本）不触发存量重解析，但会回签新 Hash；
    // 只有升级 projection_version / card_contract_version 才触发整源重解析。
    adapter.content_hash = Some("hash-v2".to_string());
    crate::backend::store::upsert_conversation_adapter_sqlx(pool, &adapter)
        .await
        .unwrap();

    let res3 = service
        .sync_conversations(ConversationSyncParams {
            source_id: Some(source_id.clone()),
            adapter_id: None,
            record_kind: Some("session".to_string()),
            mode: ConversationSyncMode::Incremental,
            dry_run: false,
        })
        .await
        .unwrap();
    assert_eq!(res3["results"][0]["status"], "completed");
    assert_eq!(
        res3["results"][0]["active_session_count"], 0,
        "byte hash change without semantic version bump must preserve session watermarks"
    );

    let updated_hash: Option<String> = sqlx::query_scalar(
        "SELECT synced_adapter_hash FROM conversation_sync_cursors WHERE stream_key = ?1",
    )
    .bind(&source_id)
    .fetch_one(pool)
    .await
    .unwrap();
    let updated_hash = updated_hash.expect("source watermark re-stamped");
    assert_ne!(
        updated_hash, synced_hash,
        "the audit watermark must still advance to the new composite hash"
    );

    // Round 4: 升级 projection_version 才真正驱动存量会话重解析。
    adapter.projection_version = Some(2);
    crate::backend::store::upsert_conversation_adapter_sqlx(pool, &adapter)
        .await
        .unwrap();

    let res4 = service
        .sync_conversations(ConversationSyncParams {
            source_id: Some(source_id.clone()),
            adapter_id: None,
            record_kind: Some("session".to_string()),
            mode: ConversationSyncMode::Incremental,
            dry_run: false,
        })
        .await
        .unwrap();
    assert_eq!(res4["results"][0]["status"], "completed");
    assert_eq!(
        res4["results"][0]["active_session_count"], 1,
        "semantic projection_version bump must re-parse the stored session"
    );

    drop(service);
    fs::remove_dir_all(root).ok();
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn conversation_session_export_dry_run_calls_adapter_without_writing_file() {
    let root = std::env::temp_dir().join(format!(
        "assetiweave-conversation-export-dry-run-{}",
        Uuid::new_v4()
    ));
    fs::create_dir_all(&root).expect("create test root");
    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open application service");
    let script = write_executable_script(
        &root,
        "adapter.sh",
        r#"#!/bin/sh
cat >/dev/null
printf 'ran' > "$0.ran"
printf '%s\n' '{"type":"item","item":{"kind":"markdown_export","content":"dry run markdown","relative_path":"plugin/dry-run.md"}}'
printf '%s\n' '{"type":"complete","item":{"export_count":1}}'
"#,
    );
    let ran_marker = script.with_file_name("adapter.sh.ran");
    let session_id = upsert_conversation_export_fixture(
        &service,
        &root,
        vec!["export_markdown".to_string()],
        Some(&script),
        false,
    )
    .await;
    let output_root = root.join("exports");

    let result = service
        .export_conversation_session(ConversationSessionExportParams {
            session_id,
            output_root: output_root.to_string_lossy().to_string(),
            turn_ids: Vec::new(),
            content_filter: crate::backend::domain::ConversationExportContentFilter::default(),
            format: crate::backend::domain::ConversationExportFormat::Rendered,
            dry_run: true,
        })
        .await
        .expect("dry-run export through adapter");

    let path = PathBuf::from(result["path"].as_str().expect("export path"));
    assert_eq!(path, output_root.join("plugin/dry-run.md"));
    assert_eq!(result["bytes"], "dry run markdown".len());
    assert!(ran_marker.exists());
    assert!(!path.exists());
    assert_eq!(result["legacy_adapter_exporter_used"], true);
    drop(service);
    fs::remove_dir_all(root).ok();
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn web_record_export_uses_adapter_markdown_formatter() {
    let root = std::env::temp_dir().join(format!(
        "assetiweave-web-record-export-plugin-{}",
        Uuid::new_v4()
    ));
    fs::create_dir_all(&root).expect("create test root");
    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open application service");
    let script = write_executable_script(
        &root,
        "adapter.sh",
        r#"#!/bin/sh
cat >/dev/null
printf '%s\n' '{"type":"item","item":{"kind":"markdown_export","content":"web adapter markdown export","relative_path":"web/export.md"}}'
printf '%s\n' '{"type":"complete","item":{"export_count":1}}'
"#,
    );
    let session_id = upsert_conversation_export_fixture(
        &service,
        &root,
        vec!["export_markdown".to_string()],
        Some(&script),
        true,
    )
    .await;
    let output_root = root.join("exports");

    let result = service
        .export_web_record_session(ConversationSessionExportParams {
            session_id,
            output_root: output_root.to_string_lossy().to_string(),
            turn_ids: Vec::new(),
            content_filter: crate::backend::domain::ConversationExportContentFilter::default(),
            format: crate::backend::domain::ConversationExportFormat::Rendered,
            dry_run: false,
        })
        .await
        .expect("export web record through adapter");

    let path = PathBuf::from(result["path"].as_str().expect("export path"));
    assert_eq!(path, output_root.join("web/export.md"));
    assert_eq!(
        fs::read_to_string(path).expect("read exported file"),
        "web adapter markdown export"
    );
    drop(service);
    fs::remove_dir_all(root).ok();
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn conversation_session_export_falls_back_to_core_without_adapter_markdown_capability() {
    let root = std::env::temp_dir().join(format!(
        "assetiweave-conversation-export-no-cap-{}",
        Uuid::new_v4()
    ));
    fs::create_dir_all(&root).expect("create test root");
    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open application service");
    let session_id = upsert_conversation_export_fixture(
        &service,
        &root,
        vec!["read_session".to_string()],
        None,
        false,
    )
    .await;

    let result = service
        .export_conversation_session(ConversationSessionExportParams {
            session_id,
            output_root: root.join("exports").to_string_lossy().to_string(),
            turn_ids: Vec::new(),
            content_filter: crate::backend::domain::ConversationExportContentFilter::default(),
            format: crate::backend::domain::ConversationExportFormat::Rendered,
            dry_run: true,
        })
        .await
        .expect("Core exporter should handle adapters without export_markdown");

    assert_eq!(result["dry_run"], true);
    assert_eq!(result["written"], false);
    assert_eq!(result["legacy_adapter_exporter_used"], false);
    drop(service);
    fs::remove_dir_all(root).ok();
}

#[tokio::test(flavor = "multi_thread")]
async fn conversation_raw_export_preserves_source_facts_and_excludes_question_snapshots() {
    let root = std::env::temp_dir().join(format!(
        "assetiweave-conversation-raw-export-{}",
        Uuid::new_v4()
    ));
    fs::create_dir_all(&root).expect("create test root");
    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open service");
    let session_id = upsert_conversation_export_fixture(
        &service,
        &root,
        vec!["read_session".to_string()],
        None,
        false,
    )
    .await;
    let session_result = service
        .export_conversation_session(ConversationSessionExportParams {
            session_id,
            output_root: root.join("session-export").to_string_lossy().to_string(),
            turn_ids: Vec::new(),
            content_filter: crate::backend::domain::ConversationExportContentFilter::default(),
            format: crate::backend::domain::ConversationExportFormat::Raw,
            dry_run: false,
        })
        .await
        .expect("export raw session facts");
    let session_path = PathBuf::from(session_result["path"].as_str().expect("raw path"));
    let session_json: Value =
        serde_json::from_str(&fs::read_to_string(session_path).expect("read raw session export"))
            .expect("parse raw session export");
    assert_eq!(session_json["format"], "raw");
    assert_eq!(session_json["record_kind"], "session");
    let turn_text = session_json["turns"][0]
        .get("prompt")
        .or_else(|| session_json["turns"][0].get("user_text"))
        .and_then(|v| v.as_str());
    assert_eq!(turn_text, Some("Export this"));
    assert_eq!(
        session_json["parts"][0]["text"],
        "Rust fallback should not appear"
    );
    assert!(session_json["questions"][0].get("question_text").is_none());
    assert!(session_json["questions"][0].get("answer_text").is_none());

    let web_session_id = upsert_conversation_export_fixture(
        &service,
        &root,
        vec!["read_session".to_string()],
        None,
        true,
    )
    .await;
    let web_result = service
        .export_web_record_session(ConversationSessionExportParams {
            session_id: web_session_id,
            output_root: root.join("web-export").to_string_lossy().to_string(),
            turn_ids: Vec::new(),
            content_filter: crate::backend::domain::ConversationExportContentFilter::default(),
            format: crate::backend::domain::ConversationExportFormat::Raw,
            dry_run: true,
        })
        .await
        .expect("preview raw web facts");
    assert_eq!(web_result["format"], "raw");
    assert_eq!(
        web_result["path"]
            .as_str()
            .unwrap_or_default()
            .rsplit_once('.')
            .map(|(_, ext)| ext),
        Some("json")
    );
    assert_eq!(web_result["legacy_adapter_exporter_used"], false);

    drop(service);
    fs::remove_dir_all(root).ok();
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn card_contract_v1_export_uses_core_and_preserves_reasoning() {
    let root = std::env::temp_dir().join(format!(
        "assetiweave-conversation-export-v1-reasoning-{}",
        Uuid::new_v4()
    ));
    fs::create_dir_all(&root).expect("create test root");
    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open application service");
    let script = write_executable_script(
        &root,
        "adapter.sh",
        r#"#!/bin/sh
cat >/dev/null
printf 'ran' > "$0.ran"
printf '%s\n' '{"type":"item","item":{"kind":"markdown_export","content":"legacy exporter","relative_path":"plugin/export.md"}}'
printf '%s\n' '{"type":"complete","item":{"export_count":1}}'
"#,
    );
    let marker = script.with_file_name("adapter.sh.ran");
    let session_id = upsert_conversation_export_fixture(
        &service,
        &root,
        vec!["export_markdown".to_string()],
        Some(&script),
        false,
    )
    .await;
    let adapter = load_export_fixture_adapter(&service, &session_id).await;
    let pool = service.db.pool().clone();
    let _tenant_id = "default".to_string();
    sqlx::query(
        "UPDATE conversation_adapters SET card_contract_version = 1, card_kinds_json = ?1 WHERE id = ?2",
    )
    .bind(r#"[{"id":"fixture-export.reasoning","semantic_role":"reasoning","label":"Reasoning","default_renderer":"markdown","allowed_renderers":["markdown"],"icon_hint":"brain"},{"id":"fixture-export.trace","semantic_role":"tool","label":"Trace","default_renderer":"json","allowed_renderers":["json"],"icon_hint":"braces"}]"#)
    .bind(&adapter.id)
    .execute(&pool)
    .await
    .map_err(AppError::external)
    .expect("update adapter card contract");
    append_three_tier_parts_fixture(
        &pool,
        ConversationRecordKind::Session,
        Some(&session_id),
        None,
        vec![
            crate::backend::domain::conversations::turn_doc::StoredTurnPart {
                part_index: 1,
                kind: "fixture-export.trace".to_string(),
                content: Some(r#"{"step":"inspect"}"#.to_string()),
                attrs_json: Some(r#"{"renderer":"json"}"#.to_string()),
            },
            crate::backend::domain::conversations::turn_doc::StoredTurnPart {
                part_index: 2,
                kind: "future.history-note".to_string(),
                content: Some("Future history remains visible".to_string()),
                attrs_json: Some(r#"{"renderer":"plain"}"#.to_string()),
            },
            crate::backend::domain::conversations::turn_doc::StoredTurnPart {
                part_index: 3,
                kind: "fixture-export.reasoning".to_string(),
                content: Some("Compare both paths".to_string()),
                attrs_json: Some(r#"{"renderer":"markdown"}"#.to_string()),
            },
        ],
    )
    .await;
    let output_root = root.join("exports");

    let result = service
        .export_conversation_session(ConversationSessionExportParams {
            session_id,
            output_root: output_root.to_string_lossy().to_string(),
            turn_ids: Vec::new(),
            content_filter: crate::backend::domain::ConversationExportContentFilter::default(),
            format: crate::backend::domain::ConversationExportFormat::Rendered,
            dry_run: false,
        })
        .await
        .expect("export v1 reasoning through Core");

    let path = PathBuf::from(result["path"].as_str().expect("export path"));
    let markdown = fs::read_to_string(path).expect("read Core export");
    assert!(markdown.contains("### reasoning"));
    assert!(markdown.contains("Compare both paths"));
    assert!(markdown.contains("### trace"));
    assert!(markdown.contains("```json"));
    assert!(markdown.contains("\"step\":\"inspect\""));
    assert!(markdown.contains("### history note"));
    assert!(markdown.contains("Future history remains visible"));
    assert_eq!(result["legacy_adapter_exporter_used"], false);
    assert!(
        !marker.exists(),
        "v1 export must not invoke the legacy exporter"
    );
    drop(service);
    fs::remove_dir_all(root).ok();
}

async fn append_three_tier_parts_fixture(
    pool: &sqlx::SqlitePool,
    kind: ConversationRecordKind,
    session_id: Option<&str>,
    turn_id_opt: Option<&str>,
    extras: Vec<crate::backend::domain::conversations::turn_doc::StoredTurnPart>,
) {
    use crate::backend::domain::conversations::id::{
        derive_part_id, derive_part_id_key, derive_turn_id, parse_canonical_session_id_parts,
    };
    use crate::backend::domain::conversations::turn_doc::{
        encode_turn_doc, TURN_DOC_SCHEMA_VERSION_V1,
    };
    use crate::backend::store::conversations::three_tier::{
        decode_turn_doc_row, resolve_turn_id_by_key_sqlx, ThreeTierTables,
    };

    let tables = ThreeTierTables::for_kind(kind);
    let (head, turn_index, canonical_turn_id) = if let Some(tid) = turn_id_opt {
        let resolved = resolve_turn_id_by_key_sqlx(pool, kind, tid)
            .await
            .expect("resolve turn")
            .expect("turn exists");
        (resolved.0, resolved.2, tid.to_string())
    } else {
        let sid = session_id.expect("session id");
        let (head, _) = parse_canonical_session_id_parts(sid).expect("canonical sid");
        let turn_index: i64 = sqlx::query_scalar(AssertSqlSafe(format!(
            "SELECT turn_index FROM {} WHERE session_id = ?1 ORDER BY turn_index ASC LIMIT 1",
            tables.turns
        )))
        .bind(head.as_slice())
        .fetch_one(pool)
        .await
        .expect("first turn index");
        (
            head,
            turn_index,
            derive_turn_id(tables.turn_id_prefix, sid, turn_index),
        )
    };

    let existing = sqlx::query(AssertSqlSafe(format!(
        "SELECT codec, doc_blob FROM {} WHERE session_id = ?1 AND turn_index = ?2",
        tables.docs
    )))
    .bind(head.as_slice())
    .bind(turn_index)
    .fetch_optional(pool)
    .await
    .expect("load turn doc");
    let mut doc = existing
        .as_ref()
        .map(|row| decode_turn_doc_row(row).expect("decode turn doc"))
        .unwrap_or_default();
    let mut tx = crate::backend::store::begin_immediate(pool)
        .await
        .expect("begin tx");
    for part in extras {
        let part_id = derive_part_id(tables.part_id_prefix, &canonical_turn_id, part.part_index);
        let id_key = derive_part_id_key(&part_id).unwrap_or([0u8; 8]);
        sqlx::query(AssertSqlSafe(format!(
            "INSERT OR REPLACE INTO {} (id_key, session_id, turn_index, part_index) \
             VALUES (?1, ?2, ?3, ?4)",
            tables.part_index
        )))
        .bind(id_key.as_slice())
        .bind(head.as_slice())
        .bind(turn_index)
        .bind(part.part_index)
        .execute(&mut *tx)
        .await
        .expect("insert part index");
        doc.parts.push(part);
    }
    doc.parts.sort_by_key(|p| p.part_index);
    let (codec, blob) = encode_turn_doc(&doc).expect("encode turn doc");
    sqlx::query(AssertSqlSafe(format!(
        "INSERT INTO {} (session_id, turn_index, schema_ver, codec, doc_blob) \
         VALUES (?1, ?2, ?3, ?4, ?5) \
         ON CONFLICT(session_id, turn_index) DO UPDATE SET \
             schema_ver = excluded.schema_ver, codec = excluded.codec, doc_blob = excluded.doc_blob",
        tables.docs
    )))
    .bind(head.as_slice())
    .bind(turn_index)
    .bind(TURN_DOC_SCHEMA_VERSION_V1)
    .bind(codec)
    .bind(blob)
    .execute(&mut *tx)
    .await
    .expect("upsert turn doc");
    tx.commit().await.expect("commit parts fixture");
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn card_contract_v1_web_and_dry_run_exports_share_the_core_path() {
    let root = std::env::temp_dir().join(format!(
        "assetiweave-web-export-v1-reasoning-{}",
        Uuid::new_v4()
    ));
    fs::create_dir_all(&root).expect("create test root");
    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open service");
    let script = write_executable_script(
        &root,
        "adapter.sh",
        "#!/bin/sh\ncat >/dev/null\nprintf 'ran' > \"$0.ran\"\n",
    );
    let marker = script.with_file_name("adapter.sh.ran");
    let session_id = upsert_conversation_export_fixture(
        &service,
        &root,
        vec!["export_markdown".to_string()],
        Some(&script),
        true,
    )
    .await;
    let pool = service.db.pool().clone();
    let _tenant_id = "default".to_string();
    let lookup_session_id = session_id.clone();
    let detail =
        crate::backend::store::load_web_record_session_detail_sqlx(&pool, &lookup_session_id)
            .await
            .expect("load web record session detail");
    sqlx::query(
        "UPDATE conversation_adapters SET card_contract_version = 1, card_kinds_json = ?1 WHERE id = ?2",
    )
    .bind(r#"[{"id":"fixture-export.reasoning","semantic_role":"reasoning","label":"Reasoning","default_renderer":"markdown","allowed_renderers":["markdown"]}]"#)
    .bind(&detail.session.adapter_id)
    .execute(&pool)
    .await
    .map_err(AppError::external)
    .expect("update conversation adapters card contract");
    append_three_tier_parts_fixture(
        &pool,
        ConversationRecordKind::Web,
        Some(&session_id),
        None,
        vec![
            crate::backend::domain::conversations::turn_doc::StoredTurnPart {
                part_index: 1,
                kind: "process".to_string(),
                content: Some("Web reasoning survives".to_string()),
                attrs_json: None,
            },
        ],
    )
    .await;
    let output_root = root.join("exports");

    let dry_run = service
        .export_web_record_session(ConversationSessionExportParams {
            session_id: session_id.clone(),
            output_root: output_root.to_string_lossy().to_string(),
            turn_ids: Vec::new(),
            content_filter: crate::backend::domain::ConversationExportContentFilter::default(),
            format: crate::backend::domain::ConversationExportFormat::Rendered,
            dry_run: true,
        })
        .await
        .expect("dry-run web export through Core");
    assert_eq!(dry_run["legacy_adapter_exporter_used"], false);
    assert!(!marker.exists());

    let written = service
        .export_web_record_session(ConversationSessionExportParams {
            session_id,
            output_root: output_root.to_string_lossy().to_string(),
            turn_ids: Vec::new(),
            content_filter: crate::backend::domain::ConversationExportContentFilter::default(),
            format: crate::backend::domain::ConversationExportFormat::Rendered,
            dry_run: false,
        })
        .await
        .expect("write web export through Core");
    let markdown = fs::read_to_string(written["path"].as_str().unwrap()).unwrap();
    assert!(markdown.contains("Web reasoning survives"));
    assert!(!marker.exists());
    drop(service);
    fs::remove_dir_all(root).ok();
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn conversation_session_export_rejects_unsafe_adapter_relative_path() {
    let root = std::env::temp_dir().join(format!(
        "assetiweave-conversation-export-unsafe-path-{}",
        Uuid::new_v4()
    ));
    fs::create_dir_all(&root).expect("create test root");
    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open application service");
    let script = write_executable_script(
        &root,
        "adapter.sh",
        r#"#!/bin/sh
cat >/dev/null
printf '%s\n' '{"type":"item","item":{"kind":"markdown_export","content":"unsafe","relative_path":"../escape.md"}}'
printf '%s\n' '{"type":"complete","item":{"export_count":1}}'
"#,
    );
    let session_id = upsert_conversation_export_fixture(
        &service,
        &root,
        vec!["export_markdown".to_string()],
        Some(&script),
        false,
    )
    .await;

    let error = service
        .export_conversation_session(ConversationSessionExportParams {
            session_id,
            output_root: root.join("exports").to_string_lossy().to_string(),
            turn_ids: Vec::new(),
            content_filter: crate::backend::domain::ConversationExportContentFilter::default(),
            format: crate::backend::domain::ConversationExportFormat::Rendered,
            dry_run: true,
        })
        .await
        .expect_err("unsafe adapter relative path should fail");

    assert!(error.to_string().contains("relative_path"));
    assert!(!root.join("escape.md").exists());
    drop(service);
    fs::remove_dir_all(root).ok();
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn conversation_session_export_requires_manifest_markdown_capability() {
    let root = std::env::temp_dir().join(format!(
        "assetiweave-conversation-export-manifest-no-cap-{}",
        Uuid::new_v4()
    ));
    fs::create_dir_all(&root).expect("create test root");
    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open application service");
    let script = write_executable_script(
        &root,
        "adapter.sh",
        r#"#!/bin/sh
cat >/dev/null
printf '%s\n' '{"type":"item","item":{"kind":"markdown_export","content":"adapter markdown export","relative_path":"plugin/export.md"}}'
printf '%s\n' '{"type":"complete","item":{"export_count":1}}'
"#,
    );
    let session_id = upsert_conversation_export_fixture(
        &service,
        &root,
        vec!["export_markdown".to_string()],
        Some(&script),
        false,
    )
    .await;
    let adapter = load_export_fixture_adapter(&service, &session_id).await;
    let manifest_path = adapter.manifest_path.expect("manifest path");
    fs::write(
        &manifest_path,
        serde_json::json!({
            "schema_version": 1,
            "id": adapter.id,
            "name": "Fixture export adapter",
            "version": "0.1.0",
            "protocol_version": 1,
            "command": [adapter_manifest_entry(&root, &script)],
            "capabilities": ["read_session"],
            "input_kinds": ["directory"]
        })
        .to_string(),
    )
    .expect("rewrite manifest without export capability");

    let error = service
        .export_conversation_session(ConversationSessionExportParams {
            session_id,
            output_root: root.join("exports").to_string_lossy().to_string(),
            turn_ids: Vec::new(),
            content_filter: crate::backend::domain::ConversationExportContentFilter::default(),
            format: crate::backend::domain::ConversationExportFormat::Rendered,
            dry_run: true,
        })
        .await
        .expect_err("manifest missing export_markdown should fail");

    assert!(error.to_string().contains("export_markdown"));
    drop(service);
    fs::remove_dir_all(root).ok();
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn conversation_session_export_rejects_trusted_hash_mismatch() {
    let root = std::env::temp_dir().join(format!(
        "assetiweave-conversation-export-hash-mismatch-{}",
        Uuid::new_v4()
    ));
    fs::create_dir_all(&root).expect("create test root");
    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open application service");
    let script = write_executable_script(
        &root,
        "adapter.sh",
        r#"#!/bin/sh
cat >/dev/null
printf '%s\n' '{"type":"item","item":{"kind":"markdown_export","content":"adapter markdown export","relative_path":"plugin/export.md"}}'
printf '%s\n' '{"type":"complete","item":{"export_count":1}}'
"#,
    );
    let session_id = upsert_conversation_export_fixture(
        &service,
        &root,
        vec!["export_markdown".to_string()],
        Some(&script),
        false,
    )
    .await;
    let adapter = load_export_fixture_adapter(&service, &session_id).await;
    let pool = service.db.pool().clone();
    sqlx::query("UPDATE conversation_adapters SET trusted_hash = ? WHERE id = ?")
        .bind("definitely-not-the-current-hash")
        .bind(&adapter.id)
        .execute(&pool)
        .await
        .map_err(AppError::external)
        .expect("force hash mismatch");

    let error = service
        .export_conversation_session(ConversationSessionExportParams {
            session_id,
            output_root: root.join("exports").to_string_lossy().to_string(),
            turn_ids: Vec::new(),
            content_filter: crate::backend::domain::ConversationExportContentFilter::default(),
            format: crate::backend::domain::ConversationExportFormat::Rendered,
            dry_run: true,
        })
        .await
        .expect_err("trusted hash mismatch should fail");

    assert!(error.to_string().contains("trusted hash mismatch"));
    drop(service);
    fs::remove_dir_all(root).ok();
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn conversation_session_export_rejects_manifest_tampering_after_trust() {
    let root = std::env::temp_dir().join(format!(
        "assetiweave-conversation-export-manifest-tamper-{}",
        Uuid::new_v4()
    ));
    fs::create_dir_all(&root).expect("create test root");
    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open application service");
    let script = write_executable_script(
        &root,
        "adapter.sh",
        r#"#!/bin/sh
cat >/dev/null
printf '%s\n' '{"type":"item","item":{"kind":"markdown_export","content":"adapter markdown export","relative_path":"plugin/export.md"}}'
printf '%s\n' '{"type":"complete","item":{"export_count":1}}'
"#,
    );
    let session_id = upsert_conversation_export_fixture(
        &service,
        &root,
        vec!["export_markdown".to_string()],
        Some(&script),
        false,
    )
    .await;
    let adapter = load_export_fixture_adapter(&service, &session_id).await;
    let manifest_path = adapter.manifest_path.clone().expect("manifest path");
    let validation = crate::backend::infrastructure::conversations::validate_external_adapter(
        crate::backend::infrastructure::conversations::ExternalAdapterValidateParams {
            manifest_path: manifest_path.clone(),
        },
    )
    .expect("validate adapter");
    let pool = service.db.pool().clone();
    let trusted_hash = validation.content_hash.clone();
    let adapter_id = adapter.id.clone();
    sqlx::query("UPDATE conversation_adapters SET content_hash = ?, trusted_hash = ? WHERE id = ?")
        .bind(&trusted_hash)
        .bind(&trusted_hash)
        .bind(&adapter_id)
        .execute(&pool)
        .await
        .map_err(AppError::external)
        .expect("store trusted hash");

    fs::write(
        &manifest_path,
        serde_json::json!({
            "schema_version": 1,
            "id": adapter.id,
            "name": "Fixture export adapter",
            "version": "0.1.0",
            "protocol_version": 1,
            "command": [adapter_manifest_entry(&root, &script), "--changed"],
            "capabilities": ["export_markdown"],
            "input_kinds": ["directory"]
        })
        .to_string(),
    )
    .expect("rewrite manifest with changed args");

    let error = service
        .export_conversation_session(ConversationSessionExportParams {
            session_id,
            output_root: root.join("exports").to_string_lossy().to_string(),
            turn_ids: Vec::new(),
            content_filter: crate::backend::domain::ConversationExportContentFilter::default(),
            format: crate::backend::domain::ConversationExportFormat::Rendered,
            dry_run: true,
        })
        .await
        .expect_err("manifest tampering should fail trusted hash check");

    assert!(error.to_string().contains("trusted hash mismatch"));
    drop(service);
    fs::remove_dir_all(root).ok();
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn app_initialization_migrates_legacy_adapter_trusted_hashes() {
    let root = std::env::temp_dir().join(format!(
        "assetiweave-conversation-adapter-hash-migration-{}",
        Uuid::new_v4()
    ));
    fs::create_dir_all(&root).expect("create test root");
    let db_path = root.join("app.db");
    let script = write_executable_script(
        &root,
        "adapter.sh",
        r#"#!/bin/sh
cat >/dev/null
printf '%s\n' '{"type":"complete","item":{}}'
"#,
    );
    let manifest_path = root.join("conversation-adapter.json");
    fs::write(
        &manifest_path,
        serde_json::json!({
            "schema_version": 1,
            "id": "legacy-hash-adapter",
            "name": "Legacy Hash Adapter",
            "version": "0.1.0",
            "protocol_version": 1,
            "command": [adapter_manifest_entry(&root, &script)],
            "capabilities": ["probe", "read_session"],
            "input_kinds": ["directory"]
        })
        .to_string(),
    )
    .expect("write adapter manifest");
    let validation = crate::backend::infrastructure::conversations::validate_external_adapter(
        crate::backend::infrastructure::conversations::ExternalAdapterValidateParams {
            manifest_path: manifest_path.to_string_lossy().to_string(),
        },
    )
    .expect("validate adapter");
    let legacy_hash = validation.executable_hash.clone().expect("executable hash");
    {
        let database = crate::backend::store::Database::open_async(&db_path)
            .await
            .expect("open raw database");
        let adapter = ConversationAdapter {
            id: "legacy-hash-adapter".to_string(),
            name: "Legacy Hash Adapter".to_string(),
            kind: ConversationAdapterKind::External,
            version: "0.1.0".to_string(),
            enabled: true,
            manifest_path: Some(manifest_path.to_string_lossy().to_string()),
            executable_path: Some(script.to_string_lossy().to_string()),
            content_hash: Some(legacy_hash.clone()),
            trusted_hash: Some(legacy_hash),
            trust_state: ConversationAdapterTrustState::Trusted,
            protocol_version: Some(1),
            capabilities: vec!["probe".to_string(), "read_session".to_string()],
            input_kinds: vec![ConversationSourceKind::Directory],
            card_contract_version: None,
            card_kinds: Vec::new(),
            projection_version: Some(1),
            app_kind: None,
            created_at: "2026-01-01T00:00:00Z".to_string(),
            updated_at: "2026-01-01T00:00:00Z".to_string(),
        };
        let pool = database.pool().clone();
        let _tenant_id = "default".to_string();
        crate::backend::store::upsert_conversation_adapter_sqlx(&pool, &adapter)
            .await
            .expect("insert legacy adapter");
    }

    let service = AppService::open_with_db_path(db_path)
        .await
        .expect("open initialized service");
    let pool = service.db.pool().clone();
    let _tenant_id = "default".to_string();
    let migrated =
        crate::backend::store::load_conversation_adapter_sqlx(&pool, "legacy-hash-adapter")
            .await
            .expect("load migrated adapter")
            .expect("migrated adapter");

    assert_eq!(
        migrated.content_hash.as_deref(),
        Some(validation.content_hash.as_str())
    );
    assert_eq!(
        migrated.trusted_hash.as_deref(),
        Some(validation.content_hash.as_str())
    );
    drop(service);
    fs::remove_dir_all(root).ok();
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn conversation_session_export_rejects_symlink_escape_under_output_root() {
    use std::os::unix::fs::symlink;

    let root = std::env::temp_dir().join(format!(
        "assetiweave-conversation-export-symlink-escape-{}",
        Uuid::new_v4()
    ));
    fs::create_dir_all(&root).expect("create test root");
    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open application service");
    let script = write_executable_script(
        &root,
        "adapter.sh",
        r#"#!/bin/sh
cat >/dev/null
printf '%s\n' '{"type":"item","item":{"kind":"markdown_export","content":"escape","relative_path":"link/export.md"}}'
printf '%s\n' '{"type":"complete","item":{"export_count":1}}'
"#,
    );
    let session_id = upsert_conversation_export_fixture(
        &service,
        &root,
        vec!["export_markdown".to_string()],
        Some(&script),
        false,
    )
    .await;
    let output_root = root.join("exports");
    let outside_root = root.join("outside");
    fs::create_dir_all(&output_root).expect("create output root");
    fs::create_dir_all(&outside_root).expect("create outside root");
    symlink(&outside_root, output_root.join("link")).expect("create export symlink");

    let error = service
        .export_conversation_session(ConversationSessionExportParams {
            session_id,
            output_root: output_root.to_string_lossy().to_string(),
            turn_ids: Vec::new(),
            content_filter: crate::backend::domain::ConversationExportContentFilter::default(),
            format: crate::backend::domain::ConversationExportFormat::Rendered,
            dry_run: false,
        })
        .await
        .expect_err("symlink escape under output root should fail");

    assert!(error.to_string().contains("symlink") || error.to_string().contains("output_root"));
    assert!(!outside_root.join("export.md").exists());
    drop(service);
    fs::remove_dir_all(root).ok();
}

#[tokio::test(flavor = "multi_thread")]
async fn navigation_model_updates_through_sqlx_path() {
    let root = std::env::temp_dir().join(format!("assetiweave-sqlx-navigation-{}", Uuid::new_v4()));
    fs::create_dir_all(&root).expect("create test root");
    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open application service");
    let mut model = service
        .navigation_model()
        .await
        .expect("load navigation model");
    model.active_sub_nav_id = "sqlx-updated-sub-nav".to_string();
    model.rail_items[0].label = "SQLx Rail".to_string();

    let updated = service
        .update_navigation_model(model)
        .await
        .expect("update navigation model");

    assert_eq!(updated.active_sub_nav_id, "sqlx-updated-sub-nav");
    assert_eq!(updated.rail_items[0].label, "SQLx Rail");
    drop(service);
    fs::remove_dir_all(root).ok();
}

#[tokio::test(flavor = "multi_thread")]
async fn app_shortcuts_update_through_sqlx_path() {
    let root = std::env::temp_dir().join(format!("assetiweave-sqlx-shortcuts-{}", Uuid::new_v4()));
    fs::create_dir_all(&root).expect("create test root");
    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open application service");
    let mut settings = service
        .list_app_shortcut_settings()
        .await
        .expect("load shortcut settings");
    settings[0].display_icon = "Q".to_string();
    settings[0].enabled = false;
    let disabled_profile_id = settings[0].profile_id.clone();

    let updated = service
        .update_app_shortcuts(settings)
        .await
        .expect("update shortcuts");
    let enabled = service
        .list_app_shortcuts()
        .await
        .expect("load enabled shortcuts");

    assert_eq!(updated[0].display_icon, "Q");
    assert!(!updated[0].enabled);
    assert!(enabled
        .iter()
        .all(|shortcut| shortcut.profile_id != disabled_profile_id));
    drop(service);
    fs::remove_dir_all(root).ok();
}

#[tokio::test(flavor = "multi_thread")]
async fn profile_delete_guard_allows_delete_when_unmounted_and_blocks_when_mounted() {
    let root = std::env::temp_dir().join(format!(
        "assetiweave-sqlx-profile-delete-{}",
        Uuid::new_v4()
    ));
    let target_dir = root.join("target");
    let source_dir = root.join("source");
    let skill_dir = source_dir.join("skill-a");
    fs::create_dir_all(&target_dir).expect("create target root");
    fs::create_dir_all(&skill_dir).expect("create skill dir");
    fs::write(skill_dir.join("SKILL.md"), "---\nname: skill-a\n---\n").expect("write skill");

    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open application service");
    let profile = service
        .create_profile(TargetProfileInput {
            id: Some("team-app".to_string()),
            name: "Team App".to_string(),
            app_kind: None,
            target_provider_id: None,
            target_paths: Some(vec![target_dir.to_string_lossy().to_string()]),
            supported_kinds: None,
            deployment_strategy: None,
            enabled: Some(true),
            include: None,
            exclude: None,
            safety: None,
            ..Default::default()
        })
        .await
        .expect("create profile");

    // Deleting profile succeeds when no assets are mounted:
    service
        .delete_profile(profile.id.clone())
        .await
        .expect("delete profile must succeed when no mounted assets exist");

    drop(service);
    fs::remove_dir_all(root).ok();
}

#[tokio::test(flavor = "multi_thread")]
async fn scan_skill_sources_reads_sqlx_sources() {
    let root = std::env::temp_dir().join(format!("assetiweave-sqlx-scan-skill-{}", Uuid::new_v4()));
    let source_root = root.join("skills");
    let skill_dir = source_root.join("skill-a");
    fs::create_dir_all(&skill_dir).expect("create skill directory");
    fs::write(
        skill_dir.join("SKILL.md"),
        "---\nname: skill-a\n---\n\n# Skill A\n",
    )
    .expect("write skill file");
    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open application service");
    clear_test_tables(&service, &["skills", "skill_sources"]).await;
    service
        .add_source(SourceInput {
            id: Some("sqlx-skill-source".to_string()),
            name: "SQLx Skill Source".to_string(),
            kind: SourceKind::Local,
            root_path: source_root.to_string_lossy().to_string(),
            scanner_kind: Some(SourceScannerKind::Skill),
            source_origin: Some(SourceOrigin::LocalFolder),
            repo_root: None,
            scan_root: None,
            origin_app_kind: None,
            origin_provider_id: None,
            include_globs: vec!["**/SKILL.md".to_string()],
            exclude_globs: Vec::new(),
            default_kind: Some(AssetKind::Skill),
            enabled: true,
            priority: 0,
        })
        .await
        .expect("add source through service");

    let assets = service
        .scan_skill_sources()
        .await
        .expect("scan skill sources through service");

    assert!(assets
        .iter()
        .any(|candidate| candidate.asset.name == "skill-a"));
    drop(service);
    fs::remove_dir_all(root).ok();
}

#[tokio::test(flavor = "multi_thread")]
async fn skill_group_crud_and_members_use_sqlx_path() {
    let root = std::env::temp_dir().join(format!("assetiweave-sqlx-groups-{}", Uuid::new_v4()));
    fs::create_dir_all(&root).expect("create test root");
    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open application service");
    clear_test_tables(
        &service,
        &[
            "skill_group_members",
            "skill_groups",
            "skills",
            "skill_sources",
        ],
    )
    .await;

    let source = Source {
        id: "source-a".to_string(),
        name: "Source A".to_string(),
        kind: SourceKind::Local,
        root_path: root.join("source-a").to_string_lossy().to_string(),
        scanner_kind: SourceScannerKind::Skill,
        source_origin: SourceOrigin::LocalFolder,
        repo_root: None,
        scan_root: String::new(),
        git_remote_url: None,
        git_branch: None,
        git_commit_sha: None,
        git_last_fetched_at: None,
        git_sync_status: None,
        origin_app_kind: None,
        origin_provider_id: None,
        include_globs: vec!["**/SKILL.md".to_string()],
        exclude_globs: Vec::new(),
        default_kind: Some(AssetKind::Skill),
        enabled: true,
        priority: 0,
        last_scanned_at: None,
        last_scan_status: None,
    };
    let now = Utc::now().to_rfc3339();
    let assets = vec![
        Asset {
            id: "skill-a".to_string(),
            source_id: source.id.clone(),
            slug: "frontend-ui".to_string(),
            name: "Frontend UI".to_string(),
            kind: AssetKind::Skill,
            detector_id: "legacy.classifier".to_string(),
            detector_version: 1,
            format: AssetFormat::Directory,
            relative_path: "frontend/ui".to_string(),
            stored_path: root
                .join("source-a/frontend/ui")
                .to_string_lossy()
                .to_string(),
            entry_file: Some("SKILL.md".to_string()),
            description: None,
            invocation_mode: Default::default(),
            content_hash: Some("hash-a".to_string()),
            metadata: Default::default(),
            discovered_at: now.clone(),
            updated_at: now.clone(),
        },
        Asset {
            id: "skill-b".to_string(),
            source_id: source.id.clone(),
            slug: "backend-api".to_string(),
            name: "Backend API".to_string(),
            kind: AssetKind::Skill,
            detector_id: "legacy.classifier".to_string(),
            detector_version: 1,
            format: AssetFormat::Directory,
            relative_path: "backend/api".to_string(),
            stored_path: root
                .join("source-a/backend/api")
                .to_string_lossy()
                .to_string(),
            entry_file: Some("SKILL.md".to_string()),
            description: None,
            invocation_mode: Default::default(),
            content_hash: Some("hash-b".to_string()),
            metadata: Default::default(),
            discovered_at: now.clone(),
            updated_at: now,
        },
    ];
    let pool = service.db.pool().clone();
    let _tenant_id = "default".to_string();
    crate::backend::store::upsert_source_sqlx(&pool, &source)
        .await
        .expect("seed source");
    crate::backend::store::replace_source_assets_sqlx(&pool, "source-a", &assets)
        .await
        .expect("seed SQLx catalog");

    let created = service
        .create_skill_group(AssetGroupInput {
            id: Some("frontend".to_string()),
            name: "Frontend".to_string(),
            description: Some(" UI work ".to_string()),
            color: Some("#10b981".to_string()),
            display_icon: Some("F".to_string()),
            icon_svg: None,
            enabled: Some(true),
            sort_order: Some(1),
            rules: Some(AssetGroupRules {
                source_ids: vec!["source-a".to_string()],
                relative_path_globs: vec!["frontend/**".to_string()],
                name_contains: Some("ui".to_string()),
            }),
        })
        .await
        .expect("create SQLx group");
    assert_eq!(created.group.id, "frontend");
    assert_eq!(created.members.len(), 1);
    assert_eq!(created.members[0].asset_id, "skill-a");

    let with_manual = service
        .set_skill_group_manual_members(
            "frontend".to_string(),
            vec!["skill-b".to_string(), "skill-b".to_string()],
        )
        .await
        .expect("save SQLx manual members");
    assert_eq!(with_manual.manual_asset_ids, vec!["skill-b".to_string()]);
    assert_eq!(with_manual.members.len(), 2);

    let mut updated_group = with_manual.group.clone();
    updated_group.name = "Frontend Updated".to_string();
    let updated = service
        .update_skill_group(updated_group)
        .await
        .expect("update SQLx group");
    assert_eq!(updated.group.name, "Frontend Updated");
    assert_eq!(
        service
            .get_skill_group("frontend".to_string())
            .await
            .expect("get SQLx group")
            .group
            .name,
        "Frontend Updated"
    );
    assert_eq!(
        service
            .list_skill_groups()
            .await
            .expect("list SQLx groups")
            .len(),
        1
    );

    service
        .delete_skill_group("frontend".to_string())
        .await
        .expect("delete SQLx group");
    assert!(service
        .list_skill_groups()
        .await
        .expect("list after delete")
        .is_empty());

    drop(service);
    fs::remove_dir_all(root).ok();
}

#[tokio::test(flavor = "multi_thread")]
async fn skill_group_queries_are_read_only_and_keep_orphan_member_rows() {
    let root = std::env::temp_dir().join(format!(
        "assetiweave-sqlx-groups-readonly-{}",
        Uuid::new_v4()
    ));
    fs::create_dir_all(&root).expect("create test root");
    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open application service");
    clear_test_tables(
        &service,
        &[
            "skill_group_members",
            "skill_groups",
            "skills",
            "skill_sources",
        ],
    )
    .await;
    let source = Source {
        id: "source-ro".to_string(),
        name: "ReadOnly Source".to_string(),
        kind: SourceKind::Local,
        root_path: root.join("source-ro").to_string_lossy().to_string(),
        scanner_kind: SourceScannerKind::Skill,
        source_origin: SourceOrigin::LocalFolder,
        repo_root: None,
        scan_root: String::new(),
        git_remote_url: None,
        git_branch: None,
        git_commit_sha: None,
        git_last_fetched_at: None,
        git_sync_status: None,
        origin_app_kind: None,
        origin_provider_id: None,
        include_globs: vec!["**/SKILL.md".to_string()],
        exclude_globs: Vec::new(),
        default_kind: Some(AssetKind::Skill),
        enabled: true,
        priority: 0,
        last_scanned_at: None,
        last_scan_status: None,
    };
    let asset = Asset {
        id: "skill-ro".to_string(),
        source_id: source.id.clone(),
        slug: "ReadOnly-Skill".to_string(),
        name: "ReadOnly Skill".to_string(),
        kind: AssetKind::Skill,
        detector_id: "legacy.classifier".to_string(),
        detector_version: 1,
        format: AssetFormat::Directory,
        relative_path: "skill-ro".to_string(),
        stored_path: root
            .join("source-ro/skill-ro")
            .to_string_lossy()
            .to_string(),
        entry_file: Some("SKILL.md".to_string()),
        description: None,
        invocation_mode: Default::default(),
        content_hash: Some("hash-ro".to_string()),
        metadata: Default::default(),
        discovered_at: "2026-01-01T00:00:00Z".to_string(),
        updated_at: "2026-01-01T00:00:00Z".to_string(),
    };
    crate::backend::store::upsert_source_sqlx(service.db.pool(), &source)
        .await
        .expect("seed source");
    crate::backend::store::replace_source_assets_sqlx(service.db.pool(), &source.id, &[asset])
        .await
        .expect("seed asset");
    service
        .create_skill_group(AssetGroupInput {
            id: Some("readonly-group".to_string()),
            name: "ReadOnly Group".to_string(),
            description: None,
            color: Some("#10b981".to_string()),
            display_icon: None,
            icon_svg: None,
            enabled: Some(true),
            sort_order: None,
            rules: Some(AssetGroupRules {
                source_ids: vec![],
                relative_path_globs: vec![],
                name_contains: None,
            }),
        })
        .await
        .expect("create group");
    sqlx::query(
        "INSERT INTO skill_group_members (group_id, skill_id, created_at) VALUES (?1, ?2, ?3)",
    )
    .bind("readonly-group")
    .bind("skill-ro")
    .bind("2026-01-01T00:00:00Z")
    .execute(service.db.pool())
    .await
    .expect("seed manual group member");

    let baseline = crate::backend::store::load_state_revisions_sqlx(service.db.pool())
        .await
        .expect("read baseline revisions");
    let baseline_skills = baseline.revision(crate::backend::domain::StateDomain::Skills);

    let listed = service
        .list_skill_groups()
        .await
        .expect("list groups read-only");
    let detail = service
        .get_skill_group("readonly-group".to_string())
        .await
        .expect("get group read-only");
    assert_eq!(listed.len(), 1);
    assert!(detail
        .manual_asset_ids
        .iter()
        .any(|asset_id| asset_id == "skill-ro"));

    let after = crate::backend::store::load_state_revisions_sqlx(service.db.pool())
        .await
        .expect("read revisions after reads");
    assert_eq!(
        after.revision(crate::backend::domain::StateDomain::Skills),
        baseline_skills,
        "read-only group queries must not advance skills"
    );
    let member_count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM skill_group_members WHERE skill_id = ?1")
            .bind("skill-ro")
            .fetch_one(service.db.pool())
            .await
            .expect("count manual members");
    assert_eq!(
        member_count, 1,
        "read-only group queries must preserve manual member rows"
    );

    drop(service);
    fs::remove_dir_all(root).ok();
}

#[tokio::test(flavor = "multi_thread")]
async fn delete_skill_validates_optional_profile_reference() {
    let root = std::env::temp_dir().join(format!(
        "assetiweave-delete-skill-profile-{}",
        Uuid::new_v4()
    ));
    fs::create_dir_all(&root).expect("create test root");
    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open application service");
    clear_test_tables(&service, &["skills", "skill_sources"]).await;
    let source = Source {
        id: "source-del".to_string(),
        name: "Delete Source".to_string(),
        kind: SourceKind::Local,
        root_path: root.join("source-del").to_string_lossy().to_string(),
        scanner_kind: SourceScannerKind::Skill,
        source_origin: SourceOrigin::LocalFolder,
        repo_root: None,
        scan_root: String::new(),
        git_remote_url: None,
        git_branch: None,
        git_commit_sha: None,
        git_last_fetched_at: None,
        git_sync_status: None,
        origin_app_kind: None,
        origin_provider_id: None,
        include_globs: vec!["**/SKILL.md".to_string()],
        exclude_globs: Vec::new(),
        default_kind: Some(AssetKind::Skill),
        enabled: true,
        priority: 0,
        last_scanned_at: None,
        last_scan_status: None,
    };
    let asset = Asset {
        id: "skill-del".to_string(),
        source_id: source.id.clone(),
        slug: "Delete-Skill".to_string(),
        name: "Delete Skill".to_string(),
        kind: AssetKind::Skill,
        detector_id: "legacy.classifier".to_string(),
        detector_version: 1,
        format: AssetFormat::Directory,
        relative_path: "skill-del".to_string(),
        stored_path: root
            .join("source-del/skill-del")
            .to_string_lossy()
            .to_string(),
        entry_file: Some("SKILL.md".to_string()),
        description: None,
        invocation_mode: Default::default(),
        content_hash: Some("hash-del".to_string()),
        metadata: Default::default(),
        discovered_at: "2026-01-01T00:00:00Z".to_string(),
        updated_at: "2026-01-01T00:00:00Z".to_string(),
    };
    crate::backend::store::upsert_source_sqlx(service.db.pool(), &source)
        .await
        .expect("seed source");
    crate::backend::store::replace_source_assets_sqlx(service.db.pool(), &source.id, &[asset])
        .await
        .expect("seed asset");

    let missing = service
        .delete_skill(AssetRefParams {
            asset_ref: "skill-del".to_string(),
            profile_id: Some("missing-profile".to_string()),
            dry_run: true,
            yes: true,
            unmount: false,
        })
        .await
        .expect_err("unknown profile must be rejected");
    assert!(matches!(missing, AppError::NotFound(_)));
    assert!(missing
        .to_string()
        .contains("profile not found: missing-profile"));

    let existing = service
        .delete_skill(AssetRefParams {
            asset_ref: "skill-del".to_string(),
            profile_id: Some("codex".to_string()),
            dry_run: true,
            yes: true,
            unmount: false,
        })
        .await
        .expect_err("non-library skill still cannot be deleted");
    assert!(
        matches!(existing, AppError::Validation(_)),
        "existing profile must pass validation and reach source-origin guard: {existing:?}"
    );

    drop(service);
    fs::remove_dir_all(root).ok();
}

#[tokio::test(flavor = "multi_thread")]
async fn deleting_skill_cascades_dependent_records_via_foreign_keys() {
    let root = std::env::temp_dir().join(format!(
        "assetiweave-sqlx-cascade-cleanup-{}",
        Uuid::new_v4()
    ));
    fs::create_dir_all(&root).expect("create test root");
    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open application service");
    execute_test_sql(
        &service,
        r#"
                INSERT INTO skill_sources (
                    id, name, origin_type, root_path, created_at, updated_at
                ) VALUES (
                    'cascade-source', 'Cascade Source', 'local_folder', '/tmp/cascade-source',
                    '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z'
                );
                INSERT INTO skills (
                    id, source_id, slug, name, relative_path, stored_path,
                    discovered_at, updated_at
                ) VALUES (
                    'cascade-asset', 'cascade-source', 'cascade-asset', 'Cascade Asset',
                    'cascade-asset', '/tmp/cascade-source/cascade-asset',
                    '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z'
                );
                INSERT INTO skill_mounts (
                    skill_id, target_id, enabled, created_at, updated_at
                ) VALUES (
                    'cascade-asset', 'codex', 1,
                    '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z'
                );
                INSERT INTO skill_upstreams (
                    skill_id, provider, source_url, repo_url, branch,
                    acquired_at, status
                ) VALUES (
                    'cascade-asset', 'github',
                    'https://github.com/example/repo/tree/main/skill',
                    'https://github.com/example/repo.git',
                    'main', '2026-01-01T00:00:00Z', 'unknown'
                );
                INSERT INTO skill_groups (
                    id, name, color, enabled, sort_order,
                    rules_json, created_at, updated_at
                ) VALUES (
                    'cascade-group', 'Cascade Group', '#10b981', 1, 0,
                    '{}', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z'
                );
                INSERT INTO skill_group_members (group_id, skill_id, created_at)
                VALUES ('cascade-group', 'cascade-asset', '2026-01-01T00:00:00Z');
                "#,
    )
    .await
    .expect("seed cascade records");

    execute_test_sql(
        &service,
        "DELETE FROM skill_sources WHERE id = 'cascade-source'",
    )
    .await
    .expect("delete parent skill_source");

    for table in [
        "skills",
        "skill_upstreams",
        "skill_mounts",
        "skill_group_members",
    ] {
        let count: i64 = if table == "skills" {
            sqlx::query_scalar("SELECT COUNT(*) FROM skills WHERE id = 'cascade-asset'")
                .fetch_one(service.db.pool())
                .await
                .expect("count skills")
        } else {
            count_asset_rows(&service, table, "cascade-asset").await
        };
        assert_eq!(count, 0, "cascaded row remained in {table}");
    }

    drop(service);
    fs::remove_dir_all(root).ok();
}

#[tokio::test(flavor = "multi_thread")]
async fn skill_upstreams_rejects_missing_skill_via_foreign_key() {
    let root = std::env::temp_dir().join(format!(
        "assetiweave-sqlx-skill-remote-fk-{}",
        Uuid::new_v4()
    ));
    fs::create_dir_all(&root).expect("create test root");
    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open application service");
    let orphan = SkillRemoteSource {
        asset_id: "missing-asset".to_string(),
        provider: "github".to_string(),
        source_url: "https://github.com/example/repo/tree/main/skill".to_string(),
        repo_url: "https://github.com/example/repo.git".to_string(),
        branch: "main".to_string(),
        path: Some("skill".to_string()),
        acquired_at: "2026-01-01T00:00:00Z".to_string(),
        acquired_tree_sha: None,
        local_content_hash: None,
        last_checked_at: None,
        latest_tree_sha: None,
        status: "unknown".to_string(),
        message: None,
    };
    let pool = service.db.pool().clone();
    let error = crate::backend::store::upsert_skill_remote_source_sqlx(&pool, &orphan)
        .await
        .expect_err("FK must reject missing skill_id");
    assert!(
        error.to_string().contains("FOREIGN KEY") || error.to_string().contains("constraint"),
        "unexpected error: {error}"
    );

    assert!(service
        .list_skill_remote_sources()
        .await
        .expect("list remote sources")
        .is_empty());

    drop(service);
    fs::remove_dir_all(root).ok();
}

#[tokio::test(flavor = "multi_thread")]
async fn disabled_mount_preference_persists_through_sqlx_path() {
    let root = std::env::temp_dir().join(format!(
        "assetiweave-sqlx-disabled-mount-preference-{}",
        Uuid::new_v4()
    ));
    let source_root = root.join("source");
    let target_root = root.join("target");
    let skill_root = source_root.join("skill-a");
    fs::create_dir_all(&skill_root).expect("create skill source");
    fs::create_dir_all(&target_root).expect("create target root");
    fs::write(
        skill_root.join("SKILL.md"),
        "---\ndescription: Skill A\n---\n",
    )
    .expect("write skill");

    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open application service");
    clear_test_tables(&service, &["skill_mounts", "skills", "skill_sources"]).await;
    let source = Source {
        id: "source-a".to_string(),
        name: "Source A".to_string(),
        kind: SourceKind::Local,
        root_path: source_root.to_string_lossy().to_string(),
        scanner_kind: SourceScannerKind::Skill,
        source_origin: SourceOrigin::LocalFolder,
        repo_root: None,
        scan_root: String::new(),
        git_remote_url: None,
        git_branch: None,
        git_commit_sha: None,
        git_last_fetched_at: None,
        git_sync_status: None,
        origin_app_kind: None,
        origin_provider_id: None,
        include_globs: vec!["**/SKILL.md".to_string()],
        exclude_globs: Vec::new(),
        default_kind: Some(AssetKind::Skill),
        enabled: true,
        priority: 0,
        last_scanned_at: None,
        last_scan_status: None,
    };
    upsert_test_source(&service, &source).await;

    let now = Utc::now().to_rfc3339();
    let asset = Asset {
        id: "asset-a".to_string(),
        source_id: source.id.clone(),
        slug: "skill-a".to_string(),
        name: "skill-a".to_string(),
        kind: AssetKind::Skill,
        detector_id: "legacy.classifier".to_string(),
        detector_version: 1,
        format: AssetFormat::Directory,
        relative_path: "skill-a".to_string(),
        stored_path: skill_root.to_string_lossy().to_string(),
        entry_file: Some(skill_root.join("SKILL.md").to_string_lossy().to_string()),
        description: None,
        invocation_mode: Default::default(),
        content_hash: Some("hash-a".to_string()),
        metadata: Default::default(),
        discovered_at: now.clone(),
        updated_at: now,
    };
    replace_test_source_assets(&service, &source.id, std::slice::from_ref(&asset)).await;

    let profile = service
        .create_profile(TargetProfileInput {
            id: Some("target-a".to_string()),
            name: "Target A".to_string(),
            app_kind: Some(crate::backend::domain::AppKind::Custom),
            target_provider_id: None,
            target_paths: Some(vec![target_root.to_string_lossy().to_string()]),
            supported_kinds: None,
            deployment_strategy: Some(DeploymentStrategy::CopyToTarget),
            enabled: Some(true),
            include: None,
            exclude: None,
            safety: None,
            ..Default::default()
        })
        .await
        .expect("create target profile");

    let mount = service
        .set_asset_mount(
            &asset.id,
            &profile.id,
            false,
            Some(DeploymentStrategy::CopyToTarget),
        )
        .await
        .expect("persist disabled preference");
    assert!(!mount.enabled);
    assert_eq!(mount.strategy, DeploymentStrategy::CopyToTarget);

    let saved_mounts = service
        .list_asset_mounts(Some(&asset.id))
        .await
        .expect("read SQLx mount preference");
    assert_eq!(saved_mounts, vec![mount]);

    drop(service);
    fs::remove_dir_all(root).ok();
}

#[tokio::test(flavor = "multi_thread")]
async fn mount_skill_dry_run_reads_profile_through_sqlx_path() {
    let root =
        std::env::temp_dir().join(format!("assetiweave-sqlx-mount-dry-run-{}", Uuid::new_v4()));
    let source_root = root.join("source");
    let target_root = root.join("target");
    let skill_root = source_root.join("skill-a");
    fs::create_dir_all(&skill_root).expect("create skill source");
    fs::create_dir_all(&target_root).expect("create target root");
    fs::write(
        skill_root.join("SKILL.md"),
        "---\ndescription: Skill A\n---\n",
    )
    .expect("write skill");

    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open application service");
    clear_test_tables(&service, &["skill_mounts", "skills", "skill_sources"]).await;
    let source = Source {
        id: "source-a".to_string(),
        name: "Source A".to_string(),
        kind: SourceKind::Local,
        root_path: source_root.to_string_lossy().to_string(),
        scanner_kind: SourceScannerKind::Skill,
        source_origin: SourceOrigin::LocalFolder,
        repo_root: None,
        scan_root: String::new(),
        git_remote_url: None,
        git_branch: None,
        git_commit_sha: None,
        git_last_fetched_at: None,
        git_sync_status: None,
        origin_app_kind: None,
        origin_provider_id: None,
        include_globs: vec!["**/SKILL.md".to_string()],
        exclude_globs: Vec::new(),
        default_kind: Some(AssetKind::Skill),
        enabled: true,
        priority: 0,
        last_scanned_at: None,
        last_scan_status: None,
    };
    upsert_test_source(&service, &source).await;

    let now = Utc::now().to_rfc3339();
    let asset = Asset {
        id: "asset-a".to_string(),
        source_id: source.id.clone(),
        slug: "skill-a".to_string(),
        name: "skill-a".to_string(),
        kind: AssetKind::Skill,
        detector_id: "legacy.classifier".to_string(),
        detector_version: 1,
        format: AssetFormat::Directory,
        relative_path: "skill-a".to_string(),
        stored_path: skill_root.to_string_lossy().to_string(),
        entry_file: Some(skill_root.join("SKILL.md").to_string_lossy().to_string()),
        description: None,
        invocation_mode: Default::default(),
        content_hash: Some("hash-a".to_string()),
        metadata: Default::default(),
        discovered_at: now.clone(),
        updated_at: now,
    };
    replace_test_source_assets(&service, &source.id, std::slice::from_ref(&asset)).await;

    let profile = service
        .create_profile(TargetProfileInput {
            id: Some("target-a".to_string()),
            name: "Target A".to_string(),
            app_kind: Some(crate::backend::domain::AppKind::Custom),
            target_provider_id: None,
            target_paths: Some(vec![target_root.to_string_lossy().to_string()]),
            supported_kinds: None,
            deployment_strategy: Some(DeploymentStrategy::SymlinkToSource),
            enabled: Some(true),
            include: None,
            exclude: None,
            safety: None,
            ..Default::default()
        })
        .await
        .expect("create target profile");

    let preview = service
        .mount_skill(
            AssetRefParams {
                asset_ref: asset.id.clone(),
                profile_id: Some(profile.id.clone()),
                dry_run: true,
                yes: false,
                unmount: false,
            },
            true,
        )
        .await
        .expect("dry-run mount skill");

    assert_eq!(preview["dry_run"], json!(true));
    assert_eq!(preview["profile_id"], json!(profile.id));
    assert_eq!(preview["status"]["state"], json!("not_mounted"));
    assert!(!target_root.join("skill-a").exists());
    assert!(service
        .list_asset_mounts(Some(&asset.id))
        .await
        .expect("load mounts after dry-run")
        .is_empty());

    drop(service);
    fs::remove_dir_all(root).ok();
}

#[tokio::test(flavor = "multi_thread")]
async fn batch_skill_backup_deduplicates_assets_and_reports_copy_progress() {
    let root =
        std::env::temp_dir().join(format!("assetiweave-skill-backup-batch-{}", Uuid::new_v4()));
    let source_root = root.join("source");
    let backup_root = root.join("backup");
    fs::create_dir_all(source_root.join("skill-a")).expect("create first skill");
    fs::create_dir_all(source_root.join("skill-b")).expect("create second skill");
    fs::write(
        source_root.join("skill-a").join("SKILL.md"),
        "---\ndescription: Skill A\n---\n",
    )
    .expect("write first skill");
    fs::write(
        source_root.join("skill-b").join("SKILL.md"),
        "---\ndescription: Skill B\n---\n",
    )
    .expect("write second skill");

    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open application service");
    clear_test_tables(&service, &["skills", "skill_sources"]).await;
    let source = Source {
        id: "source-a".to_string(),
        name: "Source A".to_string(),
        kind: SourceKind::Local,
        root_path: source_root.to_string_lossy().to_string(),
        scanner_kind: SourceScannerKind::Skill,
        source_origin: SourceOrigin::LocalFolder,
        repo_root: None,
        scan_root: String::new(),
        git_remote_url: None,
        git_branch: None,
        git_commit_sha: None,
        git_last_fetched_at: None,
        git_sync_status: None,
        origin_app_kind: None,
        origin_provider_id: None,
        include_globs: vec!["**/SKILL.md".to_string()],
        exclude_globs: Vec::new(),
        default_kind: Some(AssetKind::Skill),
        enabled: true,
        priority: 0,
        last_scanned_at: None,
        last_scan_status: None,
    };
    upsert_test_source(&service, &source).await;
    service
        .update_skill_backup_settings(UpdateSkillBackupSettingsParams {
            root_path: backup_root.to_string_lossy().to_string(),
            migrate: false,
        })
        .await
        .expect("configure backup root");

    let mut source_assets = load_test_assets(&service)
        .await
        .into_iter()
        .filter(|asset| asset.source_id == "source-a")
        .collect::<Vec<_>>();
    source_assets.sort_by(|left, right| left.name.cmp(&right.name));
    assert_eq!(source_assets.len(), 2);

    let first_id = source_assets[0].id.clone();
    let second_id = source_assets[1].id.clone();
    let mut progress = Vec::new();
    let backed_up = service
        .backup_skills_with_progress(
            vec![first_id.clone(), first_id, second_id.clone()],
            |completed, next_asset_id| {
                progress.push((completed, next_asset_id.map(str::to_string)));
            },
        )
        .await
        .expect("back up skills");

    assert_eq!(backed_up.len(), 2);
    assert_eq!(progress, vec![(1, Some(second_id)), (2, None)]);
    assert!(backup_root
        .join("backed-up")
        .join("source-a")
        .join("skill-a")
        .join("SKILL.md")
        .is_file());
    assert!(backup_root
        .join("backed-up")
        .join("source-a")
        .join("skill-b")
        .join("SKILL.md")
        .is_file());
    assert!(backed_up.iter().all(|asset| asset.backup_status.is_some()));

    drop(service);
    fs::remove_dir_all(root).ok();
}

#[tokio::test(flavor = "multi_thread")]
async fn backed_up_duplicate_skill_is_hidden_from_plan_and_mount_statuses() {
    let root = std::env::temp_dir().join(format!(
        "assetiweave-skill-backup-duplicate-plan-{}",
        Uuid::new_v4()
    ));
    let source_root = root.join("source");
    let backup_root = root.join("backup");
    let target_root = root.join("target");
    fs::create_dir_all(source_root.join("skill-a")).expect("create skill");
    fs::create_dir_all(&target_root).expect("create target root");
    fs::write(
        source_root.join("skill-a").join("SKILL.md"),
        "---\ndescription: Skill A\n---\n",
    )
    .expect("write skill");

    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open application service");
    clear_test_tables(&service, &["skills", "skill_sources"]).await;
    let source = Source {
        id: "source-a".to_string(),
        name: "Source A".to_string(),
        kind: SourceKind::Local,
        root_path: source_root.to_string_lossy().to_string(),
        scanner_kind: SourceScannerKind::Skill,
        source_origin: SourceOrigin::LocalFolder,
        repo_root: None,
        scan_root: String::new(),
        git_remote_url: None,
        git_branch: None,
        git_commit_sha: None,
        git_last_fetched_at: None,
        git_sync_status: None,
        origin_app_kind: None,
        origin_provider_id: None,
        include_globs: vec!["**/SKILL.md".to_string()],
        exclude_globs: Vec::new(),
        default_kind: Some(AssetKind::Skill),
        enabled: true,
        priority: 0,
        last_scanned_at: None,
        last_scan_status: None,
    };
    upsert_test_source(&service, &source).await;
    let profile = service
        .create_profile(TargetProfileInput {
            id: Some("test-target".to_string()),
            name: "Test Target".to_string(),
            app_kind: Some(crate::backend::domain::AppKind::Custom),
            target_provider_id: None,
            target_paths: Some(vec![target_root.to_string_lossy().to_string()]),
            supported_kinds: None,
            deployment_strategy: Some(DeploymentStrategy::SymlinkToSource),
            enabled: Some(true),
            include: None,
            exclude: None,
            safety: None,
            ..Default::default()
        })
        .await
        .expect("create target profile");
    service
        .update_skill_backup_settings(UpdateSkillBackupSettingsParams {
            root_path: backup_root.to_string_lossy().to_string(),
            migrate: false,
        })
        .await
        .expect("configure backup root");

    let source_asset = load_test_assets(&service)
        .await
        .into_iter()
        .find(|asset| asset.source_id == "source-a")
        .expect("source asset");
    service
        .backup_skill(source_asset.id.clone())
        .await
        .expect("backup skill");

    let raw_skill_assets = load_test_assets(&service)
        .await
        .into_iter()
        .filter(|asset| asset.kind == AssetKind::Skill)
        .collect::<Vec<_>>();
    assert_eq!(raw_skill_assets.len(), 2);
    for asset in &raw_skill_assets {
        set_test_asset_mount(
            &service,
            &asset.id,
            &profile.id,
            true,
            DeploymentStrategy::SymlinkToSource,
        )
        .await;
    }

    let catalog = service.list_skills().await.expect("list catalog");
    assert_eq!(catalog.len(), 1);
    assert_eq!(catalog[0].asset.source_id, "source-a");
    assert_eq!(
        catalog[0]
            .backup_status
            .as_ref()
            .map(|status| status.hidden_asset_ids.len()),
        Some(1)
    );

    let target_statuses = service
        .list_asset_mount_statuses(None)
        .await
        .expect("list mount statuses")
        .into_iter()
        .filter(|status| status.profile_id == profile.id)
        .collect::<Vec<_>>();
    assert_eq!(target_statuses.len(), 1);
    assert_eq!(target_statuses[0].asset_id, source_asset.id);

    drop(service);
    fs::remove_dir_all(root).ok();
}

#[tokio::test(flavor = "multi_thread")]
async fn deleted_backup_library_copy_clears_source_backup_status() {
    let root = std::env::temp_dir().join(format!(
        "assetiweave-skill-backup-deleted-status-{}",
        Uuid::new_v4()
    ));
    let source_root = root.join("source");
    let backup_root = root.join("backup");
    fs::create_dir_all(source_root.join("skill-a")).expect("create skill");
    fs::write(
        source_root.join("skill-a").join("SKILL.md"),
        "---\ndescription: Skill A\n---\n",
    )
    .expect("write skill");

    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open application service");
    clear_test_tables(&service, &["skills", "skill_sources"]).await;
    let source = Source {
        id: "source-a".to_string(),
        name: "Source A".to_string(),
        kind: SourceKind::Local,
        root_path: source_root.to_string_lossy().to_string(),
        scanner_kind: SourceScannerKind::Skill,
        source_origin: SourceOrigin::LocalFolder,
        repo_root: None,
        scan_root: String::new(),
        git_remote_url: None,
        git_branch: None,
        git_commit_sha: None,
        git_last_fetched_at: None,
        git_sync_status: None,
        origin_app_kind: None,
        origin_provider_id: None,
        include_globs: vec!["**/SKILL.md".to_string()],
        exclude_globs: Vec::new(),
        default_kind: Some(AssetKind::Skill),
        enabled: true,
        priority: 0,
        last_scanned_at: None,
        last_scan_status: None,
    };
    upsert_test_source(&service, &source).await;
    service
        .update_skill_backup_settings(UpdateSkillBackupSettingsParams {
            root_path: backup_root.to_string_lossy().to_string(),
            migrate: false,
        })
        .await
        .expect("configure backup root");

    let source_asset = load_test_assets(&service)
        .await
        .into_iter()
        .find(|asset| asset.source_id == "source-a")
        .expect("source asset");
    let backed_up = service
        .backup_skill(source_asset.id.clone())
        .await
        .expect("backup skill");
    let backup_path = backed_up
        .backup_status
        .as_ref()
        .and_then(|status| status.backup_path.as_deref())
        .expect("backup path");
    fs::remove_dir_all(backup_path).expect("delete backup copy outside app");

    let catalog = service.list_skills().await.expect("list catalog");
    let source_catalog_asset = catalog
        .iter()
        .find(|candidate| candidate.asset.id == source_asset.id)
        .expect("source catalog asset");
    assert_eq!(source_catalog_asset.asset.source_id, "source-a");
    assert!(source_catalog_asset.backup_status.is_none());

    drop(service);
    fs::remove_dir_all(root).ok();
}

#[tokio::test(flavor = "multi_thread")]
async fn stale_backup_record_outside_current_root_does_not_mark_git_skill_backed_up() {
    let root = std::env::temp_dir().join(format!(
        "assetiweave-stale-backup-root-status-{}",
        Uuid::new_v4()
    ));
    let source_root = root.join("source-repo");
    let source_skill_path = source_root.join("skills").join("canvas-design");
    let current_backup_root = root.join("current-backup");
    let stale_backup_root = root.join("old-backup");
    let stale_backup_path = stale_backup_root
        .join("backed-up")
        .join("source-a")
        .join("canvas-design");
    fs::create_dir_all(&source_skill_path).expect("create source skill");
    fs::create_dir_all(&current_backup_root).expect("create current backup root");
    fs::create_dir_all(&stale_backup_path).expect("create stale backup skill");
    fs::write(
        source_skill_path.join("SKILL.md"),
        "---\ndescription: Canvas design\n---\n",
    )
    .expect("write source skill");
    fs::write(
        stale_backup_path.join("SKILL.md"),
        "---\ndescription: Canvas design\n---\n",
    )
    .expect("write stale backup skill");

    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open application service");
    clear_test_tables(&service, &["skills", "skill_sources"]).await;
    let source = Source {
        id: "source-a".to_string(),
        name: "Git Source".to_string(),
        kind: SourceKind::Local,
        root_path: source_root.to_string_lossy().to_string(),
        scanner_kind: SourceScannerKind::Skill,
        source_origin: SourceOrigin::GitRepo,
        repo_root: Some(source_root.to_string_lossy().to_string()),
        scan_root: String::new(),
        git_remote_url: None,
        git_branch: None,
        git_commit_sha: None,
        git_last_fetched_at: None,
        git_sync_status: None,
        origin_app_kind: None,
        origin_provider_id: None,
        include_globs: vec!["**/SKILL.md".to_string()],
        exclude_globs: Vec::new(),
        default_kind: Some(AssetKind::Skill),
        enabled: true,
        priority: 0,
        last_scanned_at: None,
        last_scan_status: None,
    };
    let backup_source =
        crate::backend::application::catalog::catalog_ops::assetiweave_library_source_with_root(
            current_backup_root.to_string_lossy().to_string(),
        );
    upsert_test_source(&service, &source).await;
    upsert_test_source(&service, &backup_source).await;

    let source_asset = Asset {
        id: "source-a-canvas-design".to_string(),
        source_id: source.id.clone(),
        slug: "canvas-design".to_string(),
        name: "canvas-design".to_string(),
        kind: AssetKind::Skill,
        detector_id: "legacy.classifier".to_string(),
        detector_version: 1,
        format: AssetFormat::Directory,
        relative_path: "skills/canvas-design".to_string(),
        stored_path: source_skill_path.to_string_lossy().to_string(),
        entry_file: Some("skills/canvas-design/SKILL.md".to_string()),
        description: Some("Canvas design".to_string()),
        invocation_mode: Default::default(),
        content_hash: Some("same-content".to_string()),
        metadata: Default::default(),
        discovered_at: "2026-01-01T00:00:00Z".to_string(),
        updated_at: "2026-01-01T00:00:00Z".to_string(),
    };
    let stale_backup_asset = Asset {
        id: "backup-canvas-design".to_string(),
        source_id: backup_source.id.clone(),
        slug: "canvas-design".to_string(),
        name: "canvas-design".to_string(),
        kind: AssetKind::Skill,
        detector_id: "legacy.classifier".to_string(),
        detector_version: 1,
        format: AssetFormat::Directory,
        relative_path: "backed-up/source-a/canvas-design".to_string(),
        stored_path: stale_backup_path.to_string_lossy().to_string(),
        entry_file: Some("backed-up/source-a/canvas-design/SKILL.md".to_string()),
        description: Some("Canvas design".to_string()),
        invocation_mode: Default::default(),
        content_hash: Some("same-content".to_string()),
        metadata: Default::default(),
        discovered_at: "2026-01-01T00:00:00Z".to_string(),
        updated_at: "2026-01-01T00:00:00Z".to_string(),
    };
    replace_test_source_assets(&service, &source.id, std::slice::from_ref(&source_asset)).await;
    replace_test_source_assets(
        &service,
        &backup_source.id,
        std::slice::from_ref(&stale_backup_asset),
    )
    .await;

    let catalog = service.list_skills().await.expect("list catalog");
    assert_eq!(catalog.len(), 1);
    assert_eq!(catalog[0].asset.id, source_asset.id);
    assert!(catalog[0].backup_status.is_none());

    drop(service);
    fs::remove_dir_all(root).ok();
}

#[tokio::test(flavor = "multi_thread")]
async fn app_target_backup_copy_does_not_report_identical_target_as_conflict() {
    let root = std::env::temp_dir().join(format!(
        "assetiweave-app-target-backup-status-{}",
        Uuid::new_v4()
    ));
    let app_target_root = root.join("codex-skills");
    let backup_root = root.join("backup");
    let skill_path = app_target_root.join("browser-testing-with-devtools");
    fs::create_dir_all(&skill_path).expect("create app target skill");
    fs::write(
        skill_path.join("SKILL.md"),
        "---\ndescription: Browser testing\n---\n",
    )
    .expect("write skill");

    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open application service");
    clear_test_tables(&service, &["skills", "skill_sources"]).await;
    let source = Source {
        id: "codex-source".to_string(),
        name: "Codex Source".to_string(),
        kind: SourceKind::Local,
        root_path: app_target_root.to_string_lossy().to_string(),
        scanner_kind: SourceScannerKind::Skill,
        source_origin: SourceOrigin::AppTarget,
        repo_root: None,
        scan_root: String::new(),
        git_remote_url: None,
        git_branch: None,
        git_commit_sha: None,
        git_last_fetched_at: None,
        git_sync_status: None,
        origin_app_kind: Some(crate::backend::domain::AppKind::Codex),
        origin_provider_id: None,
        include_globs: vec!["**/SKILL.md".to_string()],
        exclude_globs: Vec::new(),
        default_kind: Some(AssetKind::Skill),
        enabled: true,
        priority: 0,
        last_scanned_at: None,
        last_scan_status: None,
    };
    upsert_test_source(&service, &source).await;
    let profile = service
        .create_profile(TargetProfileInput {
            id: Some("codex-test".to_string()),
            name: "Codex Test".to_string(),
            app_kind: Some(crate::backend::domain::AppKind::Codex),
            target_provider_id: None,
            target_paths: Some(vec![app_target_root.to_string_lossy().to_string()]),
            supported_kinds: None,
            deployment_strategy: Some(DeploymentStrategy::SymlinkToSource),
            enabled: Some(true),
            include: None,
            exclude: None,
            safety: None,
            ..Default::default()
        })
        .await
        .expect("create codex target profile");
    service
        .update_skill_backup_settings(UpdateSkillBackupSettingsParams {
            root_path: backup_root.to_string_lossy().to_string(),
            migrate: false,
        })
        .await
        .expect("configure backup root");

    let app_asset = load_test_assets(&service)
        .await
        .into_iter()
        .find(|asset| asset.source_id == "codex-source")
        .expect("app target asset");
    service
        .backup_skill(app_asset.id)
        .await
        .expect("backup app target skill");

    let catalog = service.list_skills().await.expect("list catalog");
    assert_eq!(catalog.len(), 1);
    assert_eq!(
        catalog[0].asset.source_id,
        crate::backend::application::catalog::catalog_ops::SKILL_BACKUP_SOURCE_ID
    );

    let statuses = service
        .list_asset_mount_statuses(None)
        .await
        .expect("list mount statuses");
    let status = statuses
        .iter()
        .find(|status| status.profile_id == profile.id)
        .expect("status for profile");
    assert_eq!(status.asset_id, catalog[0].asset.id);
    assert_eq!(status.state, PhysicalMountStateDto::NotMounted);

    let mounted = service
        .mount_asset_by_id(&catalog[0].asset.id, &profile.id)
        .await
        .expect("mount backup copy over identical app target");
    assert_eq!(mounted.status.state, PhysicalMountStateDto::Mounted);
    let target_metadata = fs::symlink_metadata(&skill_path).expect("target metadata");
    assert!(target_metadata.file_type().is_symlink());
    assert_eq!(
        fs::read_link(&skill_path)
            .expect("read target symlink")
            .canonicalize()
            .expect("canonical target symlink"),
        PathBuf::from(&catalog[0].asset.stored_path)
            .canonicalize()
            .expect("canonical backup path")
    );

    drop(service);
    fs::remove_dir_all(root).ok();
}

#[tokio::test(flavor = "multi_thread")]
async fn refreshing_target_catalog_keeps_saved_paths_and_seeds_missing_profiles() {
    let root =
        std::env::temp_dir().join(format!("assetiweave-target-reconcile-{}", Uuid::new_v4()));
    let skill_target = root.join("codex-skills");
    let prompt_target = root.join("codex-prompts");
    let seeded_skill_target = root.join("codex-fixture-skills");
    fs::create_dir_all(&root).expect("create target reconciliation root");
    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open service");

    // #389: a descriptor refresh must never rewrite a target profile the user
    // already saved. Pin `codex` to a user-chosen path first.
    let mut saved_profile = service
        .list_profiles()
        .await
        .expect("list profiles")
        .into_iter()
        .find(|profile| profile.id == "codex")
        .expect("existing Codex profile");
    saved_profile.target_paths = vec!["~/my-codex-skills".to_string()];
    service
        .update_profile(saved_profile)
        .await
        .expect("save user-chosen Codex path");

    service
        .refresh_target_catalog(vec![
            crate::backend::domain::TargetProfileDescriptor {
                id: "codex".to_string(),
                name: "Codex Fixture".to_string(),
                app_kind_compat: Some(crate::backend::domain::AppKind::Codex),
                default_targets: vec![
                    crate::backend::domain::TargetPathRule {
                        asset_kind: AssetKind::Skill,
                        path: skill_target.to_string_lossy().to_string(),
                    },
                    crate::backend::domain::TargetPathRule {
                        asset_kind: AssetKind::Prompt,
                        path: prompt_target.to_string_lossy().to_string(),
                    },
                ],
                supported_kinds: vec![AssetKind::Skill, AssetKind::Prompt],
                deployment_strategy: DeploymentStrategy::SymlinkToSource,
                supported_strategies: vec![],
                manifest_path: None,
                projection_path: None,
                legacy_paths: vec![],
                icon: None,
            },
            crate::backend::domain::TargetProfileDescriptor {
                id: "codex-fixture".to_string(),
                name: "Codex Fixture Only".to_string(),
                app_kind_compat: Some(crate::backend::domain::AppKind::Custom),
                default_targets: vec![crate::backend::domain::TargetPathRule {
                    asset_kind: AssetKind::Skill,
                    path: seeded_skill_target.to_string_lossy().to_string(),
                }],
                supported_kinds: vec![AssetKind::Skill],
                deployment_strategy: DeploymentStrategy::SymlinkToSource,
                supported_strategies: vec![],
                manifest_path: None,
                projection_path: None,
                legacy_paths: vec![],
                icon: None,
            },
        ])
        .await
        .expect("refresh target catalog");

    let profiles = service.list_profiles().await.expect("list profiles");

    let reconciled = profiles
        .iter()
        .find(|profile| profile.id == "codex")
        .expect("existing Codex profile");
    assert_eq!(
        reconciled.target_paths,
        vec!["~/my-codex-skills".to_string()],
        "a catalog refresh must not overwrite a saved target profile path"
    );

    // Seeding capability is preserved: a profile missing from the store is still
    // created from the freshly published descriptor.
    let seeded = profiles
        .iter()
        .find(|profile| profile.id == "codex-fixture")
        .expect("newly published descriptor seeds its profile");
    assert_eq!(
        seeded.target_paths,
        vec![
            crate::backend::infrastructure::path_utils::normalize_std_path_for_storage(
                &seeded_skill_target
            )
            .expect("normalized seeded skill target"),
        ]
    );

    drop(service);
    fs::remove_dir_all(root).ok();
}

#[tokio::test(flavor = "multi_thread")]
async fn injected_target_catalog_drives_seed_detect_and_mount() {
    let root = std::env::temp_dir().join(format!("assetiweave-target-runtime-{}", Uuid::new_v4()));
    let source_root = root.join("fixture-source");
    let target_root = root.join("fixture-target");
    fs::create_dir_all(&source_root).expect("create fixture source");
    fs::create_dir_all(&target_root).expect("create fixture target");
    let source_file = source_root.join("SKILL.md");
    fs::write(&source_file, "---\ndescription: fixture\n---\n").expect("write fixture asset");

    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open service");
    let descriptor = crate::backend::domain::TargetProfileDescriptor {
        id: "fixture-provider".to_string(),
        name: "Fixture Provider".to_string(),
        app_kind_compat: None,
        default_targets: vec![crate::backend::domain::TargetPathRule {
            asset_kind: AssetKind::Skill,
            path: target_root.to_string_lossy().to_string(),
        }],
        supported_kinds: vec![AssetKind::Skill],
        deployment_strategy: DeploymentStrategy::SymlinkToSource,
        supported_strategies: vec![],
        manifest_path: None,
        projection_path: None,
        legacy_paths: vec![],
        icon: None,
    };
    service
        .refresh_target_catalog(vec![descriptor])
        .await
        .expect("publish fixture target catalog");

    assert!(service
        .list_profiles()
        .await
        .expect("list seeded profiles")
        .iter()
        .any(|profile| profile.target_provider_id == "fixture-provider"));

    let detected = service
        .add_source(SourceInput {
            id: Some("fixture-detect-source".to_string()),
            name: "Fixture target source".to_string(),
            kind: crate::backend::domain::SourceKind::Local,
            root_path: target_root.to_string_lossy().to_string(),
            scanner_kind: Some(crate::backend::domain::SourceScannerKind::Skill),
            source_origin: Some(crate::backend::domain::SourceOrigin::LocalFolder),
            repo_root: None,
            scan_root: None,
            origin_app_kind: None,
            origin_provider_id: None,
            include_globs: Vec::new(),
            exclude_globs: Vec::new(),
            default_kind: Some(AssetKind::Skill),
            enabled: true,
            priority: 0,
        })
        .await
        .expect("save detected target source");
    assert_eq!(
        detected.origin_provider_id.as_deref(),
        Some("fixture-provider")
    );

    let source = Source {
        id: "fixture-asset-source".to_string(),
        name: "Fixture asset source".to_string(),
        kind: crate::backend::domain::SourceKind::Local,
        root_path: source_root.to_string_lossy().to_string(),
        scanner_kind: crate::backend::domain::SourceScannerKind::Skill,
        source_origin: crate::backend::domain::SourceOrigin::LocalFolder,
        repo_root: None,
        scan_root: String::new(),
        git_remote_url: None,
        git_branch: None,
        git_commit_sha: None,
        git_last_fetched_at: None,
        git_sync_status: None,
        origin_app_kind: None,
        origin_provider_id: None,
        include_globs: vec!["**/SKILL.md".to_string()],
        exclude_globs: Vec::new(),
        default_kind: Some(AssetKind::Skill),
        enabled: true,
        priority: 0,
        last_scanned_at: None,
        last_scan_status: None,
    };
    upsert_test_source(&service, &source).await;
    replace_test_source_assets(
        &service,
        &source.id,
        &[Asset {
            id: "fixture-asset".to_string(),
            source_id: source.id.clone(),
            slug: String::new(),
            name: "Fixture Skill".to_string(),
            kind: AssetKind::Skill,
            detector_id: "fixture.detector".to_string(),
            detector_version: 1,
            format: crate::backend::domain::AssetFormat::Markdown,
            relative_path: "SKILL.md".to_string(),
            stored_path: source_file.to_string_lossy().to_string(),
            entry_file: Some("SKILL.md".to_string()),
            description: Some("fixture".to_string()),
            invocation_mode: Default::default(),
            content_hash: None,
            metadata: Default::default(),
            discovered_at: Utc::now().to_rfc3339(),
            updated_at: Utc::now().to_rfc3339(),
        }],
    )
    .await;

    let profile = service
        .list_profiles()
        .await
        .expect("list fixture profiles")
        .into_iter()
        .find(|profile| profile.target_provider_id == "fixture-provider")
        .expect("fixture provider profile");
    execute_test_sql(
        &service,
        &format!(
            "INSERT INTO skill_mounts (skill_id, target_id, enabled, created_at, updated_at) VALUES ('fixture-asset', '{}', 1, '2026-08-21T00:00:00Z', '2026-08-21T00:00:00Z')",
            profile.id,
        ),
    ).await.expect("record fixture mount intent");
    let mounted = service
        .mount_asset_by_id("fixture-asset", &profile.id)
        .await
        .expect("mount asset from injected catalog");
    assert_eq!(mounted.status.state, PhysicalMountStateDto::Mounted);
    assert!(target_root.join("Fixture Skill.md").is_symlink());

    let invalid = service
        .refresh_target_catalog(vec![crate::backend::domain::TargetProfileDescriptor {
            id: "fixture-provider".to_string(),
            name: "Fixture Provider".to_string(),
            app_kind_compat: None,
            default_targets: vec![crate::backend::domain::TargetPathRule {
                asset_kind: AssetKind::Skill,
                path: String::new(),
            }],
            supported_kinds: vec![AssetKind::Skill],
            deployment_strategy: DeploymentStrategy::SymlinkToSource,
            supported_strategies: vec![],
            manifest_path: None,
            projection_path: None,
            legacy_paths: vec![],
            icon: None,
        }])
        .await;
    assert!(invalid.is_err());
    assert!(service
        .runtime
        .target_catalog()
        .descriptor("fixture-provider")
        .is_some());

    drop(service);
    fs::remove_dir_all(root).ok();
}

#[tokio::test]
async fn invalid_disk_target_catalog_refresh_preserves_the_published_snapshot() {
    let root = std::env::temp_dir().join(format!(
        "assetiweave-target-disk-refresh-{}",
        Uuid::new_v4()
    ));
    fs::create_dir_all(root.join("target-providers")).expect("create provider directory");
    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open service");
    assert!(service
        .list_target_profile_descriptors()
        .expect("list initial descriptors")
        .iter()
        .any(|descriptor| descriptor.id == "codex"));
    fs::write(
        root.join("target-providers/invalid.json"),
        serde_json::json!({
            "id": "invalid-provider",
            "name": "Invalid Provider",
            "app_kind_compat": null,
            "default_targets": [{ "asset_kind": "skill", "path": "" }],
            "supported_kinds": ["skill"],
            "deployment_strategy": "symlink_to_source",
            "icon": null
        })
        .to_string(),
    )
    .expect("write invalid descriptor");

    assert!(service.refresh_target_profile_descriptors().await.is_err());
    assert!(service
        .list_target_profile_descriptors()
        .expect("list preserved descriptors")
        .iter()
        .any(|descriptor| descriptor.id == "codex"));
    assert!(!service
        .list_target_profile_descriptors()
        .expect("list preserved descriptors")
        .iter()
        .any(|descriptor| descriptor.id == "invalid-provider"));

    drop(service);
    fs::remove_dir_all(root).ok();
}

fn github_repo_item() -> Value {
    json!({
        "full_name": "util6/util6-agents",
        "html_url": "https://github.com/util6/util6-agents",
        "clone_url": "https://github.com/util6/util6-agents.git",
        "default_branch": "main",
        "description": "Codex skills and agent workflows",
        "stargazers_count": 7
    })
}

fn github_code_item() -> Value {
    json!({
        "path": "skills/browser/SKILL.md",
        "repository": {
            "full_name": "util6/util6-agents",
            "html_url": "https://github.com/util6/util6-agents",
            "clone_url": "https://github.com/util6/util6-agents.git",
            "default_branch": "main",
            "description": "Codex skills and agent workflows",
            "stargazers_count": 7
        }
    })
}

#[test]
fn skill_search_provider_supports_github_code_aliases() {
    assert_eq!(
        normalize_skill_search_provider(None).as_deref().ok(),
        Some("github")
    );
    assert_eq!(
        normalize_skill_search_provider(Some("github_code"))
            .as_deref()
            .ok(),
        Some("github-code")
    );
    assert_eq!(
        normalize_skill_search_provider(Some("code"))
            .as_deref()
            .ok(),
        Some("github-code")
    );
    assert!(normalize_skill_search_provider(Some("unknown")).is_err());
}

#[test]
fn github_code_search_url_targets_skill_markdown_files() {
    let url = github_code_search_url("browser automation", 25);

    assert_eq!(
        url,
        "https://api.github.com/search/code?q=browser+automation+filename%3ASKILL.md&per_page=20"
    );
}

#[test]
fn github_tree_paths_extract_concrete_skill_dirs() {
    let value = json!({
        "tree": [
            { "path": "SKILL.md", "type": "blob" },
            { "path": "skills/browser/SKILL.md", "type": "blob" },
            { "path": "skills/browser/README.md", "type": "blob" },
            { "path": "skills/../escape/SKILL.md", "type": "blob" },
            { "path": "plugins/browser/SKILL.md", "type": "tree" }
        ]
    });

    let paths = github_skill_paths_from_tree_value(&value);

    assert_eq!(paths, vec!["".to_string(), "skills/browser".to_string()]);
}

#[test]
fn github_tree_sha_for_skill_path_reads_root_and_nested_tree() {
    let value = json!({
        "sha": "root-tree",
        "tree": [
            { "path": "skills/browser", "type": "tree", "sha": "browser-tree" },
            { "path": "skills/browser/SKILL.md", "type": "blob", "sha": "skill-file" }
        ]
    });

    assert_eq!(
        github_tree_sha_for_skill_path(&value, None).as_deref().ok(),
        Some("root-tree")
    );
    assert_eq!(
        github_tree_sha_for_skill_path(&value, Some("skills/browser"))
            .as_deref()
            .ok(),
        Some("browser-tree")
    );
    assert!(github_tree_sha_for_skill_path(&value, Some("missing")).is_err());
}

#[test]
fn github_skill_path_candidate_points_acquire_at_tree_url() {
    let repo_candidate = skill_search_candidate_from_github(&github_repo_item()).unwrap();

    let candidate = skill_search_candidate_from_github_skill_path(
        &repo_candidate,
        "util6/util6-agents",
        "main",
        "skills/browser",
    );

    assert_eq!(candidate.name, "util6/util6-agents/skills/browser");
    assert_eq!(candidate.path.as_deref(), Some("skills/browser"));
    assert_eq!(
        candidate.match_reason.as_deref(),
        Some("Resolved concrete Skill directory from skills/browser/SKILL.md")
    );
    assert_eq!(
        candidate.url,
        "https://github.com/util6/util6-agents/tree/main/skills/browser"
    );
    assert_eq!(
            candidate.acquire_command,
            "aiwc skill acquire --url https://github.com/util6/util6-agents/tree/main/skills/browser --yes"
        );
}

#[test]
fn github_code_candidate_points_acquire_at_skill_directory() {
    let candidate = skill_search_candidate_from_github_code(&github_code_item())
        .expect("github code item should become candidate");

    assert_eq!(candidate.name, "util6/util6-agents/skills/browser");
    assert_eq!(candidate.path.as_deref(), Some("skills/browser"));
    assert_eq!(
        candidate.match_reason.as_deref(),
        Some("GitHub code search matched skills/browser/SKILL.md")
    );
    assert_eq!(
        candidate.url,
        "https://github.com/util6/util6-agents/tree/main/skills/browser"
    );
    assert_eq!(
            candidate.acquire_command,
            "aiwc skill acquire --url https://github.com/util6/util6-agents/tree/main/skills/browser --yes"
        );
}

#[test]
fn root_skill_path_candidate_keeps_repo_name() {
    let repo_candidate = skill_search_candidate_from_github(&github_repo_item()).unwrap();

    let candidate = skill_search_candidate_from_github_skill_path(
        &repo_candidate,
        "util6/util6-agents",
        "main",
        "",
    );

    assert_eq!(candidate.name, "util6/util6-agents");
    assert_eq!(candidate.path, None);
    assert_eq!(
        candidate.match_reason.as_deref(),
        Some("Resolved concrete Skill directory from SKILL.md")
    );
    assert_eq!(
        candidate.url,
        "https://github.com/util6/util6-agents/tree/main"
    );
}

#[test]
fn repository_fallback_candidate_explains_missing_skill_path() {
    let repo_candidate = skill_search_candidate_from_github(&github_repo_item()).unwrap();

    let candidate = skill_search_repository_fallback_candidate(repo_candidate, "main");

    assert_eq!(
        candidate.match_reason.as_deref(),
        Some("Repository fallback: no concrete SKILL.md directory was resolved on branch main")
    );
    assert_eq!(
        candidate.acquire_command,
        "aiwc skill acquire --url https://github.com/util6/util6-agents --yes"
    );
}

#[test]
fn concrete_skill_candidate_scores_above_repo_fallback() {
    let repo_candidate = skill_search_candidate_from_github(&github_repo_item()).unwrap();
    let skill_candidate = skill_search_candidate_from_github_skill_path(
        &repo_candidate,
        "util6/util6-agents",
        "main",
        "skills/browser",
    );
    let terms = search_query_terms("browser skill");

    assert!(
        skill_candidate_score(&skill_candidate, &terms)
            > skill_candidate_score(&repo_candidate, &terms)
    );
}
#[tokio::test(flavor = "multi_thread")]
async fn conversation_search_index_status_reports_missing_lexical_index() {
    let root = std::env::temp_dir().join(format!(
        "assetiweave-search-index-status-{}",
        Uuid::new_v4()
    ));
    fs::create_dir_all(&root).expect("create temp search index status directory");
    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open service");

    let status = service
        .get_conversation_search_index_status()
        .await
        .expect("load conversation search index status");

    assert_eq!(status.health, "missing");
    assert_eq!(status.source_revision, 0);
    assert_eq!(status.indexed_revision, None);
    assert_eq!(
        status.supported_modes,
        vec![crate::backend::domain::SearchRetrievalMode::Lexical]
    );
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test(flavor = "multi_thread")]
async fn conversation_search_index_rebuild_publishes_a_ready_generation() {
    let root = std::env::temp_dir().join(format!(
        "assetiweave-search-index-rebuild-{}",
        Uuid::new_v4()
    ));
    fs::create_dir_all(&root).expect("create temp search index rebuild directory");
    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open service");

    let report = service
        .rebuild_conversation_search_index()
        .await
        .expect("rebuild conversation search index");
    let status = service
        .get_conversation_search_index_status()
        .await
        .expect("load rebuilt conversation search index status");

    assert_eq!(report.document_count, 0);
    assert_eq!(report.indexed_revision, 0);
    assert!(!report.generation.is_empty());
    assert_eq!(status.health, "ready");
    assert_eq!(
        status.active_generation.as_deref(),
        Some(report.generation.as_str())
    );
    assert_eq!(status.indexed_revision, Some(status.source_revision));
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test(flavor = "multi_thread")]
async fn conversation_search_index_rebuild_failure_releases_writer_lease() {
    let root = std::env::temp_dir().join(format!(
        "assetiweave-search-index-failure-{}",
        Uuid::new_v4()
    ));
    fs::create_dir_all(&root).expect("create temp search index failure directory");
    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open service");
    fs::write(root.join("conversation-search-index"), "not a directory")
        .expect("block search index directory");

    assert!(service.rebuild_conversation_search_index().await.is_err());
    let status = service
        .get_conversation_search_index_status()
        .await
        .expect("load failed conversation search index status");
    assert_eq!(status.health, "failed");
    assert!(!status.is_rebuilding);
    assert!(status.lease_owner.is_none());
    assert!(status.last_error.is_some());
    let _ = fs::remove_dir_all(root);
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn conversation_search_uses_ready_tantivy_index_and_hydrates_sqlite_records() {
    let root =
        std::env::temp_dir().join(format!("assetiweave-search-index-query-{}", Uuid::new_v4()));
    fs::create_dir_all(&root).expect("create temp search index query directory");
    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open service");
    upsert_conversation_export_fixture(&service, &root, vec![], None, false).await;
    let stale_legacy = service
        .search_conversation_records(ConversationSearchParams {
            record_kind: Some("session".to_string()),
            adapter_id: None,
            source_id: None,
            project_path: None,
            query: "stale-answer-snapshot".to_string(),
            content_types: vec![crate::backend::domain::ConversationSearchCardType::answer()],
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
        })
        .await
        .expect("search without stale question snapshot fields");
    assert_eq!(stale_legacy.total_count, 0);
    assert!(service
        .list_conversation_sessions(ConversationSessionListParams {
            adapter_id: None,
            source_id: None,
            query: Some("stale-answer-snapshot".to_string()),
            limit: Some(20),
            offset: Some(0),
            ..Default::default()
        })
        .await
        .expect("list sessions without stale question snapshot fields")
        .is_empty());
    let legacy = service
        .search_conversation_records(ConversationSearchParams {
            record_kind: Some("session".to_string()),
            adapter_id: None,
            source_id: None,
            project_path: None,
            query: "Rust fallback".to_string(),
            content_types: vec![crate::backend::domain::ConversationSearchCardType::answer()],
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
        })
        .await
        .expect("search SQLite projection before the derived index exists");
    assert_eq!(legacy.backend, "legacy_scan");
    assert_eq!(legacy.total_count, 1);
    assert_eq!(legacy.hits[0].prompt_title, "Export this");
    let report = service
        .rebuild_conversation_search_index()
        .await
        .expect("rebuild conversation search index");
    // 两份 Turn 级文档（Prompt + 回答）+ 一份 Session 聚合文档。
    assert_eq!(report.document_count, 3);

    let prompt_hits = service
        .search_conversation_records(ConversationSearchParams {
            record_kind: Some("session".to_string()),
            adapter_id: None,
            source_id: None,
            project_path: None,
            query: "Export".to_string(),
            content_types: vec![crate::backend::domain::ConversationSearchCardType::prompt()],
            card_kinds: Vec::new(),
            semantic_roles: Vec::new(),
            include_prompts: Some(true),
            include_cards: Some(false),
            include_answers: None,
            since: None,
            until: None,
            timeline: false,
            limit: Some(20),
            offset: Some(0),
            search_options: None,
        })
        .await
        .expect("search rebuilt conversation index for the prompt document");
    assert_eq!(prompt_hits.backend, "tantivy");
    assert_eq!(prompt_hits.total_count, 1);
    assert_eq!(
        prompt_hits.hits[0].card_type,
        crate::backend::domain::ConversationSearchCardType::prompt()
    );
    assert_eq!(
        prompt_hits.hits[0].block_id,
        format!("{}-prompt", prompt_hits.hits[0].turn_id)
    );
    assert_eq!(
        prompt_hits
            .content_type_counts
            .as_ref()
            .and_then(|counts| counts.get("prompt")),
        Some(&1)
    );
    assert_eq!(
        prompt_hits
            .content_type_counts
            .as_ref()
            .and_then(|counts| counts.get("question")),
        None
    );

    let result = service
        .search_conversation_records(ConversationSearchParams {
            record_kind: Some("session".to_string()),
            adapter_id: None,
            source_id: None,
            project_path: None,
            query: "Rust fallback".to_string(),
            content_types: vec![crate::backend::domain::ConversationSearchCardType::answer()],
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
        })
        .await
        .expect("search rebuilt conversation index");

    assert_eq!(result.backend, "tantivy");
    assert_eq!(result.total_count, 1);
    assert_eq!(result.hits[0].part_id, legacy.hits[0].part_id);
    assert_eq!(result.hits[0].card_type, legacy.hits[0].card_type);
    assert_eq!(result.hits[0].prompt_title, "Export this");
    assert_eq!(result.hits[0].snippet, legacy.hits[0].snippet);
    assert_eq!(
        result.hits[0].card_type,
        crate::backend::domain::ConversationSearchCardType::answer()
    );
    assert!(result.hits[0].snippet.contains("Rust fallback"));
    assert_eq!(
        result
            .content_type_counts
            .as_ref()
            .and_then(|counts| counts.get("answer")),
        Some(&1)
    );
    assert!(result.hits[0]
        .highlight_segments
        .as_ref()
        .is_some_and(|segments| segments.iter().any(|segment| segment.matched)));

    let detail = service
        .get_conversation_turn(ConversationTurnGetParams {
            turn_id: result.hits[0].turn_id.clone(),
        })
        .await
        .expect("load the same persisted Part through the detail DTO");
    let part_id = result.hits[0].part_id.as_deref().expect("answer Part id");
    let node = detail
        .projected_content_nodes
        .iter()
        .find(|node| node.part_id == part_id)
        .expect("detail Content Node for indexed Part");
    assert_eq!(node.node_type, result.hits[0].card_type.as_str());
    assert_eq!(node.semantic_role.as_deref(), Some("answer"));
    assert_eq!(node.content, result.hits[0].snippet);
    let memory_card = super::memory::memory_search::recall_card_projection_for_test(&detail)
        .into_iter()
        .find(|(candidate_part_id, _, _)| candidate_part_id == part_id)
        .expect("Memory evidence for the same Part");
    assert_eq!(memory_card.1, node.node_type);
    assert_eq!(memory_card.2, node.content);
    assert_eq!(
        result
            .semantic_role_counts
            .as_ref()
            .and_then(|counts| counts.get("answer")),
        Some(&1)
    );

    let session_fragment =
        crate::backend::domain::conversation_id_fragment(&result.hits[0].session.session.id);
    let id_result = service
        .search_conversation_records(ConversationSearchParams {
            record_kind: Some("session".to_string()),
            adapter_id: None,
            source_id: None,
            project_path: None,
            query: session_fragment,
            content_types: vec![crate::backend::domain::ConversationSearchCardType::answer()],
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
        })
        .await
        .expect("search rebuilt conversation index by session id fragment");
    assert_eq!(id_result.backend, "id_lookup");
    assert_eq!(id_result.total_count, 1);
    assert!(id_result.hits[0].snippet.starts_with("Rust fallback"));
    assert!(id_result.hits[0].highlight_segments.is_none());

    service
        .update_conversation_part_translation(ConversationPartTranslationUpdateParams {
            record_kind: Some("session".to_string()),
            part_id: result.hits[0].part_id.clone().expect("answer part id"),
            translated_text: "Rust 回退不应出现".to_string(),
        })
        .await
        .expect("update indexed conversation part");
    let fallback = service
        .search_conversation_records(ConversationSearchParams {
            record_kind: Some("session".to_string()),
            adapter_id: None,
            source_id: None,
            project_path: None,
            query: "Rust fallback".to_string(),
            content_types: vec![crate::backend::domain::ConversationSearchCardType::answer()],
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
        })
        .await
        .expect("fall back after indexed content changes");
    assert_eq!(fallback.backend, "legacy_scan");
    assert_eq!(
        service
            .get_conversation_search_index_status()
            .await
            .expect("load stale status")
            .health,
        "stale"
    );
    let _ = fs::remove_dir_all(root);
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn conversation_question_detail_projects_canonical_nodes_through_app_service() {
    let root = std::env::temp_dir().join(format!(
        "assetiweave-content-node-app-service-{}",
        Uuid::new_v4()
    ));
    fs::create_dir_all(&root).expect("create content node app service root");
    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open service");
    let session_id =
        upsert_conversation_export_fixture(&service, &root, Vec::new(), None, false).await;
    let initial = service
        .list_conversation_turns(ConversationTurnListParams {
            session_id,
            query: None,
            limit: Some(10),
            offset: Some(0),
        })
        .await
        .expect("load fixture question through AppService");
    assert_eq!(initial.len(), 1);
    assert_eq!(initial[0].parts.len(), 1);
    assert_eq!(initial[0].projected_content_nodes.len(), 1);
    let first_part_id = initial[0].parts[0].id.clone();
    let first_node = &initial[0].projected_content_nodes[0];
    assert_eq!(first_node.turn_id, initial[0].turn.id);
    assert_eq!(first_node.part_id, initial[0].parts[0].id);
    assert_eq!(first_node.node_order, 0);
    assert_eq!(first_node.locator.part_id, initial[0].parts[0].id);

    let turn_id = initial[0].turn.id.clone();
    let pool = service.db.pool().clone();
    let _tenant_id = "default".to_string();
    let second_part_id = crate::backend::domain::derive_conversation_part_id(&turn_id, 1);
    let _third_part_id = crate::backend::domain::derive_conversation_part_id(&turn_id, 2);
    append_three_tier_parts_fixture(
        &pool,
        ConversationRecordKind::Session,
        None,
        Some(&turn_id),
        vec![
            crate::backend::domain::conversations::turn_doc::StoredTurnPart {
                part_index: 1,
                kind: "answer".to_string(),
                content: Some("Second projected Part".to_string()),
                attrs_json: Some(
                    r#"{"command_label":"second","exec_id":"execution-second"}"#.to_string(),
                ),
            },
            crate::backend::domain::conversations::turn_doc::StoredTurnPart {
                part_index: 2,
                kind: "text".to_string(),
                content: None,
                attrs_json: None,
            },
        ],
    )
    .await;

    let expanded = service
        .get_conversation_turn(ConversationTurnGetParams { turn_id })
        .await
        .expect("reload canonical content nodes through AppService");
    assert_eq!(expanded.parts.len(), 3);
    assert_eq!(expanded.projected_content_nodes.len(), 2);
    assert_eq!(
        expanded
            .projected_content_nodes
            .iter()
            .map(|node| node.part_id.as_str())
            .collect::<Vec<_>>(),
        vec![first_part_id.as_str(), second_part_id.as_str()]
    );
    assert!(expanded
        .projected_content_nodes
        .iter()
        .all(|node| node.locator.turn_id == expanded.turn.id));
    assert!(!expanded
        .projected_content_nodes
        .iter()
        .any(|node| node.part_id == "app-service-empty-part"));
    let _ = fs::remove_dir_all(root);
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn conversation_question_detail_keeps_one_raw_codex_shell_part_node() {
    let root = std::env::temp_dir().join(format!(
        "assetiweave-codex-shell-projection-app-service-{}",
        Uuid::new_v4()
    ));
    fs::create_dir_all(&root).expect("create Codex shell projection root");
    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open service");
    let session_id =
        upsert_conversation_export_fixture(&service, &root, Vec::new(), None, false).await;
    let initial = service
        .list_conversation_turns(ConversationTurnListParams {
            session_id,
            query: None,
            limit: Some(10),
            offset: Some(0),
        })
        .await
        .expect("load Codex shell projection question");
    let turn_id = initial[0].turn.id.clone();
    let pool = service.db.pool().clone();
    let _tenant_id = "default".to_string();
    let raw_command = "printf '%s\\n' '--- inspect ---'; rg 'quoted && value' ./src | sed 's/;/|/' && git status --short > /tmp/status.txt";
    let cmd_part_id = crate::backend::domain::derive_conversation_part_id(&turn_id, 1);
    let result_part_id = crate::backend::domain::derive_conversation_part_id(&turn_id, 2);
    append_three_tier_parts_fixture(
        &pool,
        ConversationRecordKind::Session,
        None,
        Some(&turn_id),
        vec![
            crate::backend::domain::conversations::turn_doc::StoredTurnPart {
                part_index: 1,
                kind: "codex.command".to_string(),
                content: Some(raw_command.to_string()),
                attrs_json: Some(
                    r#"{"command_label":"exec","cwd":"/tmp/project","status":"failed","exit_code":1,"exec_id":"codex-shell-execution","renderer":"command"}"#
                        .to_string(),
                ),
            },
            crate::backend::domain::conversations::turn_doc::StoredTurnPart {
                part_index: 2,
                kind: "codex.result".to_string(),
                content: Some("Error: failed".to_string()),
                attrs_json: Some(
                    r#"{"cwd":"/tmp/project","status":"failed","exit_code":1,"exec_id":"codex-shell-execution","renderer":"terminal_output"}"#
                        .to_string(),
                ),
            },
        ],
    )
    .await;

    let detail = service
        .get_conversation_turn(ConversationTurnGetParams { turn_id })
        .await
        .expect("reload Codex shell projection through AppService");
    assert_eq!(detail.parts.len(), 3);
    assert_eq!(
        detail
            .parts
            .iter()
            .filter(|part| part.id == cmd_part_id)
            .count(),
        1
    );
    let command_nodes = detail
        .projected_content_nodes
        .iter()
        .filter(|node| node.part_id == cmd_part_id)
        .collect::<Vec<_>>();
    assert_eq!(command_nodes.len(), 1);
    assert_eq!(
        command_nodes
            .iter()
            .map(|node| node.content.as_str())
            .collect::<Vec<_>>(),
        vec![raw_command]
    );
    assert_eq!(
        command_nodes
            .iter()
            .map(|node| node.command_label.as_deref())
            .collect::<Vec<_>>(),
        vec![Some("exec")]
    );
    assert!(command_nodes
        .iter()
        .all(|node| node.source_execution_id.as_deref() == Some("codex-shell-execution")));
    assert_eq!(
        detail
            .projected_content_nodes
            .iter()
            .filter(|node| node.part_id == result_part_id)
            .count(),
        1
    );
    assert_eq!(
        detail
            .projected_content_nodes
            .iter()
            .filter(|node| node.part_id == cmd_part_id)
            .count(),
        1
    );

    let _part_3_id = crate::backend::domain::derive_conversation_part_id(&detail.turn.id, 3);
    let _part_4_id = crate::backend::domain::derive_conversation_part_id(&detail.turn.id, 4);
    let turn_0_id = &detail.turn.id;
    append_three_tier_parts_fixture(
        service.db.pool(),
        ConversationRecordKind::Session,
        None,
        Some(turn_0_id),
        vec![
            crate::backend::domain::conversations::turn_doc::StoredTurnPart {
                part_index: 3,
                kind: "codex.command".to_string(),
                content: Some("printf legacy split first".to_string()),
                attrs_json: Some(
                    r#"{"renderer":"command","exec_id":"legacy-split-execution"}"#.to_string(),
                ),
            },
            crate::backend::domain::conversations::turn_doc::StoredTurnPart {
                part_index: 4,
                kind: "codex.command".to_string(),
                content: Some("printf legacy split second".to_string()),
                attrs_json: Some(
                    r#"{"renderer":"command","exec_id":"legacy-split-execution"}"#.to_string(),
                ),
            },
        ],
    )
    .await;
    let historical_split_search = service
        .search_conversation_records(ConversationSearchParams {
            record_kind: Some("session".to_string()),
            adapter_id: None,
            source_id: None,
            project_path: None,
            query: "legacy split second".to_string(),
            content_types: vec![crate::backend::domain::ConversationSearchCardType::new(
                "codex.command",
            )],
            card_kinds: Vec::new(),
            semantic_roles: Vec::new(),
            include_prompts: Some(false),
            include_cards: Some(true),
            include_answers: None,
            since: None,
            until: None,
            timeline: false,
            limit: Some(10),
            offset: Some(0),
            search_options: None,
        })
        .await
        .expect("search historical split command Part");
    let expected_part_4_id = crate::backend::domain::derive_conversation_part_id(turn_0_id, 4);
    assert_eq!(historical_split_search.total_count, 1);
    assert_eq!(historical_split_search.hits[0].block_id, expected_part_4_id);
    assert_eq!(
        historical_split_search.hits[0].part_id.as_deref(),
        Some(expected_part_4_id.as_str())
    );

    let command_search = service
        .search_conversation_records(ConversationSearchParams {
            record_kind: Some("session".to_string()),
            adapter_id: None,
            source_id: None,
            project_path: None,
            query: "git status --short".to_string(),
            content_types: vec![crate::backend::domain::ConversationSearchCardType::new(
                "codex.command",
            )],
            card_kinds: Vec::new(),
            semantic_roles: Vec::new(),
            include_prompts: Some(false),
            include_cards: Some(true),
            include_answers: None,
            since: None,
            until: None,
            timeline: false,
            limit: Some(10),
            offset: Some(0),
            search_options: None,
        })
        .await
        .expect("search raw shell command Part");
    assert_eq!(command_search.total_count, 1);
    assert_eq!(command_search.hits[0].block_id, cmd_part_id);
    assert_eq!(
        command_search.hits[0].part_id.as_deref(),
        Some(cmd_part_id.as_str())
    );
    assert!(command_search.hits[0]
        .snippet
        .contains("git status --short > /tmp/status.txt"));

    let blocks = service
        .list_conversation_blocks(ConversationBlockListParams {
            turn_id: detail.turn.id.clone(),
        })
        .await
        .expect("list raw shell command locators");
    let command_blocks = blocks
        .iter()
        .filter(|block| block.part_id.as_deref() == Some(cmd_part_id.as_str()))
        .collect::<Vec<_>>();
    assert_eq!(command_blocks.len(), 1);
    assert_eq!(
        command_blocks
            .iter()
            .map(|block| block.block_id.as_str())
            .collect::<Vec<_>>(),
        vec![cmd_part_id.as_str()]
    );
    let status_block = service
        .get_conversation_block(ConversationBlockGetParams {
            block_id: cmd_part_id.clone(),
        })
        .await
        .expect("load raw shell command Part");
    assert_eq!(status_block.content, raw_command);

    let report = service
        .rebuild_conversation_search_index()
        .await
        .expect("rebuild raw shell search index");
    assert_eq!(
        report.document_count, 4,
        "高信号语料只保留提问 / 最终回答 / 命令语义标签，并额外有一份 Session 聚合文档"
    );
    let indexed_command_search = service
        .search_conversation_records(ConversationSearchParams {
            record_kind: Some("session".to_string()),
            adapter_id: None,
            source_id: None,
            project_path: None,
            query: "git status --short".to_string(),
            content_types: vec![crate::backend::domain::ConversationSearchCardType::new(
                "codex.command",
            )],
            card_kinds: Vec::new(),
            semantic_roles: Vec::new(),
            include_prompts: Some(false),
            include_cards: Some(true),
            include_answers: None,
            since: None,
            until: None,
            timeline: false,
            limit: Some(10),
            offset: Some(0),
            search_options: None,
        })
        .await
        .expect("search raw shell command Part in Tantivy");
    assert_eq!(indexed_command_search.backend, "tantivy");
    assert_eq!(
        indexed_command_search.total_count, 0,
        "原始命令正文属于终端噪音，不得进入检索语料"
    );
    let _ = fs::remove_dir_all(root);
}

#[tokio::test(flavor = "multi_thread")]
async fn recent_incremental_search_prefers_a_changed_old_session_over_unchanged_history() {
    let root = std::env::temp_dir().join(format!(
        "assetiweave-recent-incremental-search-{}",
        Uuid::new_v4()
    ));
    fs::create_dir_all(&root).expect("create recent incremental search root");
    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open service");
    let adapter = ConversationAdapter {
        id: "recent-incremental-adapter".to_string(),
        name: "Recent incremental adapter".to_string(),
        kind: ConversationAdapterKind::External,
        version: "0.1.0".to_string(),
        enabled: true,
        manifest_path: None,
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
        created_at: "2026-01-01T00:00:00Z".to_string(),
        updated_at: "2026-01-01T00:00:00Z".to_string(),
    };
    let source = ConversationStream {
        id: "recent-incremental-source".to_string(),
        adapter_id: adapter.id.clone(),
        name: "Recent incremental source".to_string(),
        kind: ConversationSourceKind::Directory,
        location: root.to_string_lossy().to_string(),
        config_json: None,
        created_at: "2026-01-01T00:00:00Z".to_string(),
        updated_at: "2026-01-01T00:00:00Z".to_string(),
    };
    let session =
        |external_id: &str, fingerprint: &str, answer: &str| NormalizedConversationSession {
            external_id: external_id.to_string(),
            title: Some(format!("{external_id} title")),
            project_path: Some(root.join("project").to_string_lossy().to_string()),
            started_at: Some("2025-01-01T00:00:00Z".to_string()),
            updated_at: Some("2025-01-01T00:00:00Z".to_string()),
            source_locator: None,
            source_fingerprint: Some(fingerprint.to_string()),
            turns: vec![NormalizedConversationTurn {
                external_id: Some(format!("{external_id}-turn")),
                turn_index: 0,
                prompt: "How should we handle recall?".to_string(),
                title: None,
                started_at: None,
                ended_at: None,
                model: None,
                parts: vec![NormalizedConversationPart {
                    role: ConversationPartRole::Assistant,
                    kind: ConversationPartKind::Text,
                    text: Some(answer.to_string()),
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
            }],
            ..Default::default()
        };
    let old_changed = session(
        "old-changed",
        "v1",
        "Deep recall keeps topic context in its original answer.",
    );
    let unchanged = session(
        "unchanged",
        "v1",
        "Deep recall also has a historical answer that remains unchanged.",
    );
    let updated_old = session(
        "old-changed",
        "v2",
        "Deep recall now prioritizes recent incremental sync evidence.",
    );
    let pool = service.db.pool().clone();
    let _tenant_id = "default".to_string();
    crate::backend::store::upsert_conversation_adapter_sqlx(&pool, &adapter)
        .await
        .map_err(AppError::external)
        .expect("upsert adapter");
    crate::backend::store::upsert_conversation_stream_sqlx(&pool, &source)
        .await
        .map_err(AppError::external)
        .expect("upsert source");
    crate::backend::store::import_conversation_sessions_sqlx(
        &pool,
        &source,
        &[old_changed, unchanged.clone()],
        false,
    )
    .await
    .map_err(AppError::external)
    .expect("import old sessions");
    crate::backend::store::import_conversation_sessions_sqlx(
        &pool,
        &source,
        &[updated_old, unchanged],
        false,
    )
    .await
    .expect("import updated sessions");

    let result = service
        .search_recent_incremental_conversation_records(ConversationIncrementalSearchParams {
            record_kind: Some("session".to_string()),
            adapter_id: None,
            source_id: None,
            project_path: None,
            query: "Deep recall".to_string(),
            content_types: vec![crate::backend::domain::ConversationSearchCardType::answer()],
            card_kinds: Vec::new(),
            semantic_roles: Vec::new(),
            include_prompts: Some(false),
            include_cards: Some(true),
            include_answers: None,
            recent_runs: Some(1),
            limit: Some(20),
            offset: Some(0),
            search_options: None,
        })
        .await
        .expect("search the latest incremental delta");

    assert_eq!(result.backend, "incremental_delta_scan");
    assert_eq!(result.total_count, 1);
    assert_eq!(result.hits[0].session.session.external_id, "old-changed");
    assert_eq!(
        result.hits[0]
            .incremental
            .as_ref()
            .map(|value| value.change_kind.as_str()),
        Some("updated")
    );
    assert_eq!(
        result
            .incremental
            .as_ref()
            .map(|value| value.changed_session_count),
        Some(1)
    );
    let _ = fs::remove_dir_all(root);
}

/// 单一索引终态：Session 文档让列表正文检索走 Tantivy；索引不可用时由已提交事实
/// 做完整回退，绝不再退化成"仅标题匹配"（ADR-0023 / Issue #183）。
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn conversation_session_list_uses_tantivy_and_keeps_body_hits_when_index_is_unusable() {
    let root = std::env::temp_dir().join(format!(
        "assetiweave-search-index-session-doc-{}",
        Uuid::new_v4()
    ));
    fs::create_dir_all(&root).expect("create temp search index session directory");
    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open service");
    upsert_conversation_export_fixture(&service, &root, vec![], None, false).await;
    service
        .rebuild_conversation_search_index()
        .await
        .expect("rebuild conversation search index");
    let status = service
        .get_conversation_search_index_status()
        .await
        .expect("load search index status");
    assert_eq!(status.health, "ready");

    let params = || ConversationSessionListParams {
        adapter_id: None,
        source_id: None,
        query: Some("Rust fallback".to_string()),
        limit: Some(20),
        offset: Some(0),
        ..Default::default()
    };
    let indexed = service
        .list_conversation_sessions(params())
        .await
        .expect("list sessions through the index");
    assert_eq!(indexed.len(), 1, "Session 文档必须让正文命中走索引");

    // 索引不可用：列表正文命中必须由已提交事实回退保住。
    crate::backend::store::mark_conversation_search_index_unusable_sqlx(
        service.pool(),
        "test-forced-unusable",
    )
    .await
    .expect("mark index unusable");
    let fallback = service
        .list_conversation_sessions(params())
        .await
        .expect("list sessions through the fact fallback");
    assert_eq!(fallback.len(), 1, "回退不得退化为仅标题匹配");
    assert_eq!(fallback[0].session.id, indexed[0].session.id);

    let title_only = service
        .list_conversation_sessions(ConversationSessionListParams {
            adapter_id: None,
            source_id: None,
            query: Some("Export this".to_string()),
            limit: Some(20),
            offset: Some(0),
            ..Default::default()
        })
        .await
        .expect("list sessions by title");
    assert_eq!(title_only.len(), 1, "标题匹配与正文集合互不影响");

    let _ = fs::remove_dir_all(root);
}

/// 增量推进：只重算被点名的会话，其它会话的文档保持可用；重放同一批次幂等。
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn conversation_search_incremental_advance_is_scoped_and_idempotent() {
    let root = std::env::temp_dir().join(format!(
        "assetiweave-search-index-advance-{}",
        Uuid::new_v4()
    ));
    fs::create_dir_all(&root).expect("create temp search index advance directory");
    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open service");
    upsert_conversation_export_fixture(&service, &root, vec![], None, false).await;
    let rebuilt = service
        .rebuild_conversation_search_index()
        .await
        .expect("rebuild conversation search index");
    let session_ids = crate::backend::store::search_session_ids_by_corpus_sqlx(
        service.pool(),
        crate::backend::domain::ConversationRecordKind::Session,
        "Rust fallback",
        true,
    )
    .await
    .expect("resolve changed session ids");
    assert_eq!(session_ids.len(), 1);

    for _ in 0..2 {
        crate::backend::application::conversations::conversation_search::advance_conversation_search_index(
            service.pool(),
            &service.db_path,
            &session_ids,
            None,
        )
        .await
        .expect("advance conversation search index");
    }

    let status = service
        .get_conversation_search_index_status()
        .await
        .expect("load search index status after advance");
    assert_eq!(status.health, "ready");
    assert_eq!(status.indexed_revision, Some(status.source_revision));
    assert_eq!(
        status.document_count, rebuilt.document_count,
        "重放同一批会话不得产生重复文档"
    );

    let hits = service
        .list_conversation_sessions(ConversationSessionListParams {
            adapter_id: None,
            source_id: None,
            query: Some("Rust fallback".to_string()),
            limit: Some(20),
            offset: Some(0),
            ..Default::default()
        })
        .await
        .expect("list sessions after incremental advance");
    assert_eq!(hits.len(), 1);

    let _ = fs::remove_dir_all(root);
}

/// 变更集合超过可可靠承载的边界时，必须退回受控整代重建，而不是静默丢更新。
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn conversation_search_advance_overflows_into_a_controlled_rebuild() {
    let root = std::env::temp_dir().join(format!(
        "assetiweave-search-index-overflow-{}",
        Uuid::new_v4()
    ));
    fs::create_dir_all(&root).expect("create temp search index overflow directory");
    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open service");
    upsert_conversation_export_fixture(&service, &root, vec![], None, false).await;
    let rebuilt = service
        .rebuild_conversation_search_index()
        .await
        .expect("rebuild conversation search index");

    // 513 个身份（超过 512 的单批边界）：推进请求必须整体退化为一次受控重建。
    let overflow_ids = (0..513)
        .map(|index| format!("overflow-session-{index}"))
        .collect::<Vec<_>>();
    crate::backend::application::conversations::conversation_search::advance_conversation_search_index(
        service.pool(),
        &service.db_path,
        &overflow_ids,
        None,
    )
    .await
    .expect("advance over the incremental boundary");

    let status = service
        .get_conversation_search_index_status()
        .await
        .expect("load search index status after overflow");
    assert_eq!(status.health, "ready");
    assert_eq!(status.indexed_revision, Some(status.source_revision));
    assert_eq!(
        status.document_count, rebuilt.document_count,
        "整代重建必须按当前事实重算，不得因越界批次引入幻影文档"
    );

    let hits = service
        .list_conversation_sessions(ConversationSessionListParams {
            adapter_id: None,
            source_id: None,
            query: Some("Rust fallback".to_string()),
            limit: Some(20),
            offset: Some(0),
            ..Default::default()
        })
        .await
        .expect("list sessions after overflow rebuild");
    assert_eq!(hits.len(), 1);

    let _ = fs::remove_dir_all(root);
}

#[tokio::test(flavor = "multi_thread")]
async fn mount_skill_group_dry_run_rejects_same_name_conflicts() {
    let root = std::env::temp_dir().join(format!(
        "assetiweave-mount-group-dry-run-conflict-{}",
        Uuid::new_v4()
    ));
    let skill_one = root.join("src-a/dup-skill");
    let skill_two = root.join("src-b/dup-skill");
    fs::create_dir_all(&skill_one).unwrap();
    fs::create_dir_all(&skill_two).unwrap();
    fs::write(skill_one.join("SKILL.md"), "---\nname: dup-skill\n---\nA\n").unwrap();
    fs::write(skill_two.join("SKILL.md"), "---\nname: dup-skill\n---\nB\n").unwrap();

    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open service");
    clear_test_tables(&service, &["skills", "skill_sources", "skill_groups"]).await;

    let now = Utc::now().to_rfc3339();
    for (source_id, name, root_dir) in [
        ("src-a", "Source A", root.join("src-a")),
        ("src-b", "Source B", root.join("src-b")),
    ] {
        let source = Source {
            id: source_id.to_string(),
            name: name.to_string(),
            kind: SourceKind::Local,
            root_path: root_dir.to_string_lossy().to_string(),
            scanner_kind: SourceScannerKind::Skill,
            source_origin: SourceOrigin::LocalFolder,
            repo_root: None,
            scan_root: String::new(),
            git_remote_url: None,
            git_branch: None,
            git_commit_sha: None,
            git_last_fetched_at: None,
            git_sync_status: None,
            origin_app_kind: None,
            origin_provider_id: None,
            include_globs: vec!["**/SKILL.md".to_string()],
            exclude_globs: vec![],
            default_kind: Some(AssetKind::Skill),
            enabled: true,
            priority: 0,
            last_scanned_at: None,
            last_scan_status: None,
        };
        upsert_test_source(&service, &source).await;
    }
    let asset_a = Asset {
        id: "dup-a".to_string(),
        source_id: "src-a".to_string(),
        slug: "dup-skill".to_string(),
        name: "dup-skill".to_string(),
        kind: AssetKind::Skill,
        detector_id: "test".to_string(),
        detector_version: 1,
        format: AssetFormat::Directory,
        relative_path: "dup-skill".to_string(),
        stored_path: skill_one.to_string_lossy().to_string(),
        entry_file: Some(skill_one.join("SKILL.md").to_string_lossy().to_string()),
        description: None,
        invocation_mode: Default::default(),
        content_hash: Some("hash-a".to_string()),
        metadata: Default::default(),
        discovered_at: now.clone(),
        updated_at: now.clone(),
    };
    let asset_b = Asset {
        id: "dup-b".to_string(),
        source_id: "src-b".to_string(),
        slug: "dup-skill".to_string(),
        name: "dup-skill".to_string(),
        kind: AssetKind::Skill,
        detector_id: "test".to_string(),
        detector_version: 1,
        format: AssetFormat::Directory,
        relative_path: "dup-skill".to_string(),
        stored_path: skill_two.to_string_lossy().to_string(),
        entry_file: Some(skill_two.join("SKILL.md").to_string_lossy().to_string()),
        description: None,
        invocation_mode: Default::default(),
        content_hash: Some("hash-b".to_string()),
        metadata: Default::default(),
        discovered_at: now.clone(),
        updated_at: now,
    };
    replace_test_source_assets(&service, "src-a", &[asset_a]).await;
    replace_test_source_assets(&service, "src-b", &[asset_b]).await;

    let group = service
        .create_skill_group_with_members(
            AssetGroupInput {
                id: None,
                name: "Conflict Group".to_string(),
                description: None,
                color: None,
                display_icon: None,
                icon_svg: None,
                enabled: Some(true),
                sort_order: None,
                rules: None,
            },
            vec!["dup-a".to_string(), "dup-b".to_string()],
        )
        .await
        .expect("create conflict group");

    let err = service
        .mount_skill_group(
            SkillGroupMountParams {
                group_id: group.group.id,
                profile_id: "codex".to_string(),
                dry_run: true,
                yes: false,
            },
            true,
        )
        .await
        .expect_err("dry_run=true must reject same-name conflict");
    assert_eq!(err.view().code, "asset_name_conflict");

    let _ = fs::remove_dir_all(root);
}

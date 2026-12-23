use crate::model::ConversationSyncMode;
#[cfg(test)]
use crate::test_harness::AppService;

use crate::params::{
    ConversationBlockGetParams, ConversationBlockListParams, ConversationDataAuditParams,
    ConversationDataRepairParams, ConversationDataRollbackParams,
    ConversationIncrementalSearchParams, ConversationSearchParams, ConversationSessionExportParams,
    ConversationSessionListParams, ConversationSyncParams, ConversationTurnGetParams,
    ConversationTurnListParams,
};
use asset_core::contracts::{AppError, AppResult};
use chrono::Utc;
use serde_json::Value;
use std::path::{Path, PathBuf};
use uuid::Uuid;

use crate::model::{
    ConversationAdapter, ConversationAdapterKind, ConversationAdapterTrustState,
    ConversationPartKind, ConversationPartRole, ConversationRecordKind, ConversationSourceKind,
    ConversationStream, NormalizedConversationPart, NormalizedConversationSession,
    NormalizedConversationTurn,
};
use sqlx::AssertSqlSafe;
use std::fs;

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
    crate::adapters::adapters::upsert_conversation_adapter_sqlx(&pool, &legacy_adapter)
        .await
        .expect("save legacy conversation adapter");
    // Enablement is read from plugin_enablements per call; no catalog refresh needed.

    let projections = service
        .project_conversation_command_parts(
            crate::adapters::runner::ConversationCommandProjectionParams {
                adapter_id: "legacy-command-adapter".to_string(),
                parts: vec![crate::adapters::runner::ConversationCommandProjectionPart {
                    part_id: "legacy-command-part".to_string(),
                    command: "printf '%s\\n' '--- tests ---' && pnpm test".to_string(),
                    command_label: None,
                }],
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
    crate::adapters::adapters::upsert_conversation_adapter_sqlx(&pool, &unavailable_adapter)
        .await
        .expect("save unavailable conversation adapter");
    // Enablement is read from plugin_enablements per call; no catalog refresh needed.

    let projections = service
        .project_conversation_command_parts(
            crate::adapters::runner::ConversationCommandProjectionParams {
                adapter_id: "unavailable-command-adapter".to_string(),
                parts: vec![crate::adapters::runner::ConversationCommandProjectionPart {
                    part_id: "unavailable-command-part".to_string(),
                    command: "printf '%s\\n' '--- tests ---' && pnpm test".to_string(),
                    command_label: None,
                }],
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

    asset_core::db::checkpoint_database_wal_sqlx(service.db.pool())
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
    let hash = crate::adapters::runner::external::validate_external_adapter_manifest(
        &manifest_path.to_string_lossy(),
    )
    .map(|validation| validation.content_hash)
    .unwrap_or_else(|_| {
        // 没有可执行脚本的占位清单（`{}`）无法运行，只需要一个稳定指纹。
        crate::adapters::runner::io_utils::hash_file(manifest_path)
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
    crate::adapters::adapters::upsert_conversation_adapter_sqlx(pool, &adapter)
        .await
        .map_err(AppError::external)
        .expect("upsert adapter");
    service
        .declare_adapter_plugin_enabled(&adapter.id)
        .await
        .expect("declare fixture adapter enabled");
    crate::storage::upsert_conversation_stream_sqlx(pool, &source)
        .await
        .map_err(AppError::external)
        .expect("upsert source");
    let sessions = if web_record {
        crate::storage::import_web_record_sessions_sqlx(pool, &source, &[session], false)
            .await
            .map_err(AppError::external)
            .expect("import web record sessions");
        crate::storage::list_web_record_sessions_sqlx(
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
        crate::storage::import_conversation_sessions_sqlx(pool, &source, &[session], false)
            .await
            .map_err(AppError::external)
            .expect("import conversation sessions");
        crate::storage::list_conversation_sessions_sqlx(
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
    let detail = crate::storage::load_conversation_session_detail_sqlx(pool, session_id)
        .await
        .map_err(|error| error.to_string())
        .expect("load detail");
    crate::adapters::adapters::load_conversation_adapter_sqlx(pool, &detail.session.adapter_id)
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
                content_types: vec![crate::model::ConversationSearchCardType::prompt()],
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
        let (sid_bytes, _) = crate::model::id::parse_canonical_session_id_parts(&session_id)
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
        let turn_id = crate::model::id::derive_turn_id(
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
                    content_filter: crate::model::ConversationExportContentFilter::default(),
                    format: crate::model::ConversationExportFormat::Raw,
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
                    content_filter: crate::model::ConversationExportContentFilter::default(),
                    format: crate::model::ConversationExportFormat::Raw,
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
                    content_filter: crate::model::ConversationExportContentFilter::default(),
                    format: crate::model::ConversationExportFormat::Raw,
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
                    content_filter: crate::model::ConversationExportContentFilter::default(),
                    format: crate::model::ConversationExportFormat::Raw,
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
            content_filter: crate::model::ConversationExportContentFilter::default(),
            format: crate::model::ConversationExportFormat::Rendered,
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
    let (session_bytes, _) = crate::model::id::parse_canonical_session_id_parts(&session_id)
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
    let (session_bytes, _) = crate::model::id::parse_canonical_session_id_parts(&session_id)
        .expect("canonical session id");
    let source_id: String =
        sqlx::query_scalar("SELECT source_id FROM conversation_sessions WHERE session_id = ?1")
            .bind(session_bytes.as_slice())
            .fetch_one(service.db.pool())
            .await
            .unwrap();

    let task_runtime = service.runtime.task_runtime();
    let spec =
        asset_core::tasks::TaskSpec::new(asset_core::tasks::TaskKind::ConversationSync, None)
            .with_tenant_id("default");
    let outcome = task_runtime.register_external(spec).unwrap();
    let task_id = match outcome {
        asset_core::tasks::ExternalRegistrationOutcome::Started(s) => s.task_id,
        asset_core::tasks::ExternalRegistrationOutcome::Existing(s) => s.task_id,
        asset_core::tasks::ExternalRegistrationOutcome::Conflict(s) => s.task_id,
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
        assert_eq!(stage.status, asset_core::tasks::StageStatus::Succeeded);
    }
    let price_stage = snapshot
        .stages
        .iter()
        .find(|stage| stage.id == asset_core::tasks::stages::PRICE_USAGE_MODELS)
        .expect("pricing stage is declared");
    assert_eq!(
        price_stage.status,
        asset_core::tasks::StageStatus::Succeeded
    );
    assert_eq!(
        snapshot.outcome,
        Some(asset_core::tasks::TaskOutcome::Success)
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
    crate::adapters::adapters::upsert_conversation_adapter_sqlx(pool, &adapter)
        .await
        .unwrap();
    service
        .declare_adapter_plugin_enabled(&adapter.id)
        .await
        .unwrap();
    crate::storage::upsert_conversation_stream_sqlx(pool, &source)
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
    crate::adapters::adapters::upsert_conversation_adapter_sqlx(pool, &adapter)
        .await
        .unwrap();
    service
        .declare_adapter_plugin_enabled(&adapter.id)
        .await
        .unwrap();
    crate::storage::upsert_conversation_stream_sqlx(pool, &source)
        .await
        .unwrap();

    let task_runtime = service.runtime.task_runtime();
    let spec =
        asset_core::tasks::TaskSpec::new(asset_core::tasks::TaskKind::ConversationSync, None)
            .with_tenant_id("default");
    let outcome = task_runtime.register_external(spec).unwrap();
    let task_id = match outcome {
        asset_core::tasks::ExternalRegistrationOutcome::Started(s) => s.task_id,
        asset_core::tasks::ExternalRegistrationOutcome::Existing(s) => s.task_id,
        asset_core::tasks::ExternalRegistrationOutcome::Conflict(s) => s.task_id,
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
        Some(asset_core::tasks::TaskOutcome::PartialSuccess)
    );

    let sync_stage = snapshot
        .stages
        .iter()
        .find(|s| s.id.ends_with(":sync"))
        .expect("sync stage exists");
    assert_eq!(
        sync_stage.status,
        asset_core::tasks::StageStatus::PartialSuccess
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
    crate::adapters::adapters::upsert_conversation_adapter_sqlx(pool, &adapter)
        .await
        .unwrap();
    service
        .declare_adapter_plugin_enabled(&adapter.id)
        .await
        .unwrap();
    crate::storage::upsert_conversation_stream_sqlx(pool, &source)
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
    crate::adapters::adapters::upsert_conversation_adapter_sqlx(pool, &adapter)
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
    crate::adapters::adapters::upsert_conversation_adapter_sqlx(pool, &adapter)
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
            content_filter: crate::model::ConversationExportContentFilter::default(),
            format: crate::model::ConversationExportFormat::Rendered,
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
            content_filter: crate::model::ConversationExportContentFilter::default(),
            format: crate::model::ConversationExportFormat::Rendered,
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
            content_filter: crate::model::ConversationExportContentFilter::default(),
            format: crate::model::ConversationExportFormat::Rendered,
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
            content_filter: crate::model::ConversationExportContentFilter::default(),
            format: crate::model::ConversationExportFormat::Raw,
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
            content_filter: crate::model::ConversationExportContentFilter::default(),
            format: crate::model::ConversationExportFormat::Raw,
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
            crate::model::turn_doc::StoredTurnPart {
                part_index: 1,
                kind: "fixture-export.trace".to_string(),
                content: Some(r#"{"step":"inspect"}"#.to_string()),
                attrs_json: Some(r#"{"renderer":"json"}"#.to_string()),
            },
            crate::model::turn_doc::StoredTurnPart {
                part_index: 2,
                kind: "future.history-note".to_string(),
                content: Some("Future history remains visible".to_string()),
                attrs_json: Some(r#"{"renderer":"plain"}"#.to_string()),
            },
            crate::model::turn_doc::StoredTurnPart {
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
            content_filter: crate::model::ConversationExportContentFilter::default(),
            format: crate::model::ConversationExportFormat::Rendered,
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
    extras: Vec<crate::model::turn_doc::StoredTurnPart>,
) {
    use crate::model::id::{
        derive_part_id, derive_part_id_key, derive_turn_id, parse_canonical_session_id_parts,
    };
    use crate::model::turn_doc::{encode_turn_doc, TURN_DOC_SCHEMA_VERSION_V1};
    use crate::storage::three_tier::{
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
    let mut tx = asset_core::db::begin_immediate(pool)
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
    let detail = crate::storage::load_web_record_session_detail_sqlx(&pool, &lookup_session_id)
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
        vec![crate::model::turn_doc::StoredTurnPart {
            part_index: 1,
            kind: "process".to_string(),
            content: Some("Web reasoning survives".to_string()),
            attrs_json: None,
        }],
    )
    .await;
    let output_root = root.join("exports");

    let dry_run = service
        .export_web_record_session(ConversationSessionExportParams {
            session_id: session_id.clone(),
            output_root: output_root.to_string_lossy().to_string(),
            turn_ids: Vec::new(),
            content_filter: crate::model::ConversationExportContentFilter::default(),
            format: crate::model::ConversationExportFormat::Rendered,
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
            content_filter: crate::model::ConversationExportContentFilter::default(),
            format: crate::model::ConversationExportFormat::Rendered,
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
            content_filter: crate::model::ConversationExportContentFilter::default(),
            format: crate::model::ConversationExportFormat::Rendered,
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
            content_filter: crate::model::ConversationExportContentFilter::default(),
            format: crate::model::ConversationExportFormat::Rendered,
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
            content_filter: crate::model::ConversationExportContentFilter::default(),
            format: crate::model::ConversationExportFormat::Rendered,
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
    let validation = crate::adapters::runner::validate_external_adapter(
        crate::adapters::runner::ExternalAdapterValidateParams {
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
            content_filter: crate::model::ConversationExportContentFilter::default(),
            format: crate::model::ConversationExportFormat::Rendered,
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
    let validation = crate::adapters::runner::validate_external_adapter(
        crate::adapters::runner::ExternalAdapterValidateParams {
            manifest_path: manifest_path.to_string_lossy().to_string(),
        },
    )
    .expect("validate adapter");
    let legacy_hash = validation.executable_hash.clone().expect("executable hash");
    {
        let database = asset_core::db::Database::open_async(&db_path)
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
        crate::adapters::adapters::upsert_conversation_adapter_sqlx(&pool, &adapter)
            .await
            .expect("insert legacy adapter");
    }

    let service = AppService::open_with_db_path(db_path)
        .await
        .expect("open initialized service");
    let pool = service.db.pool().clone();
    let _tenant_id = "default".to_string();
    let migrated =
        crate::adapters::adapters::load_conversation_adapter_sqlx(&pool, "legacy-hash-adapter")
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
            content_filter: crate::model::ConversationExportContentFilter::default(),
            format: crate::model::ConversationExportFormat::Rendered,
            dry_run: false,
        })
        .await
        .expect_err("symlink escape under output root should fail");

    assert!(error.to_string().contains("symlink") || error.to_string().contains("output_root"));
    assert!(!outside_root.join("export.md").exists());
    drop(service);
    fs::remove_dir_all(root).ok();
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn conversation_search_noop_port_falls_back_to_sqlite_corpus_scan() {
    let root =
        std::env::temp_dir().join(format!("assetiweave-search-noop-port-{}", Uuid::new_v4()));
    fs::create_dir_all(&root).expect("create temp dir");
    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open service")
        .with_search_port(std::sync::Arc::new(
            asset_core::contracts::NoopConversationSearchPort,
        ));
    upsert_conversation_export_fixture(&service, &root, vec![], None, false).await;

    let result = service
        .search_conversation_records(ConversationSearchParams {
            record_kind: Some("session".to_string()),
            adapter_id: None,
            source_id: None,
            project_path: None,
            query: "Rust fallback".to_string(),
            content_types: vec![crate::model::ConversationSearchCardType::answer()],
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
        .expect("search with noop port");
    assert_eq!(result.backend, "legacy_scan");
    assert_eq!(result.total_count, 1);

    let sessions = service
        .list_conversation_sessions(ConversationSessionListParams {
            adapter_id: None,
            source_id: None,
            query: Some("Rust fallback".to_string()),
            limit: Some(20),
            offset: Some(0),
            ..Default::default()
        })
        .await
        .expect("list sessions with noop port");
    assert_eq!(sessions.len(), 1);
    let _ = fs::remove_dir_all(root);
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn conversation_search_mock_port_hydrates_matches_and_filters_sessions() {
    use asset_core::contracts::conversation_search_port::{
        ConversationCardSearchRequest, ConversationSearchIndexRebuildReport,
        ConversationSearchIndexStatus, ConversationSearchMatch, ConversationSearchMatches,
        ConversationSearchPort, ConversationSessionSearchRequest, NoopConversationSearchPort,
    };

    struct CannedSearchPort {
        session_id: String,
        turn_id: String,
        part_id: String,
    }

    #[async_trait::async_trait]
    impl ConversationSearchPort for CannedSearchPort {
        async fn rebuild_index(
            &self,
            cancellation: Option<&tokio_util::sync::CancellationToken>,
        ) -> AppResult<ConversationSearchIndexRebuildReport> {
            NoopConversationSearchPort.rebuild_index(cancellation).await
        }

        async fn advance_index(
            &self,
            _session_ids: &[String],
            _consumer_offset: Option<(&str, i64)>,
        ) -> AppResult<()> {
            Ok(())
        }

        async fn get_index_status(&self) -> AppResult<ConversationSearchIndexStatus> {
            NoopConversationSearchPort.get_index_status().await
        }

        async fn ensure_index_current(&self) -> AppResult<bool> {
            Ok(false)
        }

        async fn search_session_ids(
            &self,
            _request: ConversationSessionSearchRequest,
        ) -> AppResult<Option<Vec<String>>> {
            Ok(Some(vec![self.session_id.clone()]))
        }

        async fn search_cards(
            &self,
            _request: ConversationCardSearchRequest,
        ) -> AppResult<Option<ConversationSearchMatches>> {
            let mut content_type_counts = std::collections::BTreeMap::new();
            content_type_counts.insert("answer".to_string(), 1);
            let mut semantic_role_counts = std::collections::BTreeMap::new();
            semantic_role_counts.insert("answer".to_string(), 1);
            Ok(Some(ConversationSearchMatches {
                total_count: 1,
                hits: vec![ConversationSearchMatch {
                    document_id: self.part_id.clone(),
                    session_id: self.session_id.clone(),
                    card_type: "answer".to_string(),
                    score: 10,
                    turn_id: self.turn_id.clone(),
                    part_id: self.part_id.clone(),
                }],
                content_type_counts,
                semantic_role_counts,
            }))
        }
    }

    let root =
        std::env::temp_dir().join(format!("assetiweave-search-mock-port-{}", Uuid::new_v4()));
    fs::create_dir_all(&root).expect("create temp dir");
    let base = AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open service");
    let session_id = upsert_conversation_export_fixture(&base, &root, vec![], None, false).await;
    let turns = base
        .list_conversation_turns(ConversationTurnListParams {
            session_id: session_id.clone(),
            query: None,
            limit: Some(10),
            offset: Some(0),
        })
        .await
        .expect("list turns");
    let turn_id = turns[0].turn.id.clone();
    let part_id = turns[0].parts[0].id.clone();

    let service = base.with_search_port(std::sync::Arc::new(CannedSearchPort {
        session_id: session_id.clone(),
        turn_id,
        part_id: part_id.clone(),
    }));
    let result = service
        .search_conversation_records(ConversationSearchParams {
            record_kind: Some("session".to_string()),
            adapter_id: None,
            source_id: None,
            project_path: None,
            query: "Rust fallback".to_string(),
            content_types: vec![crate::model::ConversationSearchCardType::answer()],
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
        .expect("search with mock port");
    assert_eq!(result.backend, "tantivy");
    assert_eq!(result.total_count, 1);
    assert_eq!(result.hits[0].part_id.as_deref(), Some(part_id.as_str()));

    let sessions = service
        .list_conversation_sessions(ConversationSessionListParams {
            adapter_id: None,
            source_id: None,
            query: Some("nonexistent-body-term".to_string()),
            limit: Some(20),
            offset: Some(0),
            ..Default::default()
        })
        .await
        .expect("list sessions through mock port");
    assert_eq!(sessions.len(), 1);
    assert_eq!(sessions[0].session.id, session_id);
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
    let second_part_id = crate::model::derive_conversation_part_id(&turn_id, 1);
    let _third_part_id = crate::model::derive_conversation_part_id(&turn_id, 2);
    append_three_tier_parts_fixture(
        &pool,
        ConversationRecordKind::Session,
        None,
        Some(&turn_id),
        vec![
            crate::model::turn_doc::StoredTurnPart {
                part_index: 1,
                kind: "answer".to_string(),
                content: Some("Second projected Part".to_string()),
                attrs_json: Some(
                    r#"{"command_label":"second","exec_id":"execution-second"}"#.to_string(),
                ),
            },
            crate::model::turn_doc::StoredTurnPart {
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
    let cmd_part_id = crate::model::derive_conversation_part_id(&turn_id, 1);
    let result_part_id = crate::model::derive_conversation_part_id(&turn_id, 2);
    append_three_tier_parts_fixture(
        &pool,
        ConversationRecordKind::Session,
        None,
        Some(&turn_id),
        vec![
            crate::model::turn_doc::StoredTurnPart {
                part_index: 1,
                kind: "codex.command".to_string(),
                content: Some(raw_command.to_string()),
                attrs_json: Some(
                    r#"{"command_label":"exec","cwd":"/tmp/project","status":"failed","exit_code":1,"exec_id":"codex-shell-execution","renderer":"command"}"#
                        .to_string(),
                ),
            },
            crate::model::turn_doc::StoredTurnPart {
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

    let _part_3_id = crate::model::derive_conversation_part_id(&detail.turn.id, 3);
    let _part_4_id = crate::model::derive_conversation_part_id(&detail.turn.id, 4);
    let turn_0_id = &detail.turn.id;
    append_three_tier_parts_fixture(
        service.db.pool(),
        ConversationRecordKind::Session,
        None,
        Some(turn_0_id),
        vec![
            crate::model::turn_doc::StoredTurnPart {
                part_index: 3,
                kind: "codex.command".to_string(),
                content: Some("printf legacy split first".to_string()),
                attrs_json: Some(
                    r#"{"renderer":"command","exec_id":"legacy-split-execution"}"#.to_string(),
                ),
            },
            crate::model::turn_doc::StoredTurnPart {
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
            content_types: vec![crate::model::ConversationSearchCardType::new(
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
    let expected_part_4_id = crate::model::derive_conversation_part_id(turn_0_id, 4);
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
            content_types: vec![crate::model::ConversationSearchCardType::new(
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
    crate::adapters::adapters::upsert_conversation_adapter_sqlx(&pool, &adapter)
        .await
        .map_err(AppError::external)
        .expect("upsert adapter");
    crate::storage::upsert_conversation_stream_sqlx(&pool, &source)
        .await
        .map_err(AppError::external)
        .expect("upsert source");
    crate::storage::import_conversation_sessions_sqlx(
        &pool,
        &source,
        &[old_changed, unchanged.clone()],
        false,
    )
    .await
    .map_err(AppError::external)
    .expect("import old sessions");
    crate::storage::import_conversation_sessions_sqlx(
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
            content_types: vec![crate::model::ConversationSearchCardType::answer()],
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

#[test]
fn artifact_production_paths_no_longer_use_ureq_or_buffered_extract() {
    let source = include_str!("adapters/conversation_adapter_installer.rs");
    assert!(!source.contains(concat!("ur", "eq::")));
}

#[test]
fn projection_error_wire_parity() {
    use crate::model::projection::ProjectionError;

    let proj_schema_err = ProjectionError::UnsupportedSchemaVersion {
        expected: 1,
        actual: Some(999),
    };
    let app_err = AppError::Validation(proj_schema_err.to_string());
    assert!(matches!(app_err, AppError::Validation(_)));
    assert_eq!(app_err.code(), "validation_error");
    assert!(!app_err.retryable());
    let view = app_err.view();
    assert_eq!(view.code, "validation_error");
    assert!(!view.retryable);
    assert!(view.message.contains("schema_version"));
    assert!(view.message.contains("1"));

    let proj_renderer_err = ProjectionError::UnsupportedRenderer {
        renderer: "unknown_3d_canvas".to_string(),
    };
    let app_err = AppError::Validation(proj_renderer_err.to_string());
    assert!(matches!(app_err, AppError::Validation(_)));
    assert_eq!(app_err.code(), "validation_error");
    assert!(!app_err.retryable());
    let view = app_err.view();
    assert_eq!(view.code, "validation_error");
    assert!(!view.retryable);
    assert!(view.message.contains("unknown_3d_canvas"));
}

use super::*;
use crate::backend::domain::conversations::{ConversationRecordKind, ConversationSearchCardType};
use crate::backend::domain::{
    ConversationContentCardDescriptor, ConversationPartKind, ConversationPartRole,
    ConversationSourceKind, NormalizedConversationPart, NormalizedConversationTurn,
};
use crate::backend::store::Database;
use uuid::Uuid;

const TEST_TENANT_ID: &str = "default";

#[tokio::test]
async fn sqlx_web_records_use_independent_tables_and_remove_legacy_session_rows() {
    let db_path = std::env::temp_dir().join(format!(
        "assetiweave-web-record-import-sqlx-{}.sqlite",
        Uuid::new_v4()
    ));
    let database = Database::open_async(&db_path).await.expect("open database");
    let source = fixture_source();

    let (legacy_count_before_import, legacy_count_after_import, sessions, detail) = async {
        super::super::conversation_repo::upsert_conversation_stream_sqlx(
            database.pool(),
            TEST_TENANT_ID,
            &source,
        )
        .await?;
        super::super::conversation_repo::import_conversation_sessions_sqlx(
            database.pool(),
            TEST_TENANT_ID,
            &source,
            &[fixture_session()],
            false,
        )
        .await?;
        let legacy_count_before_import =
            count_legacy_conversation_sessions_sqlx(database.pool(), &source.id)
                .await
                .map_err(StoreError::external)?;
        import_web_record_sessions_sqlx(
            database.pool(),
            TEST_TENANT_ID,
            &source,
            &[fixture_session()],
            false,
        )
        .await?;
        let legacy_count_after_import =
            count_legacy_conversation_sessions_sqlx(database.pool(), &source.id).await?;
        let sessions = list_web_record_sessions_sqlx(
            database.pool(),
            TEST_TENANT_ID,
            None,
            Some(&source.id),
            None,
            20,
            0,
        )
        .await?;
        let detail = load_web_record_session_detail_sqlx(
            database.pool(),
            TEST_TENANT_ID,
            &sessions[0].session.id,
        )
        .await?;
        StoreResult::Ok((
            legacy_count_before_import,
            legacy_count_after_import,
            sessions,
            detail,
        ))
    }
    .await
    .expect("import and read web records through SQLx");

    assert_eq!(legacy_count_before_import, 1);
    assert_eq!(legacy_count_after_import, 0);
    assert_eq!(sessions.len(), 1);
    assert_eq!(sessions[0].turn_count, 1);
    assert_eq!(detail.turns.len(), 1);
    assert_eq!(detail.turns[0].turn.prompt, "Hello from the web");
    assert!(detail.turns[0]
        .projected_content_nodes
        .iter()
        .any(|node| node.content == "Web answer"));

    drop(database);
    cleanup_database(&db_path);
}

#[tokio::test]
async fn sqlx_web_record_details_derive_execution_pairs_from_parts() {
    let db_path = std::env::temp_dir().join(format!(
        "assetiweave-web-record-execution-pairs-sqlx-{}.sqlite",
        Uuid::new_v4()
    ));
    let database = Database::open_async(&db_path).await.expect("open database");
    let source = fixture_source();
    let mut session = fixture_session();
    session.turns[0].parts = vec![
        NormalizedConversationPart {
            role: ConversationPartRole::Assistant,
            kind: ConversationPartKind::Command,
            text: None,
            language: None,
            command: Some("cat README.md".to_string()),
            cwd: Some("/tmp/qwen".to_string()),
            status: None,
            exit_code: None,
            command_label: None,
            source_execution_id: Some("exec-web-1".to_string()),
            content_card: Some(ConversationContentCardDescriptor {
                schema_version: 1,
                kind: "qwen-web.command".to_string(),
                semantic_role: Some("command".to_string()),
                renderer: Some("command".to_string()),
            }),
            metadata_json: None,
        },
        NormalizedConversationPart {
            role: ConversationPartRole::Tool,
            kind: ConversationPartKind::Tool,
            text: Some("# AssetIWeave".to_string()),
            language: None,
            command: None,
            cwd: None,
            status: Some("success".to_string()),
            exit_code: Some(0),
            command_label: None,
            source_execution_id: Some("exec-web-1".to_string()),
            content_card: Some(ConversationContentCardDescriptor {
                schema_version: 1,
                kind: "qwen-web.result".to_string(),
                semantic_role: Some("result".to_string()),
                renderer: Some("terminal_output".to_string()),
            }),
            metadata_json: None,
        },
    ];

    let detail = async {
        super::super::conversation_repo::upsert_conversation_stream_sqlx(
            database.pool(),
            TEST_TENANT_ID,
            &source,
        )
        .await
        .map_err(StoreError::external)?;
        import_web_record_sessions_sqlx(
            database.pool(),
            TEST_TENANT_ID,
            &source,
            &[session],
            false,
        )
        .await
        .map_err(StoreError::external)?;
        let sessions = list_web_record_sessions_sqlx(
            database.pool(),
            TEST_TENANT_ID,
            None,
            Some(&source.id),
            None,
            20,
            0,
        )
        .await?;
        load_web_record_session_detail_sqlx(
            database.pool(),
            TEST_TENANT_ID,
            &sessions[0].session.id,
        )
        .await
    }
    .await
    .expect("derive web execution pairs from parts");

    let execution_nodes = detail.turns[0]
        .projected_content_nodes
        .iter()
        .filter(|node| {
            node.node_type == "command"
                || node.node_type == "result"
                || node.node_type.ends_with(".command")
                || node.node_type.ends_with(".result")
        })
        .collect::<Vec<_>>();
    assert_eq!(
        execution_nodes.len(),
        2,
        "projected nodes: {:?}",
        detail.turns[0]
            .projected_content_nodes
            .iter()
            .map(|node| (node.node_type.as_str(), node.semantic_role.clone()))
            .collect::<Vec<_>>()
    );
    assert_eq!(execution_nodes[0].content, "cat README.md");
    assert_eq!(execution_nodes[1].content, "# AssetIWeave");
    // 执行对由零件种类派生；语义角色缺失时不再由卡片名自动补 command/result。
    assert_eq!(execution_nodes[0].semantic_role, None);
    assert_eq!(execution_nodes[1].semantic_role, None);
    assert_eq!(
        execution_nodes[0].source_execution_id,
        execution_nodes[1].source_execution_id
    );
    assert!(execution_nodes[0].part_order < execution_nodes[1].part_order);

    drop(database);
    cleanup_database(&db_path);
}

#[tokio::test]
async fn sqlx_web_record_sessions_do_not_store_project_paths() {
    let db_path = std::env::temp_dir().join(format!(
        "assetiweave-web-record-no-project-path-sqlx-{}.sqlite",
        Uuid::new_v4()
    ));
    let database = Database::open_async(&db_path).await.expect("open database");
    let source = fixture_source();
    let mut session = fixture_session();
    session.project_path = Some("/tmp/web-project".to_string());

    let (columns, sessions, detail) = async {
        super::super::conversation_repo::upsert_conversation_stream_sqlx(
            database.pool(),
            TEST_TENANT_ID,
            &source,
        )
        .await?;
        import_web_record_sessions_sqlx(
            database.pool(),
            TEST_TENANT_ID,
            &source,
            &[session],
            false,
        )
        .await
        .map_err(StoreError::external)?;
        let columns = sqlx::query_scalar::<_, String>(
            "SELECT name FROM pragma_table_info('web_record_sessions')",
        )
        .fetch_all(database.pool())
        .await
        .map_err(StoreError::external)?;
        let sessions = list_web_record_sessions_sqlx(
            database.pool(),
            TEST_TENANT_ID,
            None,
            Some(&source.id),
            None,
            20,
            0,
        )
        .await?;
        let detail = load_web_record_session_detail_sqlx(
            database.pool(),
            TEST_TENANT_ID,
            &sessions[0].session.id,
        )
        .await?;
        StoreResult::Ok((columns, sessions, detail))
    }
    .await
    .expect("import web records without persisting project paths");

    assert!(!columns.iter().any(|column| column == "project_path"));
    assert_eq!(sessions[0].session.project_path, None);
    assert_eq!(detail.session.project_path, None);

    drop(database);
    cleanup_database(&db_path);
}

#[tokio::test]
async fn sqlx_web_record_legacy_cleanup_is_tenant_scoped() {
    let db_path = std::env::temp_dir().join(format!(
        "assetiweave-web-record-legacy-cleanup-tenant-sqlx-{}.sqlite",
        Uuid::new_v4()
    ));
    let database = Database::open_async(&db_path).await.expect("open database");
    let tenant_alpha = "tenant-alpha";
    let tenant_beta = "tenant-beta";
    let source = fixture_source();

    let (beta_before, beta_after, alpha_legacy_count) = async {
        for tenant_id in [tenant_alpha, tenant_beta] {
            super::super::conversation_repo::upsert_conversation_stream_sqlx(
                database.pool(),
                tenant_id,
                &source,
            )
            .await
            .map_err(StoreError::external)?;
            super::super::conversation_repo::import_conversation_sessions_sqlx(
                database.pool(),
                tenant_id,
                &source,
                &[fixture_session()],
                false,
            )
            .await
            .map_err(StoreError::external)?;
        }

        let beta_sessions = super::super::conversation_repo::list_conversation_sessions_sqlx(
            database.pool(),
            tenant_beta,
            None,
            Some(&source.id),
            None,
            20,
            0,
        )
        .await
        .map_err(StoreError::external)?;
        let beta_detail = super::super::conversation_repo::load_conversation_session_detail_sqlx(
            database.pool(),
            tenant_beta,
            &beta_sessions[0].session.id,
        )
        .await
        .map_err(StoreError::external)?;
        let beta_before = (beta_detail.turns.len(), beta_detail.turns[0].parts.len());

        import_web_record_sessions_sqlx(
            database.pool(),
            tenant_alpha,
            &source,
            &[fixture_session()],
            false,
        )
        .await?;

        let beta_detail = super::super::conversation_repo::load_conversation_session_detail_sqlx(
            database.pool(),
            tenant_beta,
            &beta_sessions[0].session.id,
        )
        .await
        .map_err(StoreError::external)?;
        let beta_after = (beta_detail.turns.len(), beta_detail.turns[0].parts.len());
        let alpha_legacy_count = super::super::conversation_repo::list_conversation_sessions_sqlx(
            database.pool(),
            tenant_alpha,
            None,
            Some(&source.id),
            None,
            20,
            0,
        )
        .await
        .map_err(StoreError::external)?
        .len();

        StoreResult::Ok((beta_before, beta_after, alpha_legacy_count))
    }
    .await
    .expect("web record legacy cleanup stays tenant-scoped");

    assert_eq!(beta_before, (1, 1));
    assert_eq!(beta_after, (1, 1));
    assert_eq!(alpha_legacy_count, 0);

    drop(database);
    cleanup_database(&db_path);
}

#[tokio::test]
async fn sqlx_web_record_import_skips_unchanged_fingerprinted_sessions() {
    let db_path = std::env::temp_dir().join(format!(
        "assetiweave-web-record-import-skip-sqlx-{}.sqlite",
        Uuid::new_v4()
    ));
    let database = Database::open_async(&db_path).await.expect("open database");
    let source = fixture_source();
    let mut session = fixture_session();
    session.source_fingerprint = Some("unchanged".to_string());

    let imported_at = async {
        super::super::conversation_repo::upsert_conversation_stream_sqlx(
            database.pool(),
            TEST_TENANT_ID,
            &source,
        )
        .await
        .map_err(|error| error.to_string())?;
        import_web_record_sessions_sqlx(
            database.pool(),
            TEST_TENANT_ID,
            &source,
            std::slice::from_ref(&session),
            false,
        )
        .await
        .map_err(|error| error.to_string())?;
        sqlx::query(
            "UPDATE web_record_sessions SET imported_at = 'preserved' WHERE source_id = ?1",
        )
        .bind(&source.id)
        .execute(database.pool())
        .await
        .map_err(|error| error.to_string())?;
        import_web_record_sessions_sqlx(
            database.pool(),
            TEST_TENANT_ID,
            &source,
            &[session],
            false,
        )
        .await
        .map_err(|error| error.to_string())?;
        sqlx::query_scalar::<_, String>(
            "SELECT imported_at FROM web_record_sessions WHERE source_id = ?1",
        )
        .bind(&source.id)
        .fetch_one(database.pool())
        .await
        .map_err(|error| error.to_string())
    }
    .await
    .expect("import unchanged fingerprinted web session through SQLx");

    assert_eq!(imported_at, "preserved");

    drop(database);
    cleanup_database(&db_path);
}

#[tokio::test]
async fn conversation_incremental_web_import_retains_sessions_omitted_by_source() {
    let db_path = std::env::temp_dir().join(format!(
        "assetiweave-web-record-import-retain-sqlx-{}.sqlite",
        Uuid::new_v4()
    ));
    let database = Database::open_async(&db_path).await.expect("open database");
    let source = fixture_source();
    let current_session = fixture_session();
    let mut archived_session = fixture_session();
    archived_session.external_id = "archived-web-session".to_string();
    archived_session.title = Some("Archived web fixture".to_string());

    let (listed, retained_detail) = async {
        super::super::conversation_repo::upsert_conversation_stream_sqlx(
            database.pool(),
            TEST_TENANT_ID,
            &source,
        )
        .await
        .map_err(StoreError::external)?;
        import_web_record_sessions_sqlx(
            database.pool(),
            TEST_TENANT_ID,
            &source,
            &[current_session.clone(), archived_session],
            false,
        )
        .await
        .map_err(StoreError::external)?;
        import_web_record_sessions_sqlx(
            database.pool(),
            TEST_TENANT_ID,
            &source,
            &[current_session],
            false,
        )
        .await?;
        let listed = list_web_record_sessions_sqlx(
            database.pool(),
            TEST_TENANT_ID,
            None,
            Some(&source.id),
            None,
            20,
            0,
        )
        .await?;
        let retained_id = stable_id("web-record-session", &[&source.id, "archived-web-session"]);
        let retained_detail =
            load_web_record_session_detail_sqlx(database.pool(), TEST_TENANT_ID, &retained_id)
                .await?;
        StoreResult::Ok((listed, retained_detail))
    }
    .await
    .expect("retain omitted web record sessions through SQLx");

    assert_eq!(listed.len(), 2);
    assert!(listed
        .iter()
        .any(|item| item.session.external_id == "archived-web-session"));
    assert_eq!(retained_detail.session.external_id, "archived-web-session");
    assert_eq!(retained_detail.turns.len(), 1);

    drop(database);
    cleanup_database(&db_path);
}

#[tokio::test]
async fn sqlx_web_record_import_rewrites_when_normalized_parts_change() {
    let db_path = std::env::temp_dir().join(format!(
        "assetiweave-web-record-import-refresh-sqlx-{}.sqlite",
        Uuid::new_v4()
    ));
    let database = Database::open_async(&db_path).await.expect("open database");
    let source = fixture_source();
    let mut old_session = fixture_session();
    old_session.source_fingerprint = Some("same-source".to_string());
    old_session.turns[0].parts[0].text = Some("initial body".to_string());
    let mut refreshed_session = fixture_session();
    refreshed_session.source_fingerprint = Some("changed-source".to_string());
    refreshed_session.turns[0].parts[0].text = Some("refreshed body".to_string());

    let (result, imported_at, refreshed_content) = async {
        super::super::conversation_repo::upsert_conversation_stream_sqlx(
            database.pool(),
            TEST_TENANT_ID,
            &source,
        )
        .await
        .map_err(StoreError::external)?;
        import_web_record_sessions_sqlx(
            database.pool(),
            TEST_TENANT_ID,
            &source,
            &[old_session],
            false,
        )
        .await
        .map_err(StoreError::external)?;
        let _session_id = stable_id("web-record-session", &[&source.id, "web-session-1"]);
        sqlx::query(
            "UPDATE web_record_sessions SET imported_at = 'preserved' WHERE source_id = ?1",
        )
        .bind(&source.id)
        .execute(database.pool())
        .await
        .map_err(StoreError::external)?;
        let result = import_web_record_sessions_sqlx(
            database.pool(),
            TEST_TENANT_ID,
            &source,
            &[refreshed_session],
            false,
        )
        .await?;
        let imported_at = sqlx::query_scalar::<_, String>(
            "SELECT imported_at FROM web_record_sessions WHERE source_id = ?1",
        )
        .bind(&source.id)
        .fetch_one(database.pool())
        .await
        .map_err(StoreError::external)?;
        let refreshed_content = sqlx::query_scalar::<_, String>(
            r#"
                    SELECT t.response
                    FROM web_record_turns t
                    JOIN web_record_sessions s ON s.id = t.session_id
                    WHERE s.source_id = ?1
                    ORDER BY t.turn_index ASC
                    LIMIT 1
                    "#,
        )
        .bind(&source.id)
        .fetch_one(database.pool())
        .await
        .map_err(StoreError::external)?;
        StoreResult::Ok((result, imported_at, refreshed_content))
    }
    .await
    .expect("refresh normalized web parts through SQLx");

    assert_eq!(result.skipped_session_count, 0);
    assert_ne!(imported_at, "preserved");
    assert_eq!(refreshed_content, "refreshed body");
    drop(database);
    cleanup_database(&db_path);
}

#[tokio::test]
async fn sqlx_web_record_reads_filter_detail() {
    let db_path = std::env::temp_dir().join(format!(
        "assetiweave-web-record-read-sqlx-{}.sqlite",
        Uuid::new_v4()
    ));
    let database = Database::open_async(&db_path).await.expect("open database");
    let source = fixture_source();
    let first = fixture_session();
    let mut second = fixture_session();
    second.external_id = "web-session-2".to_string();
    second.title = Some("SQLx migration notes".to_string());
    second.project_path = Some("/tmp/sqlx-project".to_string());
    second.turns[0].external_id = Some("turn-2".to_string());
    second.turns[0].prompt = "How is the read path migrated?".to_string();
    second.turns[0].parts[0].text = Some("Loaded through SQLx answer".to_string());

    let (sessions, detail) = async {
        super::super::conversation_repo::upsert_conversation_stream_sqlx(
            database.pool(),
            TEST_TENANT_ID,
            &source,
        )
        .await
        .map_err(StoreError::external)?;
        import_web_record_sessions_sqlx(
            database.pool(),
            TEST_TENANT_ID,
            &source,
            &[first, second],
            false,
        )
        .await
        .map_err(StoreError::external)?;
        let sessions = list_web_sessions_with_corpus_body_matches(
            database.pool(),
            TEST_TENANT_ID,
            &source.id,
            "sqlx answer",
        )
        .await?;
        let detail = load_web_record_session_detail_sqlx(
            database.pool(),
            TEST_TENANT_ID,
            &sessions[0].session.id,
        )
        .await?;
        StoreResult::Ok((sessions, detail))
    }
    .await
    .expect("read web records through SQLx");

    assert_eq!(sessions.len(), 1);
    assert_eq!(sessions[0].session.title, "SQLx migration notes");
    assert_eq!(sessions[0].turn_count, 1);
    assert_eq!(detail.turns.len(), 1);
    assert_eq!(detail.turns[0].parts.len(), 1);
    assert!(detail.turns[0]
        .projected_content_nodes
        .iter()
        .all(|node| node.turn_id == detail.turns[0].turn.id));

    drop(database);
    cleanup_database(&db_path);
}

#[tokio::test]
async fn sqlx_web_record_lists_sessions_by_display_id_fragment() {
    let db_path = std::env::temp_dir().join(format!(
        "assetiweave-web-record-id-fragment-sqlx-{}.sqlite",
        Uuid::new_v4()
    ));
    let database = Database::open_async(&db_path).await.expect("open database");
    let source = fixture_source();

    let (fragment_matches, direct_fragment_matches, full_matches) = async {
        super::super::conversation_repo::upsert_conversation_stream_sqlx(
            database.pool(),
            TEST_TENANT_ID,
            &source,
        )
        .await
        .map_err(StoreError::external)?;
        import_web_record_sessions_sqlx(
            database.pool(),
            TEST_TENANT_ID,
            &source,
            &[fixture_session()],
            false,
        )
        .await
        .map_err(StoreError::external)?;
        let session_id = stable_id("web-record-session", &[&source.id, "web-session-1"]);
        let fragment = crate::backend::domain::conversation_id_fragment(&session_id);
        let fragment_matches = list_web_sessions_with_corpus_body_matches(
            database.pool(),
            TEST_TENANT_ID,
            &source.id,
            &fragment,
        )
        .await?;
        let direct_fragment_matches =
            super::super::conversation_repo::list_conversation_sessions_by_id_fragment_sqlx(
                database.pool(),
                TEST_TENANT_ID,
                crate::backend::domain::conversations::ConversationRecordKind::Web,
                None,
                Some(&source.id),
                &fragment,
                20,
                0,
            )
            .await
            .map_err(StoreError::external)?;
        let full_matches = list_web_sessions_with_corpus_body_matches(
            database.pool(),
            TEST_TENANT_ID,
            &source.id,
            &session_id,
        )
        .await?;
        StoreResult::Ok((fragment_matches, direct_fragment_matches, full_matches))
    }
    .await
    .expect("list web record sessions by display id fragment");

    assert_eq!(fragment_matches.len(), 1);
    assert_eq!(direct_fragment_matches.len(), 1);
    assert_eq!(full_matches.len(), 1);
    assert_eq!(full_matches[0].session.external_id, "web-session-1");

    drop(database);
    cleanup_database(&db_path);
}

#[tokio::test]
async fn sqlx_web_record_aggregates_only_declared_content_cards() {
    let db_path = std::env::temp_dir().join(format!(
        "assetiweave-web-record-declared-cards-sqlx-{}.sqlite",
        Uuid::new_v4()
    ));
    let database = Database::open_async(&db_path).await.expect("open database");
    let source = fixture_source();
    let mut session = fixture_session();
    session.turns[0].parts[0].role = ConversationPartRole::Tool;
    session.turns[0].parts[0].kind = ConversationPartKind::Tool;
    session.turns[0].parts[0].text = Some("intermediate web search process".to_string());
    session.turns[0].parts[0].metadata_json = None;
    session.turns.push(NormalizedConversationTurn {
        external_id: Some("turn-2".to_string()),
        turn_index: 1,
        prompt: "Second web question".to_string(),
        title: None,
        started_at: None,
        ended_at: None,
        model: None,
        parts: vec![NormalizedConversationPart {
            role: ConversationPartRole::Assistant,
            kind: ConversationPartKind::Text,
            text: Some("declared web answer".to_string()),
            language: None,
            command: None,
            cwd: None,
            status: None,
            exit_code: None,
            command_label: None,
            source_execution_id: None,
            content_card: None,
            metadata_json: content_card_metadata("answer"),
        }],
        ..Default::default()
    });

    let detail = async {
        super::super::conversation_repo::upsert_conversation_stream_sqlx(
            database.pool(),
            TEST_TENANT_ID,
            &source,
        )
        .await
        .map_err(StoreError::external)?;
        import_web_record_sessions_sqlx(
            database.pool(),
            TEST_TENANT_ID,
            &source,
            &[session],
            false,
        )
        .await
        .map_err(StoreError::external)?;
        let sessions = list_web_record_sessions_sqlx(
            database.pool(),
            TEST_TENANT_ID,
            None,
            Some(&source.id),
            None,
            20,
            0,
        )
        .await?;
        load_web_record_session_detail_sqlx(
            database.pool(),
            TEST_TENANT_ID,
            &sessions[0].session.id,
        )
        .await
    }
    .await
    .expect("aggregate declared web content cards through SQLx");

    assert!(!detail.turns[0]
        .projected_content_nodes
        .iter()
        .any(|node| node.semantic_role.as_deref() == Some("answer")));
    assert_eq!(
        detail.turns[1]
            .projected_content_nodes
            .iter()
            .find(|node| node.semantic_role.as_deref() == Some("answer"))
            .map(|node| node.content.as_str()),
        Some("declared web answer")
    );

    drop(database);
    cleanup_database(&db_path);
}

#[tokio::test]
async fn sqlx_web_records_are_isolated_by_tenant() {
    let db_path = std::env::temp_dir().join(format!(
        "assetiweave-web-record-tenant-isolation-sqlx-{}.sqlite",
        Uuid::new_v4()
    ));
    let database = Database::open_async(&db_path).await.expect("open database");
    let tenant_alpha = "tenant-alpha";
    let tenant_beta = "tenant-beta";
    let source = fixture_source();
    let mut alpha_session = fixture_session();
    alpha_session.turns[0].parts[0].text = Some("alpha web answer".to_string());
    let mut beta_session = fixture_session();
    beta_session.turns[0].parts[0].text = Some("beta web answer".to_string());

    let (session_id, alpha_detail, beta_detail, alpha_page, beta_page) = async {
        for tenant_id in [tenant_alpha, tenant_beta] {
            super::super::conversation_repo::upsert_conversation_stream_sqlx(
                database.pool(),
                tenant_id,
                &source,
            )
            .await
            .map_err(StoreError::external)?;
        }
        import_web_record_sessions_sqlx(
            database.pool(),
            tenant_alpha,
            &source,
            &[alpha_session],
            false,
        )
        .await
        .map_err(StoreError::external)?;
        import_web_record_sessions_sqlx(
            database.pool(),
            tenant_beta,
            &source,
            &[beta_session],
            false,
        )
        .await?;

        let alpha_sessions = list_web_sessions_with_corpus_body_matches(
            database.pool(),
            tenant_alpha,
            &source.id,
            "alpha web",
        )
        .await?;
        let beta_sessions = list_web_sessions_with_corpus_body_matches(
            database.pool(),
            tenant_beta,
            &source.id,
            "beta web",
        )
        .await?;
        let session_id = alpha_sessions[0].session.id.clone();
        assert_eq!(beta_sessions[0].session.id, session_id);
        let alpha_detail =
            load_web_record_session_detail_sqlx(database.pool(), tenant_alpha, &session_id).await?;
        let beta_detail =
            load_web_record_session_detail_sqlx(database.pool(), tenant_beta, &session_id).await?;
        let alpha_page = super::super::conversation_repo::search_conversation_cards_sqlx(
            database.pool(),
            tenant_alpha,
            ConversationRecordKind::Web,
            Some(&source.adapter_id),
            Some(&source.id),
            None,
            "beta web answer",
            &[ConversationSearchCardType::answer()],
            &[],
            false,
            true,
            true,
            None,
            None,
            false,
            20,
            0,
            None,
        )
        .await
        .map_err(StoreError::external)?;
        let beta_page = super::super::conversation_repo::search_conversation_cards_sqlx(
            database.pool(),
            tenant_beta,
            ConversationRecordKind::Web,
            Some(&source.adapter_id),
            Some(&source.id),
            None,
            "alpha web answer",
            &[ConversationSearchCardType::answer()],
            &[],
            false,
            true,
            true,
            None,
            None,
            false,
            20,
            0,
            None,
        )
        .await
        .map_err(StoreError::external)?;
        StoreResult::Ok((session_id, alpha_detail, beta_detail, alpha_page, beta_page))
    }
    .await
    .expect("isolate web records by tenant");

    assert_eq!(alpha_detail.session.id, session_id);
    assert_eq!(beta_detail.session.id, session_id);
    assert!(alpha_detail.turns[0]
        .projected_content_nodes
        .iter()
        .any(|node| node.content == "alpha web answer"));
    assert!(beta_detail.turns[0]
        .projected_content_nodes
        .iter()
        .any(|node| node.content == "beta web answer"));
    assert_eq!(alpha_page.total_count, 0);
    assert_eq!(beta_page.total_count, 0);

    drop(database);
    cleanup_database(&db_path);
}

#[tokio::test]
async fn sqlx_web_records_round_trip_structured_cards_and_clear_translation() {
    let db_path = std::env::temp_dir().join(format!(
        "assetiweave-web-record-card-persistence-{}.sqlite",
        Uuid::new_v4()
    ));
    let database = Database::open_async(&db_path).await.expect("open database");
    let source = fixture_source();
    let mut first = fixture_session();
    first.turns[0].parts[0].content_card = Some(ConversationContentCardDescriptor {
        schema_version: 1,
        kind: "qwen-web.reasoning".to_string(),
        semantic_role: None,
        renderer: Some("markdown".to_string()),
    });
    let mut second = first.clone();
    second.turns[0].parts[0].content_card.as_mut().unwrap().kind = "qwen-web.analysis".to_string();

    let (part_id, detail) = async {
        super::super::conversation_repo::upsert_conversation_stream_sqlx(
            database.pool(),
            TEST_TENANT_ID,
            &source,
        )
        .await
        .map_err(StoreError::external)?;
        import_web_record_sessions_sqlx(database.pool(), TEST_TENANT_ID, &source, &[first], false)
            .await
            .map_err(StoreError::external)?;
        let session_id = stable_id("web-record-session", &[&source.id, "web-session-1"]);
        let initial =
            load_web_record_session_detail_sqlx(database.pool(), TEST_TENANT_ID, &session_id)
                .await?;
        let part_id = initial.turns[0].parts[0].id.clone();
        update_web_record_part_translation_sqlx(
            database.pool(),
            TEST_TENANT_ID,
            &part_id,
            "网页译文",
        )
        .await?;
        import_web_record_sessions_sqlx(database.pool(), TEST_TENANT_ID, &source, &[second], false)
            .await?;
        let detail =
            load_web_record_session_detail_sqlx(database.pool(), TEST_TENANT_ID, &session_id)
                .await?;
        StoreResult::Ok((part_id, detail))
    }
    .await
    .expect("round trip web record card");

    let part = &detail.turns[0].parts[0];
    assert_eq!(part.id, part_id);
    // 整包替换不清洗历史局部翻译，旧译文随旧快照一起物理消失。
    assert_eq!(part.translated_text, None);
    assert_eq!(
        part.content_card.as_ref().map(|card| card.kind.as_str()),
        Some("qwen-web.answer")
    );
    assert_eq!(detail.turns[0].projected_content_nodes.len(), 1);
    assert_eq!(detail.turns[0].projected_content_nodes[0].part_id, part_id);
    assert_eq!(
        detail.turns[0].projected_content_nodes[0].renderer,
        crate::backend::domain::conversations::projection::ConversationCardRenderer::Markdown
    );

    drop(database);
    cleanup_database(&db_path);
}

#[tokio::test]
async fn sqlx_web_record_block_reads_use_turn_columns_after_legacy_rows_are_dropped() {
    let db_path = std::env::temp_dir().join(format!(
        "assetiweave-web-record-read-path-turn-columns-{}.sqlite",
        Uuid::new_v4()
    ));
    let database = Database::open_async(&db_path).await.expect("open database");
    let source = fixture_source();
    let template = fixture_session().turns[0].clone();
    let mut session = fixture_session();
    session.turns = vec![
        web_turn(&template, "turn-1", 0, "How does sync work?"),
        web_turn(&template, "turn-2", 1, "Export it"),
    ];
    let pool = database.pool();

    super::super::conversation_repo::upsert_conversation_stream_sqlx(pool, TEST_TENANT_ID, &source)
        .await
        .expect("upsert source");
    import_web_record_sessions_sqlx(pool, TEST_TENANT_ID, &source, &[session], false)
        .await
        .expect("import web record session");

    let session_id = stable_id("web-record-session", &[&source.id, "web-session-1"]);
    let turn_id: String = sqlx::query_scalar(
        "SELECT id FROM web_record_turns WHERE tenant_id = ?1 AND session_id = ?2 AND turn_index = 0",
    )
    .bind(TEST_TENANT_ID)
    .bind(&session_id)
    .fetch_one(pool)
    .await
    .expect("load web turn id");
    let fragment = crate::backend::domain::conversation_id_fragment(&turn_id);
    let (kind, resolved_session_id) =
        super::super::conversation_repo::resolve_any_id_to_session_id_sqlx(
            pool,
            TEST_TENANT_ID,
            &fragment,
        )
        .await
        .expect("resolve web question fragment to its session");
    assert_eq!(kind, ConversationRecordKind::Web);
    assert_eq!(resolved_session_id, session_id);

    let locators = super::super::conversation_repo::list_conversation_block_locators_sqlx(
        pool,
        TEST_TENANT_ID,
        ConversationRecordKind::Web,
        &turn_id,
    )
    .await
    .expect("list web block locators from turn columns");
    assert_eq!(locators.len(), 2);
    assert!(locators
        .iter()
        .all(|locator| locator.record_kind == "web" && locator.turn_id == turn_id));

    let question_locator = locators
        .iter()
        .find(|locator| locator.kind == "prompt")
        .expect("web prompt block locator");
    let block = super::super::conversation_repo::load_conversation_block_detail_sqlx(
        pool,
        TEST_TENANT_ID,
        ConversationRecordKind::Web,
        &question_locator.block_id,
    )
    .await
    .expect("load web question block from turn columns");
    assert_eq!(block.content, "How does sync work?");
    assert_eq!(block.locator.turn_id, turn_id);
    assert_eq!(block.locator.record_kind, "web");

    drop(database);
    cleanup_database(&db_path);
}

fn web_turn(
    template: &NormalizedConversationTurn,
    external_id: &str,
    turn_index: i64,
    prompt: &str,
) -> NormalizedConversationTurn {
    NormalizedConversationTurn {
        external_id: Some(external_id.to_string()),
        turn_index,
        prompt: prompt.to_string(),
        ..template.clone()
    }
}

async fn count_legacy_conversation_sessions_sqlx(
    pool: &SqlitePool,
    source_id: &str,
) -> StoreResult<i64> {
    sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM conversation_sessions WHERE source_id = ?1")
        .bind(source_id)
        .fetch_one(pool)
        .await
        .map_err(|error| error.to_string())
        .map_err(StoreError::External)
}

#[tokio::test]
async fn count_web_record_sessions_groups_by_source() {
    let db_path = std::env::temp_dir().join(format!(
        "assetiweave-web-record-count-{}.sqlite",
        Uuid::new_v4()
    ));
    let database = Database::open_async(&db_path).await.expect("open database");

    let mut alpha = fixture_source();
    alpha.id = "src-alpha".to_string();
    let mut beta = fixture_source();
    beta.id = "src-beta".to_string();

    let mut alpha_first = fixture_session();
    alpha_first.external_id = "alpha-1".to_string();
    let mut alpha_second = fixture_session();
    alpha_second.external_id = "alpha-2".to_string();
    let mut beta_only = fixture_session();
    beta_only.external_id = "beta-1".to_string();

    for source in [&alpha, &beta] {
        super::super::conversation_repo::upsert_conversation_stream_sqlx(
            database.pool(),
            TEST_TENANT_ID,
            source,
        )
        .await
        .expect("upsert conversation source");
    }

    import_web_record_sessions_sqlx(
        database.pool(),
        TEST_TENANT_ID,
        &alpha,
        &[alpha_first, alpha_second],
        false,
    )
    .await
    .expect("import alpha sessions");
    import_web_record_sessions_sqlx(database.pool(), TEST_TENANT_ID, &beta, &[beta_only], false)
        .await
        .expect("import beta sessions");

    let counts = count_web_record_sessions_by_source_sqlx(database.pool(), TEST_TENANT_ID)
        .await
        .expect("count web record sessions by source");

    assert_eq!(counts.get("src-alpha").copied(), Some(2));
    assert_eq!(counts.get("src-beta").copied(), Some(1));
    assert_eq!(counts.len(), 2);
}

fn fixture_source() -> ConversationStream {
    let now = Utc::now().to_rfc3339();
    ConversationStream {
        id: "qwen-web-export".to_string(),
        adapter_id: "qwen-web".to_string(),
        name: "Qwen Web".to_string(),
        kind: ConversationSourceKind::Directory,
        location: "/tmp/qwen".to_string(),
        config_json: None,
        created_at: now.clone(),
        updated_at: now,
    }
}

fn fixture_session() -> NormalizedConversationSession {
    NormalizedConversationSession {
        external_id: "web-session-1".to_string(),
        title: Some("Web session".to_string()),
        project_path: None,
        started_at: None,
        updated_at: None,
        source_locator: None,
        source_fingerprint: None,
        turns: vec![NormalizedConversationTurn {
            external_id: Some("turn-1".to_string()),
            turn_index: 0,
            prompt: "Hello from the web".to_string(),
            title: None,
            started_at: None,
            ended_at: None,
            model: None,
            parts: vec![NormalizedConversationPart {
                role: ConversationPartRole::Assistant,
                kind: ConversationPartKind::Text,
                text: Some("Web answer".to_string()),
                language: None,
                command: None,
                cwd: None,
                status: None,
                exit_code: None,
                command_label: None,
                source_execution_id: None,
                content_card: None,
                metadata_json: content_card_metadata("answer"),
            }],
            ..Default::default()
        }],
        ..Default::default()
    }
}

fn content_card_metadata(card_type: &str) -> Option<String> {
    Some(format!(
        r#"{{"content_card":{{"type":"{card_type}","format":"markdown"}}}}"#
    ))
}

#[tokio::test]
async fn sqlx_web_record_unchanged_session_keeps_part_index_rows() {
    let db_path = std::env::temp_dir().join(format!(
        "assetiweave-web-record-index-skip-sqlx-{}.sqlite",
        Uuid::new_v4()
    ));
    let database = Database::open_async(&db_path).await.expect("open database");
    let source = fixture_source();
    let mut session = fixture_session();
    session.source_fingerprint = Some("same-source".to_string());

    let (skipped_session_count, stored_prompt) = async {
        super::super::conversation_repo::upsert_conversation_stream_sqlx(
            database.pool(),
            TEST_TENANT_ID,
            &source,
        )
        .await
        .map_err(StoreError::external)?;
        import_web_record_sessions_sqlx(
            database.pool(),
            TEST_TENANT_ID,
            &source,
            std::slice::from_ref(&session),
            false,
        )
        .await?;
        let result = import_web_record_sessions_sqlx(
            database.pool(),
            TEST_TENANT_ID,
            &source,
            &[session],
            false,
        )
        .await?;
        let stored_prompt = sqlx::query_scalar::<_, String>(
            "SELECT prompt FROM web_record_turns WHERE tenant_id = ?1 ORDER BY turn_index ASC LIMIT 1",
        )
        .bind(TEST_TENANT_ID)
        .fetch_one(database.pool())
        .await
        .map_err(StoreError::external)?;
        StoreResult::Ok((result.skipped_session_count, stored_prompt))
    }
    .await
    .expect("re-import an unchanged web record");

    assert_eq!(skipped_session_count, 1);
    assert_eq!(
        stored_prompt, "Hello from the web",
        "跳过未变化的会话时既不得重写事实，也不得丢事实"
    );

    drop(database);
    cleanup_database(&db_path);
}

#[tokio::test]
async fn sqlx_web_record_search_follows_the_high_signal_corpus() {
    let db_path = std::env::temp_dir().join(format!(
        "assetiweave-web-record-part-search-sqlx-{}.sqlite",
        Uuid::new_v4()
    ));
    let database = Database::open_async(&db_path).await.expect("open database");
    let source = fixture_source();
    let mut session = fixture_session();
    session.turns[0].parts.push(NormalizedConversationPart {
        role: ConversationPartRole::Tool,
        kind: ConversationPartKind::Tool,
        text: Some("web runner crashed with SIGSEGV".to_string()),
        language: None,
        command: None,
        cwd: None,
        status: None,
        exit_code: None,
        command_label: None,
        source_execution_id: None,
        content_card: None,
        metadata_json: content_card_metadata("tool_result"),
    });

    let (tool_hits, answer_hits, prompt_hits, missing_hits) = async {
        super::super::conversation_repo::upsert_conversation_stream_sqlx(
            database.pool(),
            TEST_TENANT_ID,
            &source,
        )
        .await
        .map_err(StoreError::external)?;
        import_web_record_sessions_sqlx(
            database.pool(),
            TEST_TENANT_ID,
            &source,
            &[session],
            false,
        )
        .await?;
        let mut results = Vec::new();
        for needle in [
            "SIGSEGV",
            "Web answer",
            "Hello from the web",
            "nothing-matches-this-needle",
        ] {
            results.push(
                list_web_sessions_with_corpus_body_matches(
                    database.pool(),
                    TEST_TENANT_ID,
                    &source.id,
                    needle,
                )
                .await?,
            );
        }
        let mut results = results.into_iter();
        StoreResult::Ok((
            results.next().unwrap(),
            results.next().unwrap(),
            results.next().unwrap(),
            results.next().unwrap(),
        ))
    }
    .await
    .expect("search web records through the high-signal corpus");

    assert!(
        tool_hits.is_empty(),
        "工具输出正文属于过程噪音，不得进入检索语料"
    );
    assert_eq!(answer_hits.len(), 1, "最终回答必须可搜");
    assert_eq!(prompt_hits.len(), 1, "用户提问必须可搜");
    assert!(missing_hits.is_empty());

    drop(database);
    cleanup_database(&db_path);
}

#[tokio::test]
async fn sqlx_web_record_search_falls_back_to_committed_facts_without_any_index() {
    let db_path = std::env::temp_dir().join(format!(
        "assetiweave-web-record-part-search-fallback-sqlx-{}.sqlite",
        Uuid::new_v4()
    ));
    let database = Database::open_async(&db_path).await.expect("open database");
    let source = fixture_source();

    let (body_hits, title_hits, missing_hits) = async {
        super::super::conversation_repo::upsert_conversation_stream_sqlx(
            database.pool(),
            TEST_TENANT_ID,
            &source,
        )
        .await
        .map_err(StoreError::external)?;
        import_web_record_sessions_sqlx(
            database.pool(),
            TEST_TENANT_ID,
            &source,
            &[fixture_session()],
            false,
        )
        .await?;
        // 刻意不写任何派生索引：回退直接读已提交事实。
        let body_hits = list_web_sessions_with_corpus_body_matches(
            database.pool(),
            TEST_TENANT_ID,
            &source.id,
            "Web answer",
        )
        .await?;
        let title_hits = list_web_sessions_with_corpus_body_matches(
            database.pool(),
            TEST_TENANT_ID,
            &source.id,
            "Web session",
        )
        .await?;
        let missing_hits = list_web_sessions_with_corpus_body_matches(
            database.pool(),
            TEST_TENANT_ID,
            &source.id,
            "nothing-matches-this-needle",
        )
        .await?;
        StoreResult::Ok((body_hits, title_hits, missing_hits))
    }
    .await
    .expect("search web records without any derived index");

    assert_eq!(body_hits.len(), 1, "回退必须能命中已提交的最终回答正文");
    assert_eq!(title_hits.len(), 1, "标题匹配独立于正文集合");
    assert!(missing_hits.is_empty());

    drop(database);
    cleanup_database(&db_path);
}

/// 按"回退检索给出的正文命中集合"查 web 列表：不依赖任何派生索引。
async fn list_web_sessions_with_corpus_body_matches(
    pool: &sqlx::SqlitePool,
    tenant_id: &str,
    source_id: &str,
    needle: &str,
) -> StoreResult<Vec<ConversationSessionListItem>> {
    let body_match_session_ids = crate::backend::store::search_session_ids_by_corpus_sqlx(
        pool,
        tenant_id,
        ConversationRecordKind::Web,
        needle,
        true,
    )
    .await?;
    list_web_record_sessions_with_body_matches_sqlx(
        pool,
        tenant_id,
        None,
        Some(source_id),
        Some(needle),
        Some(&body_match_session_ids),
        None,
        20,
        0,
    )
    .await
}

fn cleanup_database(db_path: &std::path::Path) {
    let _ = std::fs::remove_file(db_path);
    let _ = std::fs::remove_file(db_path.with_extension("sqlite-shm"));
    let _ = std::fs::remove_file(db_path.with_extension("sqlite-wal"));
}

/// Web 记录与 Session 共享同一套标签筛选口径：非系统轮优先、全系统轮回退。
#[tokio::test]
async fn sqlx_web_record_model_tag_filter_matches_non_system_turns_before_falling_back() {
    let db_path = std::env::temp_dir().join(format!(
        "assetiweave-web-model-tag-filter-{}.sqlite",
        Uuid::new_v4()
    ));
    let database = Database::open_async(&db_path).await.expect("open database");
    let pool = database.pool();

    for (session_id, title) in [("web-mixed", "Mixed"), ("web-system", "System")] {
        sqlx::query(
            "INSERT INTO web_record_sessions (
                tenant_id, id, source_id, adapter_id, external_id, title, missing,
                created_at, imported_at
             ) VALUES (?1, ?2, 'src', 'adapter', ?2, ?3, 0,
                '2026-11-01T00:00:00Z', '2026-11-01T00:00:00Z')",
        )
        .bind(TEST_TENANT_ID)
        .bind(session_id)
        .bind(title)
        .execute(pool)
        .await
        .expect("insert web session");
    }

    for (turn_id, session_id, turn_index, model, prompt_kind) in [
        ("wt-mixed-0", "web-mixed", 0_i64, "gpt-5", None),
        (
            "wt-mixed-1",
            "web-mixed",
            1,
            "gemini-4-neon",
            Some("system"),
        ),
        (
            "wt-system-0",
            "web-system",
            0,
            "gemini-4-neon",
            Some("system"),
        ),
    ] {
        let process = prompt_kind.map(|kind| format!(r#"{{"prompt_kind":"{kind}"}}"#));
        sqlx::query(
            "INSERT INTO web_record_turns (
                tenant_id, id, session_id, turn_index, prompt, process,
                started_at, imported_at, model
             ) VALUES (?1, ?2, ?3, ?4, 'q', ?5,
                '2026-11-01T00:00:00Z', '2026-11-01T00:00:00Z', ?6)",
        )
        .bind(TEST_TENANT_ID)
        .bind(turn_id)
        .bind(session_id)
        .bind(turn_index)
        .bind(process)
        .bind(model)
        .execute(pool)
        .await
        .expect("insert web turn");
    }

    let matching = vec!["gemini-4-neon".to_string()];
    let matched = list_web_record_sessions_with_body_matches_sqlx(
        pool,
        TEST_TENANT_ID,
        None,
        None,
        None,
        None,
        Some(&matching),
        20,
        0,
    )
    .await
    .expect("filtered web list");
    let ids: Vec<&str> = matched
        .iter()
        .map(|item| item.session.id.as_str())
        .collect();
    assert_eq!(ids, vec!["web-system"]);

    drop(database);
    cleanup_database(&db_path);
}

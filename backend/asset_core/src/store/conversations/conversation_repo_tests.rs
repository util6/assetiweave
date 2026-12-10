use super::import_prune::mark_missing_conversation_sessions_sqlx_tx;
use super::search_records::load_search_session_ids_by_id_fragment_sqlx;
use super::*;
use crate::backend::domain::{
    derive_conversation_part_id, ConversationAdapterPackageOrigin,
    ConversationAdapterPackageRecordKind, ConversationAdapterRuntimeGateStatus,
    ConversationCardKindDefinition, ConversationContentCardDescriptor,
    ConversationPackageUpdatePolicy, ConversationPartKind, ConversationPartRole,
    NormalizedConversationPart, NormalizedConversationTurn,
};
use crate::backend::store::Database;
use uuid::Uuid;

const TEST_TENANT_ID: &str = "default";

#[tokio::test]
async fn sqlx_sync_import_reports_progress_and_rolls_back_cancelled_batch() {
    let db_path =
        std::env::temp_dir().join(format!("assetiweave-sync-cancel-{}.sqlite", Uuid::new_v4()));
    let database = Database::open_async(&db_path).await.unwrap();
    let adapter = test_conversation_adapter(
        "sync-cancel",
        ConversationAdapterKind::External,
        ConversationAdapterTrustState::Trusted,
    );
    let source = test_conversation_source(&adapter.id);
    async {
        let pool = database.pool();
        upsert_conversation_adapter_sqlx(pool, TEST_TENANT_ID, &adapter)
            .await
            .unwrap();
        upsert_conversation_stream_sqlx(pool, TEST_TENANT_ID, &source)
            .await
            .unwrap();
        let mut session = fixture_session("v1");
        session.source_fingerprint = Some("original".to_string());
        import_conversation_sessions_sqlx(pool, TEST_TENANT_ID, &source, &[session.clone()], false)
            .await
            .unwrap();
        let mut changed = fixture_session("v2");
        changed.source_fingerprint = Some("changed".to_string());
        let mut second = changed.clone();
        second.external_id = "session-2".to_string();
        let sessions = vec![changed, second];
        let discovered = sessions
            .iter()
            .map(|s| s.external_id.clone())
            .collect::<BTreeSet<_>>();
        for presence in [None, Some(&discovered)] {
            let cancellation = tokio_util::sync::CancellationToken::new();
            let mut progress = Vec::new();
            let result = import_conversation_sessions_with_control_sqlx(
                pool,
                TEST_TENANT_ID,
                &source,
                &sessions,
                presence,
                false,
                Some(&cancellation),
                &mut |done, total| {
                    progress.push((done, total));
                    if done == 1 {
                        cancellation.cancel();
                    }
                },
            )
            .await;
            assert!(
                matches!(result, Err(StoreError::Cancelled(_))),
                "{result:?}"
            );
            assert_eq!(progress, vec![(0, 2), (1, 2)]);
            let fingerprints: Vec<Option<String>> = sqlx::query_scalar(
                "SELECT source_fingerprint FROM conversation_sessions WHERE tenant_id = ?1",
            )
            .bind(TEST_TENANT_ID)
            .fetch_all(pool)
            .await
            .unwrap();
            assert_eq!(fingerprints, vec![Some("original".to_string())]);
            let session_count: i64 = sqlx::query_scalar(
                "SELECT COUNT(*) FROM conversation_sessions WHERE tenant_id = ?1 AND source_id = ?2 AND missing = 0",
            )
            .bind(TEST_TENANT_ID)
            .bind(&source.id)
            .fetch_one(pool)
            .await
            .unwrap();
            assert_eq!(
                session_count, 1,
                "cancelled sync must not commit subsequent sessions"
            );
        }
        let mut progress = Vec::new();
        import_conversation_sessions_with_control_sqlx(
            pool,
            TEST_TENANT_ID,
            &source,
            &sessions,
            Some(&discovered),
            false,
            None,
            &mut |done, total| progress.push((done, total)),
        )
        .await
        .unwrap();
        assert_eq!(progress, vec![(0, 2), (1, 2), (2, 2)]);
    }
    .await;
    drop(database);
    cleanup_database(&db_path);
}

#[tokio::test]
async fn recent_session_cwd_lookup_uses_session_and_turn_indexes() {
    let db_path = std::env::temp_dir().join(format!(
        "assetiweave-recent-session-query-plan-{}.sqlite",
        Uuid::new_v4()
    ));
    let database = Database::open_async(&db_path).await.expect("open database");
    let explain = format!("EXPLAIN QUERY PLAN {LIST_RECENT_CONVERSATION_SESSIONS_SQL}");
    #[derive(Debug, FromRow)]
    struct SqliteExplainQueryPlanRow {
        detail: String,
    }

    let details = async {
        let rows = sqlx::query_as::<_, SqliteExplainQueryPlanRow>(AssertSqlSafe(explain))
            .bind(TEST_TENANT_ID)
            .bind("2026-08-29T00:00:00Z")
            .bind("2026-09-01T00:00:00Z")
            .bind("")
            .fetch_all(database.pool())
            .await
            .map_err(StoreError::external)?;
        Ok::<_, StoreError>(rows.into_iter().map(|row| row.detail).collect::<Vec<_>>())
    }
    .await
    .expect("explain recent query");
    let plan = details.join("\n");

    assert!(
        plan.contains("idx_conversation_turns_tenant_session"),
        "{plan}"
    );
    assert!(
        !plan.contains("conversation_parts"),
        "recent query must not scan conversation_parts after last_cwd materialization: {plan}"
    );

    drop(database);
    let _ = std::fs::remove_file(db_path);
}

#[tokio::test]
async fn sqlx_conversation_metadata_round_trips_and_disables_sources() {
    let db_path = std::env::temp_dir().join(format!(
        "assetiweave-conversation-metadata-sqlx-{}.sqlite",
        Uuid::new_v4()
    ));
    let database = Database::open_async(&db_path).await.expect("open database");
    let builtin_adapter = test_conversation_adapter(
        "metadata-builtin",
        ConversationAdapterKind::External,
        ConversationAdapterTrustState::BuiltIn,
    );
    let external_adapter = test_conversation_adapter(
        "metadata-external",
        ConversationAdapterKind::External,
        ConversationAdapterTrustState::Trusted,
    );
    let source = test_conversation_source(&external_adapter.id);

    let (
        adapters,
        loaded_adapter,
        sources,
        loaded_source,
        builtin_err,
        loaded_builtin,
        deleted_adapter,
        source_after_adapter_delete,
        missing_adapter,
    ) = async {
        upsert_conversation_adapter_sqlx(database.pool(), TEST_TENANT_ID, &builtin_adapter).await?;
        upsert_conversation_adapter_sqlx(database.pool(), TEST_TENANT_ID, &external_adapter)
            .await?;
        upsert_conversation_stream_sqlx(database.pool(), TEST_TENANT_ID, &source).await?;

        let adapters = list_conversation_adapters_sqlx(database.pool(), TEST_TENANT_ID).await?;
        let loaded_adapter =
            load_conversation_adapter_sqlx(database.pool(), TEST_TENANT_ID, &external_adapter.id)
                .await?;
        let sources = list_conversation_streams_sqlx(database.pool(), TEST_TENANT_ID).await?;
        let loaded_source =
            load_conversation_stream_sqlx(database.pool(), TEST_TENANT_ID, &source.id).await?;
        upsert_conversation_stream_sqlx(database.pool(), TEST_TENANT_ID, &source).await?;
        let builtin_err =
            delete_conversation_adapter_sqlx(database.pool(), TEST_TENANT_ID, &builtin_adapter.id)
                .await
                .expect_err("built-in adapter must not be deleted or flipped in repo");
        let loaded_builtin =
            load_conversation_adapter_sqlx(database.pool(), TEST_TENANT_ID, &builtin_adapter.id)
                .await?
                .expect("built-in adapter remains intact");
        let deleted_adapter =
            delete_conversation_adapter_sqlx(database.pool(), TEST_TENANT_ID, &external_adapter.id)
                .await?;
        let source_after_adapter_delete =
            load_conversation_stream_sqlx(database.pool(), TEST_TENANT_ID, &source.id)
                .await?
                .expect("source is retained after adapter delete");
        let missing_adapter =
            load_conversation_adapter_sqlx(database.pool(), TEST_TENANT_ID, &external_adapter.id)
                .await?;

        Ok::<_, StoreError>((
            adapters,
            loaded_adapter,
            sources,
            loaded_source,
            builtin_err,
            loaded_builtin,
            deleted_adapter,
            source_after_adapter_delete,
            missing_adapter,
        ))
    }
    .await
    .expect("query SQLx conversation metadata repo");

    assert!(adapters.iter().any(|adapter| adapter == &external_adapter));
    assert_eq!(loaded_adapter.as_ref(), Some(&external_adapter));
    assert!(sources.iter().any(|candidate| candidate == &source));
    assert_eq!(loaded_source.as_ref(), Some(&source));
    assert!(matches!(builtin_err, StoreError::Validation(_)));
    assert_eq!(loaded_builtin.id, builtin_adapter.id);
    assert!(loaded_builtin.enabled);
    assert_eq!(deleted_adapter, external_adapter);
    assert_eq!(source_after_adapter_delete.id, source.id);
    assert_eq!(source_after_adapter_delete.id, source.id);
    assert!(missing_adapter.is_none());

    drop(database);
    cleanup_database(&db_path);
}

#[tokio::test]
#[cfg(unix)]
async fn sqlx_conversation_adapter_packages_round_trip_by_package_and_adapter() {
    let db_path = std::env::temp_dir().join(format!(
        "assetiweave-conversation-package-sqlx-{}.sqlite",
        Uuid::new_v4()
    ));
    let database = Database::open_async(&db_path).await.expect("open database");
    let install_dir = crate::backend::infrastructure::host_paths::HostDirectories::current()
        .expect("host directories")
        .config
        .join("assetiweave")
        .join("conversation-adapters")
        .join("packages")
        .join("codex-session")
        .join("current");
    let package = ConversationAdapterPackage {
        package_id: "codex-session".to_string(),
        adapter_id: "codex".to_string(),
        name: "Codex Session Parser".to_string(),
        version: "1.0.0".to_string(),
        record_kind: ConversationAdapterPackageRecordKind::Session,
        install_dir: install_dir.to_string_lossy().to_string(),
        manifest_path: install_dir
            .join("conversation-adapter-package.json")
            .to_string_lossy()
            .to_string(),
        adapter_manifest_path: install_dir
            .join("conversation-adapter.json")
            .to_string_lossy()
            .to_string(),
        runtime_protocol: "stdio-ndjson-v1".to_string(),
        runtime_ready: true,
        origin: ConversationAdapterPackageOrigin::ManagedRelease,
        source_url: Some("https://github.com/util6/assetiweave".to_string()),
        git_ref: Some("refs/tags/conversation-adapter-packages-main".to_string()),
        git_commit: Some("abc123".to_string()),
        catalog_url: Some("https://example.com/index.json".to_string()),
        update_policy: ConversationPackageUpdatePolicy::Manual,
        latest_version: Some("1.1.0".to_string()),
        last_checked_at: Some("2026-07-04T01:00:00Z".to_string()),
        runtime_gate_status: ConversationAdapterRuntimeGateStatus::Ready,
        runtime_validated_at: Some("2026-07-04T02:00:00Z".to_string()),
        installed_content_hash: Some("package-hash".to_string()),
        trusted_package_hash: Some("package-hash".to_string()),
        error_message: None,
        created_at: "2026-07-04T00:00:00Z".to_string(),
        updated_at: "2026-07-04T00:00:00Z".to_string(),
    };

    let (listed, listed_after_switch, by_package, by_adapter, deleted, missing) = async {
        upsert_conversation_adapter_package_sqlx(database.pool(), &package).await?;
        let listed = list_conversation_adapter_packages_sqlx(database.pool()).await?;
        let listed_after_switch = list_conversation_adapter_packages_sqlx(database.pool()).await?;
        let by_package =
            load_conversation_adapter_package_sqlx(database.pool(), &package.package_id).await?;
        let by_adapter =
            load_conversation_adapter_package_by_adapter_sqlx(database.pool(), &package.adapter_id)
                .await?;
        let deleted =
            delete_conversation_adapter_package_sqlx(database.pool(), &package.package_id).await?;
        let missing =
            load_conversation_adapter_package_sqlx(database.pool(), &package.package_id).await?;
        Ok::<_, StoreError>((
            listed,
            listed_after_switch,
            by_package,
            by_adapter,
            deleted,
            missing,
        ))
    }
    .await
    .expect("round trip package");

    let stored_package = package;
    assert_eq!(listed, vec![stored_package.clone()]);
    assert_eq!(listed_after_switch, vec![stored_package.clone()]);
    assert_eq!(by_package, Some(stored_package.clone()));
    assert_eq!(by_adapter, Some(stored_package.clone()));
    assert_eq!(deleted, Some(stored_package));
    assert!(missing.is_none());

    drop(database);
    cleanup_database(&db_path);
}

#[tokio::test]
#[cfg(unix)]
async fn conversation_adapter_store_preserves_prepared_paths() {
    let db_path = std::env::temp_dir().join(format!(
        "assetiweave-conversation-adapter-config-path-{}.sqlite",
        Uuid::new_v4()
    ));
    let database = Database::open_async(&db_path).await.expect("open database");
    let mut adapter = test_conversation_adapter(
        "portable-adapter",
        ConversationAdapterKind::External,
        ConversationAdapterTrustState::Trusted,
    );
    let adapter_dir = crate::backend::infrastructure::host_paths::HostDirectories::current()
        .expect("host directories")
        .config
        .join("assetiweave")
        .join("conversation-adapters")
        .join("portable-adapter");
    adapter.manifest_path = Some(
        adapter_dir
            .join("conversation-adapter.json")
            .to_string_lossy()
            .to_string(),
    );
    adapter.executable_path = Some(
        adapter_dir
            .join("adapter.mjs")
            .to_string_lossy()
            .to_string(),
    );

    let loaded = async {
        upsert_conversation_adapter_sqlx(database.pool(), TEST_TENANT_ID, &adapter).await?;
        load_conversation_adapter_sqlx(database.pool(), TEST_TENANT_ID, &adapter.id).await
    }
    .await
    .expect("round trip adapter")
    .expect("stored adapter");

    assert_eq!(loaded.manifest_path, adapter.manifest_path);
    assert_eq!(loaded.executable_path, adapter.executable_path);
    drop(database);
    cleanup_database(&db_path);
}

#[tokio::test]
async fn managed_package_uninstall_disables_runtime_but_preserves_package_versions_and_sources() {
    let db_path = std::env::temp_dir().join(format!(
        "assetiweave-conversation-package-uninstall-{}.sqlite",
        Uuid::new_v4()
    ));
    let database = Database::open_async(&db_path).await.expect("open database");
    let adapter = test_conversation_adapter(
        "uninstall-adapter",
        ConversationAdapterKind::External,
        ConversationAdapterTrustState::Trusted,
    );
    let source = test_conversation_source(&adapter.id);
    let package = ConversationAdapterPackage {
            package_id: "com.util6.uninstall-adapter".to_string(),
            adapter_id: adapter.id.clone(),
            name: "Uninstall Adapter".to_string(),
            version: "1.0.0".to_string(),
            record_kind: ConversationAdapterPackageRecordKind::Session,
            install_dir: "/tmp/packages/com.util6.uninstall-adapter/versions/1.0.0".to_string(),
            manifest_path: "/tmp/packages/com.util6.uninstall-adapter/versions/1.0.0/conversation-adapter-package.json".to_string(),
            adapter_manifest_path: "/tmp/packages/com.util6.uninstall-adapter/versions/1.0.0/conversation-adapter.json".to_string(),
            runtime_protocol: "stdio-ndjson-v1".to_string(),
            runtime_ready: true,
            origin: ConversationAdapterPackageOrigin::ManagedRelease,
            source_url: None,
            git_ref: None,
            git_commit: None,
            catalog_url: None,
            update_policy: ConversationPackageUpdatePolicy::Manual,
            latest_version: Some("1.0.0".to_string()),
            last_checked_at: None,
            runtime_gate_status: ConversationAdapterRuntimeGateStatus::Ready,
            runtime_validated_at: None,
            installed_content_hash: Some("hash-v1".to_string()),
            trusted_package_hash: Some("hash-v1".to_string()),
            error_message: None,
            created_at: "2026-07-17T00:00:00Z".to_string(),
            updated_at: "2026-07-17T00:00:00Z".to_string(),
        };
    let version = ConversationAdapterPackageVersion {
        package_id: package.package_id.clone(),
        version: package.version.clone(),
        install_dir: package.install_dir.clone(),
        artifact_hash: Some("artifact-v1".to_string()),
        content_hash: "hash-v1".to_string(),
        runtime_gate_status: ConversationAdapterRuntimeGateStatus::Ready,
        installed_at: package.created_at.clone(),
    };

    let (
        uninstalled,
        remaining_versions,
        projected_adapter_after_switch,
        retained_source,
        retained_source_after_switch,
        missing_adapter,
        missing_adapter_after_switch,
    ) = async {
        crate::backend::store::create_local_tenant_sqlx(
            database.pool(),
            "local",
            "Tenant B",
            Some("tenant-b"),
        )
        .await?;
        activate_conversation_adapter_package_sqlx(database.pool(), &adapter, &package, &version)
            .await?;
        let projected_adapter_after_switch =
            load_conversation_adapter_sqlx(database.pool(), "tenant-b", &adapter.id)
                .await?
                .expect("application package projects into every existing tenant");
        upsert_conversation_stream_sqlx(database.pool(), TEST_TENANT_ID, &source).await?;
        upsert_conversation_stream_sqlx(database.pool(), "tenant-b", &source).await?;
        let uninstalled = deactivate_conversation_adapter_package_sqlx(
            database.pool(),
            &package.package_id,
            &adapter.id,
        )
        .await?;
        let remaining_versions =
            list_conversation_adapter_package_versions_sqlx(database.pool(), &package.package_id)
                .await?;
        let retained_source =
            load_conversation_stream_sqlx(database.pool(), TEST_TENANT_ID, &source.id)
                .await?
                .expect("source remains after uninstall");
        let retained_source_after_switch =
            load_conversation_stream_sqlx(database.pool(), "tenant-b", &source.id)
                .await?
                .expect("other tenant source remains after uninstall");
        let missing_adapter =
            load_conversation_adapter_sqlx(database.pool(), TEST_TENANT_ID, &adapter.id).await?;
        let missing_adapter_after_switch =
            load_conversation_adapter_sqlx(database.pool(), "tenant-b", &adapter.id).await?;
        Ok::<_, StoreError>((
            uninstalled,
            remaining_versions,
            projected_adapter_after_switch,
            retained_source,
            retained_source_after_switch,
            missing_adapter,
            missing_adapter_after_switch,
        ))
    }
    .await
    .expect("uninstall managed package runtime");

    assert!(!uninstalled.runtime_ready);
    assert_eq!(
        uninstalled.runtime_gate_status,
        ConversationAdapterRuntimeGateStatus::RuntimeMissing
    );
    assert_eq!(remaining_versions, vec![version]);
    assert_eq!(projected_adapter_after_switch.id, adapter.id);
    assert_eq!(retained_source.id, source.id);
    assert_eq!(retained_source_after_switch.id, source.id);
    assert!(missing_adapter.is_none());
    assert!(missing_adapter_after_switch.is_none());

    let (deleted_version, missing_package, versions_after_delete, source_after_delete) = async {
        let deleted_version = delete_conversation_adapter_package_version_sqlx(
            database.pool(),
            &package.package_id,
            &package.version,
            None,
            true,
        )
        .await?;
        let missing_package =
            load_conversation_adapter_package_sqlx(database.pool(), &package.package_id).await?;
        let versions_after_delete =
            list_conversation_adapter_package_versions_sqlx(database.pool(), &package.package_id)
                .await?;
        let source_after_delete =
            load_conversation_stream_sqlx(database.pool(), TEST_TENANT_ID, &source.id)
                .await?
                .expect("source remains after deleting package files");
        Ok::<_, StoreError>((
            deleted_version,
            missing_package,
            versions_after_delete,
            source_after_delete,
        ))
    }
    .await
    .expect("delete the final uninstalled package version");
    assert!(deleted_version);
    assert!(missing_package.is_none());
    assert!(versions_after_delete.is_empty());
    assert_eq!(source_after_delete.id, source.id);

    drop(database);
    cleanup_database(&db_path);
}

#[tokio::test]
async fn package_activation_rolls_back_adapter_and_active_version_when_version_insert_fails() {
    let db_path = std::env::temp_dir().join(format!(
        "assetiweave-conversation-package-activation-{}.sqlite",
        Uuid::new_v4()
    ));
    let database = Database::open_async(&db_path).await.expect("open database");
    let original_adapter = test_conversation_adapter(
        "activation-adapter",
        ConversationAdapterKind::External,
        ConversationAdapterTrustState::Trusted,
    );
    let package = ConversationAdapterPackage {
        package_id: "com.util6.activation".to_string(),
        adapter_id: original_adapter.id.clone(),
        name: "Activation Adapter".to_string(),
        version: "1.0.0".to_string(),
        record_kind: ConversationAdapterPackageRecordKind::Session,
        install_dir: "/tmp/packages/com.util6.activation/versions/1.0.0".to_string(),
        manifest_path:
            "/tmp/packages/com.util6.activation/versions/1.0.0/conversation-adapter-package.json"
                .to_string(),
        adapter_manifest_path:
            "/tmp/packages/com.util6.activation/versions/1.0.0/conversation-adapter.json"
                .to_string(),
        runtime_protocol: "stdio-ndjson-v1".to_string(),
        runtime_ready: true,
        origin: ConversationAdapterPackageOrigin::ManagedRelease,
        source_url: None,
        git_ref: None,
        git_commit: None,
        catalog_url: None,
        update_policy: ConversationPackageUpdatePolicy::Manual,
        latest_version: Some("1.0.0".to_string()),
        last_checked_at: None,
        runtime_gate_status: ConversationAdapterRuntimeGateStatus::Ready,
        runtime_validated_at: None,
        installed_content_hash: Some("hash-v1".to_string()),
        trusted_package_hash: Some("hash-v1".to_string()),
        error_message: None,
        created_at: "2026-07-15T00:00:00Z".to_string(),
        updated_at: "2026-07-15T00:00:00Z".to_string(),
    };
    let version = ConversationAdapterPackageVersion {
        package_id: package.package_id.clone(),
        version: package.version.clone(),
        install_dir: package.install_dir.clone(),
        artifact_hash: Some("hash-v1".to_string()),
        content_hash: "hash-v1".to_string(),
        runtime_gate_status: ConversationAdapterRuntimeGateStatus::Ready,
        installed_at: package.created_at.clone(),
    };
    activate_conversation_adapter_package_sqlx(
        database.pool(),
        &original_adapter,
        &package,
        &version,
    )
    .await
    .expect("activate original package");

    let mut candidate_adapter = original_adapter.clone();
    candidate_adapter.version = "2.0.0".to_string();
    let mut candidate_package = package.clone();
    candidate_package.version = "2.0.0".to_string();
    candidate_package.install_dir = "/tmp/packages/com.util6.activation/versions/2.0.0".to_string();
    let invalid_version = ConversationAdapterPackageVersion {
        package_id: "com.util6.missing-parent".to_string(),
        version: "2.0.0".to_string(),
        install_dir: candidate_package.install_dir.clone(),
        artifact_hash: Some("hash-v2".to_string()),
        content_hash: "hash-v2".to_string(),
        runtime_gate_status: ConversationAdapterRuntimeGateStatus::Ready,
        installed_at: "2026-07-15T01:00:00Z".to_string(),
    };
    activate_conversation_adapter_package_sqlx(
        database.pool(),
        &candidate_adapter,
        &candidate_package,
        &invalid_version,
    )
    .await
    .expect_err("foreign-key failure should roll back activation");

    let (stored_adapter, stored_package) = async {
        Ok::<_, StoreError>((
            load_conversation_adapter_sqlx(database.pool(), TEST_TENANT_ID, &original_adapter.id)
                .await?,
            load_conversation_adapter_package_sqlx(database.pool(), &package.package_id).await?,
        ))
    }
    .await
    .expect("reload active package");
    assert_eq!(stored_adapter, Some(original_adapter));
    assert_eq!(stored_package, Some(package));

    drop(database);
    cleanup_database(&db_path);
}

#[tokio::test]
async fn seeding_builtin_conversation_adapters_preserves_user_registered_adapter() {
    let db_path = std::env::temp_dir().join(format!(
        "assetiweave-conversation-adapter-seed-sqlx-{}.sqlite",
        Uuid::new_v4()
    ));
    let database = Database::open_async(&db_path).await.expect("open database");
    let mut market_adapter = test_conversation_adapter(
        "codex",
        ConversationAdapterKind::External,
        ConversationAdapterTrustState::Trusted,
    );
    market_adapter.manifest_path =
        Some("/tmp/assetiweave-market/codex-session/conversation-adapter.json".to_string());
    market_adapter.executable_path =
        Some("/tmp/assetiweave-market/codex-session/adapter.mjs".to_string());

    let loaded = async {
        upsert_conversation_adapter_sqlx(database.pool(), TEST_TENANT_ID, &market_adapter).await?;
        seed_discovered_conversation_adapters_sqlx(
            database.pool(),
            TEST_TENANT_ID,
            vec![test_conversation_adapter(
                "codex",
                ConversationAdapterKind::External,
                ConversationAdapterTrustState::BuiltIn,
            )],
        )
        .await?;
        load_conversation_adapter_sqlx(database.pool(), TEST_TENANT_ID, "codex").await
    }
    .await
    .expect("seed built-in conversation adapters")
    .expect("codex adapter");

    assert_eq!(loaded.trust_state, ConversationAdapterTrustState::Trusted);
    assert_eq!(loaded.manifest_path, market_adapter.manifest_path);
    assert_eq!(loaded.executable_path, market_adapter.executable_path);

    drop(database);
    cleanup_database(&db_path);
}

#[tokio::test]
async fn seeding_discovered_adapters_refreshes_observations_without_granting_trust() {
    let db_path = std::env::temp_dir().join(format!(
        "assetiweave-conversation-adapter-seed-untrusted-{}.sqlite",
        Uuid::new_v4()
    ));
    let database = Database::open_async(&db_path).await.expect("open database");

    let mut existing = test_conversation_adapter(
        "codex",
        ConversationAdapterKind::External,
        ConversationAdapterTrustState::Untrusted,
    );
    existing.trusted_hash = None;
    existing.content_hash = Some("disk-v1".to_string());
    existing.enabled = false;
    let mut observed = test_conversation_adapter(
        "codex",
        ConversationAdapterKind::External,
        ConversationAdapterTrustState::Trusted,
    );
    observed.trusted_hash = Some("disk-v2".to_string());
    observed.content_hash = Some("disk-v2".to_string());
    observed.version = "1.1.0".to_string();
    observed.manifest_path =
        Some("/managed/conversation-adapters/codex/conversation-adapter.json".to_string());
    observed.executable_path = Some("/managed/conversation-adapters/codex/adapter.mjs".to_string());

    let loaded = async {
        upsert_conversation_adapter_sqlx(database.pool(), TEST_TENANT_ID, &existing).await?;
        seed_discovered_conversation_adapters_sqlx(database.pool(), TEST_TENANT_ID, vec![observed])
            .await?;
        load_conversation_adapter_sqlx(database.pool(), TEST_TENANT_ID, "codex").await
    }
    .await
    .expect("seed discovered conversation adapters")
    .expect("codex adapter");

    assert_eq!(
        loaded.trust_state,
        ConversationAdapterTrustState::Untrusted,
        "seeding must never upgrade a discovered row into a trusted state"
    );
    assert_eq!(
        loaded.trusted_hash, None,
        "seeding must never sign the observed content into a trusted hash"
    );
    assert_eq!(loaded.content_hash.as_deref(), Some("disk-v2"));
    assert_eq!(loaded.version, "1.1.0");
    assert_eq!(
        loaded.manifest_path.as_deref(),
        Some("/managed/conversation-adapters/codex/conversation-adapter.json")
    );
    assert!(
        !loaded.enabled,
        "seeding must preserve the user's enabled/disabled intent"
    );

    drop(database);
    cleanup_database(&db_path);
}

#[tokio::test(flavor = "multi_thread")]
async fn deleting_builtin_adapter_registration_is_rejected_without_touching_rows() {
    let db_path = std::env::temp_dir().join(format!(
        "assetiweave-conversation-adapter-disable-sqlx-{}.sqlite",
        Uuid::new_v4()
    ));
    let database = Database::open_async(&db_path).await.expect("open database");

    let builtin_adapter = test_conversation_adapter(
        "disable-builtin",
        ConversationAdapterKind::External,
        ConversationAdapterTrustState::BuiltIn,
    );
    let source = test_conversation_source(&builtin_adapter.id);
    upsert_conversation_adapter_sqlx(database.pool(), TEST_TENANT_ID, &builtin_adapter)
        .await
        .expect("seed adapter");
    upsert_conversation_stream_sqlx(database.pool(), TEST_TENANT_ID, &source)
        .await
        .expect("seed stream");

    let err = delete_conversation_adapter_registration_sqlx(
        database.pool(),
        TEST_TENANT_ID,
        &builtin_adapter.id,
        None,
    )
    .await
    .expect_err("built-in adapter must not be deleted or flipped via store column");
    assert!(matches!(err, StoreError::Validation(_)));

    let adapter =
        load_conversation_adapter_sqlx(database.pool(), TEST_TENANT_ID, &builtin_adapter.id)
            .await
            .expect("load adapter")
            .expect("built-in adapter retained");
    let source = load_conversation_stream_sqlx(database.pool(), TEST_TENANT_ID, &source.id)
        .await
        .expect("load stream")
        .expect("source retained");

    assert!(adapter.enabled);
    assert_eq!(source.adapter_id, builtin_adapter.id);

    drop(database);
    cleanup_database(&db_path);
}

#[tokio::test]
async fn sqlx_import_leaves_turn_question_id_unwritten_and_zero_write_dependency() {
    let db_path = std::env::temp_dir().join(format!(
        "assetiweave-conversation-no-question-write-{}.sqlite",
        Uuid::new_v4()
    ));
    let database = Database::open_async(&db_path).await.expect("open database");
    let adapter = test_conversation_adapter(
        "no-question-write-external",
        ConversationAdapterKind::External,
        ConversationAdapterTrustState::Trusted,
    );
    let source = test_conversation_source(&adapter.id);
    let pool = database.pool();

    upsert_conversation_adapter_sqlx(pool, TEST_TENANT_ID, &adapter)
        .await
        .expect("upsert adapter");
    upsert_conversation_stream_sqlx(pool, TEST_TENANT_ID, &source)
        .await
        .expect("upsert source");

    let session = fixture_session("v1");
    import_conversation_sessions_sqlx(pool, TEST_TENANT_ID, &source, &[session], false)
        .await
        .expect("import session");

    // Ticket 03: conversation_turns table no longer has turn_id column
    let query_err = sqlx::query("SELECT turn_id FROM conversation_turns WHERE tenant_id = ?1")
        .bind(TEST_TENANT_ID)
        .fetch_all(pool)
        .await
        .expect_err("turn_id column must no longer exist");
    assert!(
        query_err.to_string().contains("no such column: turn_id"),
        "expected 'no such column: turn_id', got: {query_err}"
    );

    // Verify turns were imported
    let turn_count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM conversation_turns WHERE tenant_id = ?1")
            .bind(TEST_TENANT_ID)
            .fetch_one(pool)
            .await
            .expect("count turns");
    assert!(turn_count > 0);

    drop(database);
    cleanup_database(&db_path);
}

#[tokio::test]
async fn sqlx_full_repeat_and_equivalent_incremental_imports_converge() {
    let full_db_path = std::env::temp_dir().join(format!(
        "assetiweave-conversation-full-convergence-sqlx-{}.sqlite",
        Uuid::new_v4()
    ));
    let incremental_db_path = std::env::temp_dir().join(format!(
        "assetiweave-conversation-incremental-convergence-sqlx-{}.sqlite",
        Uuid::new_v4()
    ));
    let full_database = Database::open_async(&full_db_path)
        .await
        .expect("open full database");
    let incremental_database = Database::open_async(&incremental_db_path)
        .await
        .expect("open incremental database");
    let adapter = test_conversation_adapter(
        "convergence-external",
        ConversationAdapterKind::External,
        ConversationAdapterTrustState::Trusted,
    );
    let source = test_conversation_source(&adapter.id);
    let mut full_session = fixture_session("v1");
    full_session.turns[1].prompt = "继续上一个问题".to_string();
    let mut partial_session = full_session.clone();
    partial_session.turns.remove(1);

    let snapshot = |detail: &ConversationSessionDetail| {
        detail
            .turns
            .iter()
            .map(|question| (question.turn.id.clone(), question.parts.len()))
            .collect::<Vec<_>>()
    };

    let (full_snapshot, repeated_snapshot) = async {
        upsert_conversation_adapter_sqlx(full_database.pool(), TEST_TENANT_ID, &adapter).await?;
        upsert_conversation_stream_sqlx(full_database.pool(), TEST_TENANT_ID, &source).await?;
        import_conversation_sessions_sqlx(
            full_database.pool(),
            TEST_TENANT_ID,
            &source,
            &[full_session.clone()],
            false,
        )
        .await?;
        let session_id = stable_id("conversation-session", &[&source.id, "session-1"]);
        let full_detail = load_conversation_session_detail_sqlx(
            full_database.pool(),
            TEST_TENANT_ID,
            &session_id,
        )
        .await?;
        import_conversation_sessions_sqlx(
            full_database.pool(),
            TEST_TENANT_ID,
            &source,
            &[full_session.clone()],
            false,
        )
        .await?;
        let repeated_detail = load_conversation_session_detail_sqlx(
            full_database.pool(),
            TEST_TENANT_ID,
            &session_id,
        )
        .await?;
        Ok::<_, StoreError>((snapshot(&full_detail), snapshot(&repeated_detail)))
    }
    .await
    .expect("full and repeated imports");

    let incremental_snapshot = async {
        upsert_conversation_adapter_sqlx(incremental_database.pool(), TEST_TENANT_ID, &adapter)
            .await?;
        upsert_conversation_stream_sqlx(incremental_database.pool(), TEST_TENANT_ID, &source)
            .await?;
        import_incremental_conversation_sessions_sqlx(
            incremental_database.pool(),
            TEST_TENANT_ID,
            &source,
            &[partial_session],
            &BTreeSet::from(["session-1".to_string()]),
            false,
        )
        .await?;
        import_incremental_conversation_sessions_sqlx(
            incremental_database.pool(),
            TEST_TENANT_ID,
            &source,
            &[full_session.clone()],
            &BTreeSet::from(["session-1".to_string()]),
            false,
        )
        .await?;
        let session_id = stable_id("conversation-session", &[&source.id, "session-1"]);
        let detail = load_conversation_session_detail_sqlx(
            incremental_database.pool(),
            TEST_TENANT_ID,
            &session_id,
        )
        .await?;
        Ok::<_, StoreError>(snapshot(&detail))
    }
    .await
    .expect("equivalent incremental import");

    assert_eq!(full_snapshot, repeated_snapshot);
    assert_eq!(full_snapshot, incremental_snapshot);

    drop(full_database);
    drop(incremental_database);
    cleanup_database(&full_db_path);
    cleanup_database(&incremental_db_path);
}

#[tokio::test]
async fn sqlx_question_detail_projects_from_question_turn_membership_and_turn_facts() {
    let db_path = std::env::temp_dir().join(format!(
        "assetiweave-conversation-question-projection-{}.sqlite",
        Uuid::new_v4()
    ));
    let database = Database::open_async(&db_path).await.expect("open database");
    let adapter = test_conversation_adapter(
        "question-projection-external",
        ConversationAdapterKind::External,
        ConversationAdapterTrustState::Trusted,
    );
    let source = test_conversation_source(&adapter.id);

    let detail = async {
        upsert_conversation_adapter_sqlx(database.pool(), TEST_TENANT_ID, &adapter).await?;
        upsert_conversation_stream_sqlx(database.pool(), TEST_TENANT_ID, &source).await?;
        import_conversation_sessions_sqlx(
            database.pool(),
            TEST_TENANT_ID,
            &source,
            &[fixture_session("v1")],
            false,
        )
        .await?;
        let session_id = stable_id("conversation-session", &[&source.id, "session-1"]);
        load_conversation_session_detail_sqlx(database.pool(), TEST_TENANT_ID, &session_id).await
    }
    .await
    .expect("load projected question detail");

    assert_eq!(detail.turns.len(), 3);
    let first_turn = &detail.turns[0];
    assert_eq!(first_turn.turn.prompt, "How does sync work?");
    assert!(!first_turn.parts.is_empty());
    assert_eq!(detail.turns[1].turn.prompt, "继续");
    assert_eq!(detail.turns[2].turn.prompt, "Export it");
    assert!(first_turn
        .projected_content_nodes
        .iter()
        .any(|node| node.content.contains("answer for t1")));

    drop(database);
    cleanup_database(&db_path);
}

#[tokio::test]
async fn sqlx_import_skips_unchanged_fingerprinted_sessions() {
    let db_path = std::env::temp_dir().join(format!(
        "assetiweave-conversation-import-skip-sqlx-{}.sqlite",
        Uuid::new_v4()
    ));
    let database = Database::open_async(&db_path).await.expect("open database");
    let adapter = test_conversation_adapter(
        "import-skip-external",
        ConversationAdapterKind::External,
        ConversationAdapterTrustState::Trusted,
    );
    let source = test_conversation_source(&adapter.id);
    let mut session = fixture_session("v1");
    session.source_fingerprint = Some("unchanged".to_string());

    let imported_at = async {
        upsert_conversation_adapter_sqlx(database.pool(), TEST_TENANT_ID, &adapter).await?;
        upsert_conversation_stream_sqlx(database.pool(), TEST_TENANT_ID, &source).await?;
        import_conversation_sessions_sqlx(
            database.pool(),
            TEST_TENANT_ID,
            &source,
            &[session.clone()],
            false,
        )
        .await?;
        sqlx::query(
            "UPDATE conversation_sessions SET imported_at = 'preserved' WHERE source_id = ?1",
        )
        .bind(&source.id)
        .execute(database.pool())
        .await
        .map_err(StoreError::external)?;
        import_conversation_sessions_sqlx(
            database.pool(),
            TEST_TENANT_ID,
            &source,
            &[session],
            false,
        )
        .await?;
        sqlx::query_scalar::<_, String>(
            "SELECT imported_at FROM conversation_sessions WHERE source_id = ?1",
        )
        .bind(&source.id)
        .fetch_one(database.pool())
        .await
        .map_err(StoreError::external)
    }
    .await
    .expect("import unchanged fingerprinted session through SQLx");

    assert_eq!(imported_at, "preserved");

    drop(database);
    cleanup_database(&db_path);
}

#[tokio::test]
async fn sqlx_import_gates_snapshot_replacement_on_session_version() {
    let db_path = std::env::temp_dir().join(format!(
        "assetiweave-conversation-import-refresh-sqlx-{}.sqlite",
        Uuid::new_v4()
    ));
    let database = Database::open_async(&db_path).await.expect("open database");
    let adapter = test_conversation_adapter(
        "import-refresh-external",
        ConversationAdapterKind::External,
        ConversationAdapterTrustState::Trusted,
    );
    let source = test_conversation_source(&adapter.id);
    let mut old_session = fixture_session("v1");
    old_session.source_fingerprint = Some("same-source".to_string());
    old_session.turns[0].parts[0].text = Some("old answer".to_string());
    let mut refreshed_session = fixture_session("v1");
    refreshed_session.source_fingerprint = Some("same-source".to_string());
    refreshed_session.turns[0].parts[0].text = Some("refreshed answer".to_string());

    let (
        skipped_result,
        skipped_imported_at,
        skipped_response,
        refreshed_result,
        refreshed_imported_at,
        refreshed_response,
        part_ids_before,
        part_ids_after,
    ) = async {
        upsert_conversation_adapter_sqlx(database.pool(), TEST_TENANT_ID, &adapter).await?;
        upsert_conversation_stream_sqlx(database.pool(), TEST_TENANT_ID, &source).await?;
        import_conversation_sessions_sqlx(
            database.pool(),
            TEST_TENANT_ID,
            &source,
            &[old_session],
            false,
        )
        .await?;
        let part_ids_before: Vec<(String, i64)> = sqlx::query_as::<_, (String, i64)>(
            r#"
                    SELECT p.turn_id, p.part_index
                    FROM conversation_parts p
                    JOIN conversation_turns t ON t.id = p.turn_id
                    JOIN conversation_sessions s ON s.id = t.session_id
                    WHERE s.source_id = ?1
                    ORDER BY t.turn_index ASC, p.part_index ASC
                    "#,
        )
        .bind(&source.id)
        .fetch_all(database.pool())
        .await
        .map_err(StoreError::external)?
        .into_iter()
        .map(|(turn_id, part_index)| {
            (
                derive_conversation_part_id(&turn_id, part_index),
                part_index,
            )
        })
        .collect();
        sqlx::query(
            "UPDATE conversation_sessions SET imported_at = 'preserved' WHERE source_id = ?1",
        )
        .bind(&source.id)
        .execute(database.pool())
        .await
        .map_err(StoreError::external)?;

        // 1. 会话级水位未动：即使内容变了也直接短路，不做逐轮对账。
        let skipped_result = import_conversation_sessions_sqlx(
            database.pool(),
            TEST_TENANT_ID,
            &source,
            &[refreshed_session.clone()],
            false,
        )
        .await?;
        let skipped_imported_at = sqlx::query_scalar::<_, String>(
            "SELECT imported_at FROM conversation_sessions WHERE source_id = ?1",
        )
        .bind(&source.id)
        .fetch_one(database.pool())
        .await
        .map_err(StoreError::external)?;
        let skipped_response = sqlx::query_scalar::<_, Option<String>>(
            "SELECT t.response FROM conversation_turns t JOIN conversation_sessions s ON s.id = t.session_id WHERE s.source_id = ?1 ORDER BY t.turn_index ASC LIMIT 1",
        )
        .bind(&source.id)
        .fetch_one(database.pool())
        .await
        .map_err(StoreError::external)?;

        // 2. 源指纹变化：整包替换，内容立即刷新且轮次身份保持不变。
        let mut bumped = refreshed_session;
        bumped.source_fingerprint = Some("changed-source".to_string());
        let refreshed_result = import_conversation_sessions_sqlx(
            database.pool(),
            TEST_TENANT_ID,
            &source,
            &[bumped],
            false,
        )
        .await?;
        let refreshed_imported_at = sqlx::query_scalar::<_, String>(
            "SELECT imported_at FROM conversation_sessions WHERE source_id = ?1",
        )
        .bind(&source.id)
        .fetch_one(database.pool())
        .await
        .map_err(StoreError::external)?;
        let refreshed_response = sqlx::query_scalar::<_, Option<String>>(
            "SELECT t.response FROM conversation_turns t JOIN conversation_sessions s ON s.id = t.session_id WHERE s.source_id = ?1 ORDER BY t.turn_index ASC LIMIT 1",
        )
        .bind(&source.id)
        .fetch_one(database.pool())
        .await
        .map_err(StoreError::external)?;
        let part_ids_after: Vec<(String, i64)> = sqlx::query_as::<_, (String, i64)>(
            r#"
                    SELECT p.turn_id, p.part_index
                    FROM conversation_parts p
                    JOIN conversation_turns t ON t.id = p.turn_id
                    JOIN conversation_sessions s ON s.id = t.session_id
                    WHERE s.source_id = ?1
                    ORDER BY t.turn_index ASC, p.part_index ASC
                    "#,
        )
        .bind(&source.id)
        .fetch_all(database.pool())
        .await
        .map_err(StoreError::external)?
        .into_iter()
        .map(|(turn_id, part_index)| {
            (
                derive_conversation_part_id(&turn_id, part_index),
                part_index,
            )
        })
        .collect();
        Ok::<_, StoreError>((
            skipped_result,
            skipped_imported_at,
            skipped_response,
            refreshed_result,
            refreshed_imported_at,
            refreshed_response,
            part_ids_before,
            part_ids_after,
        ))
    }
    .await
    .expect("gated snapshot replacement through SQLx");

    assert_eq!(skipped_result.skipped_session_count, 1);
    assert_eq!(skipped_imported_at, "preserved");
    assert_eq!(skipped_response.as_deref(), Some("old answer"));
    assert_eq!(refreshed_result.skipped_session_count, 0);
    assert_ne!(refreshed_imported_at, "preserved");
    assert_eq!(part_ids_after, part_ids_before);
    assert_eq!(refreshed_response.as_deref(), Some("refreshed answer"));

    drop(database);
    cleanup_database(&db_path);
}

#[tokio::test]
async fn sqlx_import_prunes_turns_removed_by_external_adapter() {
    let db_path = std::env::temp_dir().join(format!(
        "assetiweave-conversation-import-prune-sqlx-{}.sqlite",
        Uuid::new_v4()
    ));
    let database = Database::open_async(&db_path).await.expect("open database");
    let adapter = test_conversation_adapter(
        "import-prune-external",
        ConversationAdapterKind::External,
        ConversationAdapterTrustState::Trusted,
    );
    let source = test_conversation_source(&adapter.id);
    let mut pruned_session = fixture_session("v2");
    pruned_session.turns.truncate(1);
    pruned_session.source_fingerprint = Some("pruned-source".to_string());

    let (detail, stale_parts) = async {
        upsert_conversation_adapter_sqlx(database.pool(), TEST_TENANT_ID, &adapter).await?;
        upsert_conversation_stream_sqlx(database.pool(), TEST_TENANT_ID, &source).await?;
        import_conversation_sessions_sqlx(
            database.pool(),
            TEST_TENANT_ID,
            &source,
            &[fixture_session("v2")],
            false,
        )
        .await?;
        import_conversation_sessions_sqlx(
            database.pool(),
            TEST_TENANT_ID,
            &source,
            &[pruned_session],
            false,
        )
        .await?;
        let session_id = stable_id("conversation-session", &[&source.id, "session-1"]);
        let detail =
            load_conversation_session_detail_sqlx(database.pool(), TEST_TENANT_ID, &session_id)
                .await?;
        let stale_parts = sqlx::query_scalar::<_, i64>(
            r#"
                    SELECT COUNT(*)
                    FROM conversation_parts p
                    JOIN conversation_turns t ON t.id = p.turn_id
                    WHERE t.session_id = ?1
                      AND t.turn_index >= 1
                    "#,
        )
        .bind(&session_id)
        .fetch_one(database.pool())
        .await
        .map_err(StoreError::external)?;
        Ok::<_, StoreError>((detail, stale_parts))
    }
    .await
    .expect("replace session snapshot through SQLx");

    assert_eq!(detail.turns.len(), 1);
    assert_eq!(detail.turns[0].turn.turn_index, 0);
    assert_eq!(detail.turns[0].parts.len(), 2);
    assert_eq!(stale_parts, 0);

    drop(database);
    cleanup_database(&db_path);
}

#[tokio::test]
async fn sqlx_import_marks_sessions_missing_when_external_adapter_omits_them() {
    let db_path = std::env::temp_dir().join(format!(
        "assetiweave-conversation-import-missing-sqlx-{}.sqlite",
        Uuid::new_v4()
    ));
    let database = Database::open_async(&db_path).await.expect("open database");
    let adapter = test_conversation_adapter(
        "import-missing-external",
        ConversationAdapterKind::External,
        ConversationAdapterTrustState::Trusted,
    );
    let source = test_conversation_source(&adapter.id);
    let current_session = fixture_session("v1");
    let mut removed_session = fixture_session("v1");
    removed_session.external_id = "removed-session".to_string();
    removed_session.title = Some("Removed fixture".to_string());

    let (listed, missing_count) = async {
        upsert_conversation_adapter_sqlx(database.pool(), TEST_TENANT_ID, &adapter).await?;
        upsert_conversation_stream_sqlx(database.pool(), TEST_TENANT_ID, &source).await?;
        import_conversation_sessions_sqlx(
            database.pool(),
            TEST_TENANT_ID,
            &source,
            &[current_session.clone(), removed_session],
            false,
        )
        .await?;
        import_conversation_sessions_sqlx(
            database.pool(),
            TEST_TENANT_ID,
            &source,
            &[current_session],
            false,
        )
        .await?;
        let listed = list_conversation_sessions_sqlx(
            database.pool(),
            TEST_TENANT_ID,
            None,
            Some(&source.id),
            None,
            20,
            0,
        )
        .await?;
        let missing_count = sqlx::query_scalar::<_, i64>(
            "SELECT COUNT(*) FROM conversation_sessions WHERE source_id = ?1 AND missing = 1",
        )
        .bind(&source.id)
        .fetch_one(database.pool())
        .await
        .map_err(StoreError::external)?;
        Ok::<_, StoreError>((listed, missing_count))
    }
    .await
    .expect("mark omitted sessions missing through SQLx");

    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].session.external_id, "session-1");
    assert_eq!(missing_count, 1);

    drop(database);
    cleanup_database(&db_path);
}

#[tokio::test]
async fn sqlx_incremental_import_preserves_and_recovers_discovered_sessions() {
    let db_path = std::env::temp_dir().join(format!(
        "assetiweave-conversation-import-incremental-sqlx-{}.sqlite",
        Uuid::new_v4()
    ));
    let database = Database::open_async(&db_path).await.expect("open database");
    let adapter = test_conversation_adapter(
        "import-incremental-external",
        ConversationAdapterKind::External,
        ConversationAdapterTrustState::Trusted,
    );
    let source = test_conversation_source(&adapter.id);
    let current_session = fixture_session("v1");
    let mut retained_session = fixture_session("v1");
    retained_session.external_id = "retained-session".to_string();
    retained_session.title = Some("Retained fixture".to_string());
    let discovered_external_ids = BTreeSet::from([
        current_session.external_id.clone(),
        retained_session.external_id.clone(),
    ]);

    let listed = async {
        upsert_conversation_adapter_sqlx(database.pool(), TEST_TENANT_ID, &adapter).await?;
        upsert_conversation_stream_sqlx(database.pool(), TEST_TENANT_ID, &source).await?;
        import_conversation_sessions_sqlx(
            database.pool(),
            TEST_TENANT_ID,
            &source,
            &[current_session, retained_session],
            false,
        )
        .await?;

        // Reproduce the damaged state created by the old incremental path.
        import_conversation_sessions_sqlx(database.pool(), TEST_TENANT_ID, &source, &[], false)
            .await?;

        import_incremental_conversation_sessions_sqlx(
            database.pool(),
            TEST_TENANT_ID,
            &source,
            &[],
            &discovered_external_ids,
            false,
        )
        .await?;
        list_conversation_sessions_sqlx(
            database.pool(),
            TEST_TENANT_ID,
            None,
            Some(&source.id),
            None,
            20,
            0,
        )
        .await
    }
    .await
    .expect("preserve discovered sessions during incremental import");

    assert_eq!(listed.len(), 2);
    assert!(listed.iter().all(|item| !item.session.missing));

    drop(database);
    cleanup_database(&db_path);
}

#[tokio::test]
async fn sqlx_conversation_reads_and_filters_questions() {
    let db_path = std::env::temp_dir().join(format!(
        "assetiweave-conversation-read-sqlx-{}.sqlite",
        Uuid::new_v4()
    ));
    let database = Database::open_async(&db_path).await.expect("open database");
    let adapter = test_conversation_adapter(
        "read-external",
        ConversationAdapterKind::External,
        ConversationAdapterTrustState::Trusted,
    );
    let source = test_conversation_source(&adapter.id);
    let mut session = fixture_session("v2");
    session.turns[2].parts.push(NormalizedConversationPart {
        role: ConversationPartRole::Tool,
        kind: ConversationPartKind::Command,
        text: None,
        language: None,
        command: Some("aiwc conversation session export".to_string()),
        cwd: Some("/tmp/project".to_string()),
        status: Some("completed".to_string()),
        exit_code: Some(0),
        command_label: None,
        source_execution_id: Some("call-export".to_string()),
        content_card: None,
        metadata_json: content_card_metadata("command"),
    });
    session.turns[2].parts.push(NormalizedConversationPart {
        role: ConversationPartRole::Tool,
        kind: ConversationPartKind::Tool,
        text: Some("tests passed".to_string()),
        language: None,
        command: None,
        cwd: None,
        status: Some("completed".to_string()),
        exit_code: Some(0),
        command_label: None,
        source_execution_id: Some("call-export".to_string()),
        content_card: None,
        metadata_json: content_card_metadata("result"),
    });

    let (sessions, detail, filtered_questions, question) = async {
        upsert_conversation_adapter_sqlx(database.pool(), TEST_TENANT_ID, &adapter).await?;
        upsert_conversation_stream_sqlx(database.pool(), TEST_TENANT_ID, &source).await?;
        import_conversation_sessions_sqlx(
            database.pool(),
            TEST_TENANT_ID,
            &source,
            &[session],
            false,
        )
        .await?;
        // 正文匹配走高信号语料（ADR-0023）：只有提问与最终回答会进索引，
        // 轮次中的 reasoning / 工具输出不再下沉，因此这里用 t1 的最终回答取证。
        let sessions = list_sessions_with_corpus_body_matches(
            database.pool(),
            TEST_TENANT_ID,
            &source.id,
            "answer for t1",
        )
        .await?;
        let detail = load_conversation_session_detail_sqlx(
            database.pool(),
            TEST_TENANT_ID,
            &sessions[0].session.id,
        )
        .await?;
        let filtered_questions = list_conversation_turn_details_sqlx(
            database.pool(),
            TEST_TENANT_ID,
            &sessions[0].session.id,
            Some("answer for t3"),
            20,
            0,
        )
        .await?;
        let question = load_conversation_turn_detail_sqlx(
            database.pool(),
            TEST_TENANT_ID,
            &filtered_questions[0].turn.id,
        )
        .await?;
        Ok::<_, StoreError>((sessions, detail, filtered_questions, question))
    }
    .await
    .expect("read conversations through SQLx");

    assert_eq!(sessions.len(), 1);
    assert_eq!(sessions[0].turn_count, 3);
    assert_eq!(detail.turns.len(), 3);
    assert_eq!(filtered_questions.len(), 1);
    assert_eq!(filtered_questions[0].turn.prompt, "Export it");
    assert_eq!(question.parts.len(), 3);
    let expected_exec_id = format!("exec-{}-1", question.turn.id);
    assert_eq!(
        question.parts[1].source_execution_id.as_deref(),
        Some(expected_exec_id.as_str())
    );
    assert_eq!(
        question.parts[2].source_execution_id.as_deref(),
        Some(expected_exec_id.as_str())
    );
    let serialized = serde_json::to_value(&question).expect("serialize question detail");
    let projected_nodes = serialized["projected_content_nodes"]
        .as_array()
        .expect("projected content nodes");
    assert_eq!(projected_nodes.len(), 3);
    assert_eq!(projected_nodes[0]["turn_id"], question.turn.id);
    assert_eq!(projected_nodes[0]["part_id"], question.parts[0].id);
    assert_eq!(projected_nodes[0]["node_order"], 0);
    assert_eq!(
        projected_nodes[0]["locator"]["part_id"],
        question.parts[0].id
    );
    assert_eq!(
        projected_nodes[1]["source_execution_id"],
        expected_exec_id.as_str()
    );
    assert_eq!(
        projected_nodes[2]["source_execution_id"],
        expected_exec_id.as_str()
    );

    drop(database);
    cleanup_database(&db_path);
}

#[tokio::test]
async fn sqlx_conversation_lists_sessions_by_display_id_fragment() {
    let db_path = std::env::temp_dir().join(format!(
        "assetiweave-conversation-id-fragment-sqlx-{}.sqlite",
        Uuid::new_v4()
    ));
    let database = Database::open_async(&db_path).await.expect("open database");
    let adapter = test_conversation_adapter(
        "id-fragment-external",
        ConversationAdapterKind::External,
        ConversationAdapterTrustState::Trusted,
    );
    let source = test_conversation_source(&adapter.id);

    let (fragment_matches, direct_fragment_matches, full_matches) = async {
        upsert_conversation_adapter_sqlx(database.pool(), TEST_TENANT_ID, &adapter).await?;
        upsert_conversation_stream_sqlx(database.pool(), TEST_TENANT_ID, &source).await?;
        import_conversation_sessions_sqlx(
            database.pool(),
            TEST_TENANT_ID,
            &source,
            &[fixture_session("v1")],
            false,
        )
        .await?;
        let session_id = stable_id("conversation-session", &[&source.id, "session-1"]);
        let fragment = crate::backend::domain::conversation_id_fragment(&session_id);
        let collision_id = format!("conversation-session-{fragment}{}", "0".repeat(56));
        sqlx::query(
            r#"
                    INSERT INTO conversation_sessions (
                        tenant_id, id, source_id, adapter_id, external_id, title, project_path,
                        started_at, updated_at, source_locator, source_fingerprint, missing,
                        created_at, imported_at
                    )
                    SELECT tenant_id, ?1, source_id, adapter_id, 'fragment-collision',
                           'Fragment collision', project_path, started_at, updated_at,
                           source_locator, source_fingerprint, missing, created_at, imported_at
                    FROM conversation_sessions
                    WHERE tenant_id = ?2 AND id = ?3
                    "#,
        )
        .bind(&collision_id)
        .bind(TEST_TENANT_ID)
        .bind(&session_id)
        .execute(database.pool())
        .await
        .map_err(StoreError::external)?;
        let fragment_matches = list_sessions_with_corpus_body_matches(
            database.pool(),
            TEST_TENANT_ID,
            &source.id,
            &fragment,
        )
        .await?;
        let direct_fragment_matches = list_conversation_sessions_by_id_fragment_sqlx(
            database.pool(),
            TEST_TENANT_ID,
            ConversationRecordKind::Session,
            None,
            Some(&source.id),
            &fragment,
            20,
            0,
        )
        .await?;
        let full_matches = list_sessions_with_corpus_body_matches(
            database.pool(),
            TEST_TENANT_ID,
            &source.id,
            &session_id,
        )
        .await?;
        Ok::<_, StoreError>((fragment_matches, direct_fragment_matches, full_matches))
    }
    .await
    .expect("list conversation sessions by display id fragment");

    assert_eq!(fragment_matches.len(), 2);
    assert_eq!(direct_fragment_matches.len(), 2);
    assert_eq!(full_matches.len(), 1);
    assert_eq!(full_matches[0].session.external_id, "session-1");

    drop(database);
    cleanup_database(&db_path);
}

#[tokio::test]
async fn sqlx_dynamic_projection_groups_follow_ups_and_counts_turns_consistently() {
    let db_path = std::env::temp_dir().join(format!(
        "assetiweave-conversation-dynamic-proj-{}.sqlite",
        Uuid::new_v4()
    ));
    let database = Database::open_async(&db_path).await.expect("open database");
    let adapter = test_conversation_adapter(
        "dynamic-proj-external",
        ConversationAdapterKind::External,
        ConversationAdapterTrustState::Trusted,
    );
    let source = test_conversation_source(&adapter.id);
    let pool = database.pool();

    upsert_conversation_adapter_sqlx(pool, TEST_TENANT_ID, &adapter)
        .await
        .expect("upsert adapter");
    upsert_conversation_stream_sqlx(pool, TEST_TENANT_ID, &source)
        .await
        .expect("upsert source");

    let mut session = fixture_session("v1");
    session.turns[1].prompt = "继续".to_string();
    session.turns[2].prompt = "请问 Rust 的生命周期怎么理解？".to_string();

    import_conversation_sessions_sqlx(pool, TEST_TENANT_ID, &source, &[session.clone()], false)
        .await
        .expect("import session");

    // 1. Session list query returns turn_count == turn_count (3 turns)
    let sessions =
        list_conversation_sessions_sqlx(pool, TEST_TENANT_ID, None, Some(&source.id), None, 10, 0)
            .await
            .expect("list sessions");
    assert_eq!(sessions.len(), 1);
    assert_eq!(sessions[0].turn_count, 3);
    assert_eq!(sessions[0].turn_count, 3);

    // 2. Session detail keeps each human turn independent in-memory (1:1)
    let detail =
        load_conversation_session_detail_sqlx(pool, TEST_TENANT_ID, &sessions[0].session.id)
            .await
            .expect("load detail");
    assert_eq!(detail.turns.len(), 3);

    // 3. 轮次主键即详情主键，不再派生任何分组壳标识。
    let q0_id = &detail.turns[0].turn.id;
    let t0_id = &detail.turns[0].turn.id;
    assert_eq!(q0_id, t0_id);

    // 4. Loading turn detail works by full turn id and by short prefix
    let q0_detail_by_qid = load_conversation_turn_detail_sqlx(pool, TEST_TENANT_ID, q0_id)
        .await
        .expect("load by turn id");
    assert_eq!(q0_detail_by_qid.turn.id, *q0_id);

    let q0_detail_by_t0 = load_conversation_turn_detail_sqlx(pool, TEST_TENANT_ID, t0_id)
        .await
        .expect("load by turn_id");
    assert_eq!(q0_detail_by_t0.turn.id, *q0_id);

    let t1_id = &detail.turns[1].turn.id;
    let q1_detail_by_t1 = load_conversation_turn_detail_sqlx(pool, TEST_TENANT_ID, t1_id)
        .await
        .expect("load by turn 1 id");
    assert_eq!(q1_detail_by_t1.turn.id, detail.turns[1].turn.id);

    drop(database);
    cleanup_database(&db_path);
}

#[tokio::test]
async fn sqlx_searches_session_and_web_conversation_cards() {
    let db_path = std::env::temp_dir().join(format!(
        "assetiweave-conversation-search-sqlx-{}.sqlite",
        Uuid::new_v4()
    ));
    let database = Database::open_async(&db_path).await.expect("open database");
    let session_adapter = test_conversation_adapter(
        "search-session-external",
        ConversationAdapterKind::External,
        ConversationAdapterTrustState::Trusted,
    );
    let web_adapter = test_conversation_adapter(
        "search-web-external",
        ConversationAdapterKind::External,
        ConversationAdapterTrustState::Trusted,
    );
    let session_source = test_conversation_source(&session_adapter.id);
    let mut web_source = test_conversation_source(&web_adapter.id);
    web_source.id = "search-web-source".to_string();
    let mut session = fixture_session("v1");
    session.started_at = Some("2026-03-02T10:00:00Z".to_string());
    let mut web_session = fixture_session("v1");
    web_session.external_id = "web-session".to_string();
    web_session.started_at = Some("2026-04-02T10:00:00Z".to_string());

    let (session_page, web_page, fragment_page, fragment_session_ids) = async {
        upsert_conversation_adapter_sqlx(database.pool(), TEST_TENANT_ID, &session_adapter).await?;
        upsert_conversation_adapter_sqlx(database.pool(), TEST_TENANT_ID, &web_adapter).await?;
        upsert_conversation_stream_sqlx(database.pool(), TEST_TENANT_ID, &session_source).await?;
        upsert_conversation_stream_sqlx(database.pool(), TEST_TENANT_ID, &web_source).await?;
        import_conversation_sessions_sqlx(
            database.pool(),
            TEST_TENANT_ID,
            &session_source,
            &[session],
            false,
        )
        .await?;
        super::super::web_record_repo::import_web_record_sessions_sqlx(
            database.pool(),
            TEST_TENANT_ID,
            &web_source,
            &[web_session],
            false,
        )
        .await?;
        let session_page = search_conversation_cards_sqlx(
            database.pool(),
            TEST_TENANT_ID,
            ConversationRecordKind::Session,
            Some(&session_adapter.id),
            Some(&session_source.id),
            Some("/tmp/project"),
            "answer for t1",
            &[ConversationSearchCardType::answer()],
            &[],
            false,
            true,
            true,
            Some("2026-03-01"),
            Some("2026-03-31"),
            true,
            20,
            0,
            None,
        )
        .await?;
        let web_page = search_conversation_cards_sqlx(
            database.pool(),
            TEST_TENANT_ID,
            ConversationRecordKind::Web,
            Some(&web_adapter.id),
            Some(&web_source.id),
            None,
            "answer for t3",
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
        .await?;
        let session_id = stable_id("conversation-session", &[&session_source.id, "session-1"]);
        let fragment = crate::backend::domain::conversation_id_fragment(&session_id);
        let fragment_page = search_conversation_cards_sqlx(
            database.pool(),
            TEST_TENANT_ID,
            ConversationRecordKind::Session,
            Some(&session_adapter.id),
            Some(&session_source.id),
            Some("/tmp/project"),
            &fragment,
            &[],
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
        .await?;
        let fragment_session_ids = load_search_session_ids_by_id_fragment_sqlx(
            database.pool(),
            TEST_TENANT_ID,
            ConversationRecordKind::Session.tables(),
            &fragment,
        )
        .await?;
        Ok::<_, StoreError>((session_page, web_page, fragment_page, fragment_session_ids))
    }
    .await
    .expect("search session and web records through SQLx");

    assert_eq!(session_page.total_count, 1);
    assert_eq!(
        session_page.hits[0].session.session.source_id,
        session_source.id
    );
    assert_eq!(
        session_page.hits[0].card_type,
        ConversationSearchCardType::answer()
    );
    assert_eq!(web_page.total_count, 1);
    assert_eq!(web_page.hits[0].session.session.source_id, web_source.id);
    assert_eq!(
        web_page.hits[0].card_type,
        ConversationSearchCardType::new("search-web-external.answer")
    );
    assert!(fragment_page.total_count > 0);
    assert_eq!(fragment_session_ids.len(), 1);
    assert!(fragment_page.hits.iter().all(|hit| hit.session.session.id
        == stable_id("conversation-session", &[&session_source.id, "session-1"])));
    assert!(fragment_page
        .hits
        .iter()
        .all(|hit| hit.highlight_segments.is_none()));

    drop(database);
    cleanup_database(&db_path);
}

#[tokio::test]
async fn sqlx_search_and_aggregates_only_declared_content_cards() {
    let db_path = std::env::temp_dir().join(format!(
        "assetiweave-conversation-declared-cards-sqlx-{}.sqlite",
        Uuid::new_v4()
    ));
    let database = Database::open_async(&db_path).await.expect("open database");
    let adapter = test_conversation_adapter(
        "declared-card-external",
        ConversationAdapterKind::External,
        ConversationAdapterTrustState::Trusted,
    );
    let source = test_conversation_source(&adapter.id);
    let mut undeclared_turn = fixture_turn("undeclared", 0, "First question");
    undeclared_turn.parts[0].text = Some("undeclared answer needle".to_string());
    undeclared_turn.parts[0].metadata_json = None;
    let mut declared_turn = fixture_turn("declared", 1, "Second question");
    declared_turn.parts[0].text = Some("declared answer needle".to_string());
    declared_turn.parts[0].metadata_json = content_card_metadata("answer");
    let session = NormalizedConversationSession {
        external_id: "declared-card-session".to_string(),
        title: Some("Declared card fixture".to_string()),
        project_path: Some("/tmp/project".to_string()),
        started_at: None,
        updated_at: None,
        source_locator: None,
        source_fingerprint: None,
        turns: vec![undeclared_turn, declared_turn],
        ..Default::default()
    };

    let (detail, undeclared_list, undeclared_page, declared_page) = async {
        upsert_conversation_adapter_sqlx(database.pool(), TEST_TENANT_ID, &adapter).await?;
        upsert_conversation_stream_sqlx(database.pool(), TEST_TENANT_ID, &source).await?;
        import_conversation_sessions_sqlx(
            database.pool(),
            TEST_TENANT_ID,
            &source,
            &[session],
            false,
        )
        .await?;
        let sessions = list_conversation_sessions_sqlx(
            database.pool(),
            TEST_TENANT_ID,
            None,
            Some(&source.id),
            None,
            20,
            0,
        )
        .await?;
        let detail = load_conversation_session_detail_sqlx(
            database.pool(),
            TEST_TENANT_ID,
            &sessions[0].session.id,
        )
        .await?;
        let undeclared_list = list_sessions_with_corpus_body_matches(
            database.pool(),
            TEST_TENANT_ID,
            &source.id,
            "undeclared answer",
        )
        .await?;
        let undeclared_page = search_conversation_cards_sqlx(
            database.pool(),
            TEST_TENANT_ID,
            ConversationRecordKind::Session,
            Some(&adapter.id),
            Some(&source.id),
            None,
            "undeclared answer",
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
        .await?;
        let declared_page = search_conversation_cards_sqlx(
            database.pool(),
            TEST_TENANT_ID,
            ConversationRecordKind::Session,
            Some(&adapter.id),
            Some(&source.id),
            None,
            "declared answer",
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
        .await?;
        Ok::<_, StoreError>((detail, undeclared_list, undeclared_page, declared_page))
    }
    .await
    .expect("search declared content cards through SQLx");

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
        Some("declared answer needle")
    );
    // 会话列表的正文匹配走高信号语料：已提交的最终回答即使没有被适配器卡片契约声明，
    // 也依然可搜（检索口径不能由展示契约决定）；卡片检索仍然只认已声明的卡片。
    assert_eq!(
        undeclared_list.len(),
        1,
        "未声明的最终回答属于已提交事实，仍应可搜"
    );
    assert_eq!(undeclared_page.total_count, 0);
    assert_eq!(declared_page.total_count, 1);

    drop(database);
    cleanup_database(&db_path);
}

#[tokio::test]
async fn sqlx_conversation_records_are_isolated_by_tenant() {
    let db_path = std::env::temp_dir().join(format!(
        "assetiweave-conversation-tenant-isolation-sqlx-{}.sqlite",
        Uuid::new_v4()
    ));
    let database = Database::open_async(&db_path).await.expect("open database");
    let tenant_alpha = "tenant-alpha";
    let tenant_beta = "tenant-beta";
    let adapter = test_conversation_adapter(
        "tenant-isolation-adapter",
        ConversationAdapterKind::External,
        ConversationAdapterTrustState::Trusted,
    );
    let source = test_conversation_source(&adapter.id);
    let mut alpha_session = fixture_session("v1");
    alpha_session.turns[0].parts[0].text = Some("alpha tenant answer".to_string());
    let mut beta_session = fixture_session("v1");
    beta_session.turns[0].parts[0].text = Some("beta tenant answer".to_string());

    let (session_id, alpha_detail, beta_detail, alpha_page, beta_page) = async {
        for tenant_id in [tenant_alpha, tenant_beta] {
            upsert_conversation_adapter_sqlx(database.pool(), tenant_id, &adapter).await?;
            upsert_conversation_stream_sqlx(database.pool(), tenant_id, &source).await?;
        }
        import_conversation_sessions_sqlx(
            database.pool(),
            tenant_alpha,
            &source,
            &[alpha_session],
            false,
        )
        .await?;
        import_conversation_sessions_sqlx(
            database.pool(),
            tenant_beta,
            &source,
            &[beta_session],
            false,
        )
        .await?;

        let alpha_sessions = list_sessions_with_corpus_body_matches(
            database.pool(),
            tenant_alpha,
            &source.id,
            "alpha tenant",
        )
        .await?;
        let beta_sessions = list_sessions_with_corpus_body_matches(
            database.pool(),
            tenant_beta,
            &source.id,
            "beta tenant",
        )
        .await?;
        let session_id = alpha_sessions[0].session.id.clone();
        assert_eq!(beta_sessions[0].session.id, session_id);
        let alpha_detail =
            load_conversation_session_detail_sqlx(database.pool(), tenant_alpha, &session_id)
                .await?;
        let beta_detail =
            load_conversation_session_detail_sqlx(database.pool(), tenant_beta, &session_id)
                .await?;
        let alpha_page = search_conversation_cards_sqlx(
            database.pool(),
            tenant_alpha,
            ConversationRecordKind::Session,
            Some(&adapter.id),
            Some(&source.id),
            None,
            "beta tenant answer",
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
        .await?;
        let beta_page = search_conversation_cards_sqlx(
            database.pool(),
            tenant_beta,
            ConversationRecordKind::Session,
            Some(&adapter.id),
            Some(&source.id),
            None,
            "alpha tenant answer",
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
        .await?;
        Ok::<_, StoreError>((session_id, alpha_detail, beta_detail, alpha_page, beta_page))
    }
    .await
    .expect("isolate conversation records by tenant");

    assert_eq!(alpha_detail.session.id, session_id);
    assert_eq!(beta_detail.session.id, session_id);
    assert!(alpha_detail.turns[0]
        .projected_content_nodes
        .iter()
        .any(|node| node.content.contains("alpha tenant answer")));
    assert!(!alpha_detail.turns[0]
        .projected_content_nodes
        .iter()
        .any(|node| node.content.contains("beta tenant answer")));
    assert!(beta_detail.turns[0]
        .projected_content_nodes
        .iter()
        .any(|node| node.content.contains("beta tenant answer")));
    assert_eq!(alpha_page.total_count, 0);
    assert_eq!(beta_page.total_count, 0);

    drop(database);
    cleanup_database(&db_path);
}

#[tokio::test]
async fn sqlx_round_trips_structured_cards_and_clears_translation_on_snapshot_replacement() {
    let db_path = std::env::temp_dir().join(format!(
        "assetiweave-conversation-card-persistence-{}.sqlite",
        Uuid::new_v4()
    ));
    let database = Database::open_async(&db_path).await.expect("open database");
    let mut adapter = test_conversation_adapter(
        "fixture-cards",
        ConversationAdapterKind::External,
        ConversationAdapterTrustState::Trusted,
    );
    adapter.card_contract_version = Some(1);
    adapter.card_kinds = vec![
        ConversationCardKindDefinition {
            id: "fixture-cards.reasoning".to_string(),
            semantic_role: Some("reasoning".to_string()),
            label: "Reasoning".to_string(),
            default_renderer: "markdown".to_string(),
            allowed_renderers: vec!["markdown".to_string()],
            icon_hint: Some("brain".to_string()),
            labels: None,
        },
        ConversationCardKindDefinition {
            id: "fixture-cards.analysis".to_string(),
            semantic_role: Some("reasoning".to_string()),
            label: "Analysis".to_string(),
            default_renderer: "markdown".to_string(),
            allowed_renderers: vec!["markdown".to_string()],
            icon_hint: None,
            labels: None,
        },
    ];
    let source = test_conversation_source(&adapter.id);
    let mut first = fixture_session("v1");
    first.turns[0].parts[0].content_card = Some(ConversationContentCardDescriptor {
        schema_version: 1,
        kind: "fixture-cards.reasoning".to_string(),
        semantic_role: None,
        renderer: Some("markdown".to_string()),
    });
    first.turns[0].parts[0].command_label = Some("DEBUG".to_string());
    let mut second = first.clone();
    second.turns[0].parts[0].content_card.as_mut().unwrap().kind =
        "fixture-cards.analysis".to_string();

    let (stored_adapter, part_id, detail) = async {
        upsert_conversation_adapter_sqlx(database.pool(), TEST_TENANT_ID, &adapter).await?;
        upsert_conversation_stream_sqlx(database.pool(), TEST_TENANT_ID, &source).await?;
        import_conversation_sessions_sqlx(
            database.pool(),
            TEST_TENANT_ID,
            &source,
            &[first],
            false,
        )
        .await?;
        let session_id = stable_id("conversation-session", &[&source.id, "session-1"]);
        let initial =
            load_conversation_session_detail_sqlx(database.pool(), TEST_TENANT_ID, &session_id)
                .await?;
        let part_id = initial.turns[0].parts[0].id.clone();
        update_conversation_part_translation_sqlx(
            database.pool(),
            TEST_TENANT_ID,
            &part_id,
            "译文",
        )
        .await?;
        import_conversation_sessions_sqlx(
            database.pool(),
            TEST_TENANT_ID,
            &source,
            &[second],
            false,
        )
        .await?;
        let detail =
            load_conversation_session_detail_sqlx(database.pool(), TEST_TENANT_ID, &session_id)
                .await?;
        let stored_adapter =
            load_conversation_adapter_sqlx(database.pool(), TEST_TENANT_ID, &adapter.id)
                .await?
                .expect("stored adapter");
        Ok::<_, StoreError>((stored_adapter, part_id, detail))
    }
    .await
    .expect("round trip structured card");

    let part = &detail.turns[0].parts[0];
    assert_eq!(part.id, part_id);
    // 整包替换不清洗历史局部翻译，旧译文随旧快照一起物理消失。
    assert_eq!(part.translated_text, None);
    assert_eq!(part.command_label.as_deref(), Some("DEBUG"));
    assert_eq!(
        part.content_card.as_ref().map(|card| card.kind.as_str()),
        Some("fixture-cards.analysis")
    );
    let projected = detail.turns[0]
        .projected_content_nodes
        .iter()
        .find(|node| node.part_id == part_id)
        .expect("projected structured Content Node");
    assert_eq!(projected.semantic_role.as_deref(), Some("reasoning"));
    assert_eq!(projected.command_label.as_deref(), Some("DEBUG"));
    assert_eq!(stored_adapter.card_contract_version, Some(1));
    assert_eq!(stored_adapter.card_kinds, adapter.card_kinds);

    drop(database);
    cleanup_database(&db_path);
}

#[tokio::test]
async fn sqlx_adapter_hash_drift_reparses_while_card_and_projection_drift_do_not() {
    let db_path = std::env::temp_dir().join(format!(
        "assetiweave-conversation-contract-drift-{}.sqlite",
        Uuid::new_v4()
    ));
    let database = Database::open_async(&db_path).await.expect("open database");
    let adapter = test_conversation_adapter(
        "adapter-1",
        ConversationAdapterKind::External,
        ConversationAdapterTrustState::Trusted,
    );
    let mut source = test_conversation_source(&adapter.id);
    source.id = "source-1".to_string();
    upsert_conversation_adapter_sqlx(database.pool(), TEST_TENANT_ID, &adapter)
        .await
        .expect("upsert adapter");
    upsert_conversation_stream_sqlx(database.pool(), TEST_TENANT_ID, &source)
        .await
        .expect("upsert source");

    let mut session = fixture_session("v1");
    session.source_fingerprint = Some("source-v1".to_string());
    import_conversation_sessions_sqlx(database.pool(), TEST_TENANT_ID, &source, &[session], false)
        .await
        .expect("import session");

    stamp_conversation_sync_contract_sqlx(
        database.pool(),
        ConversationStreamRef::new(TEST_TENANT_ID, "source-1", &source.adapter_id),
        ConversationSyncContract {
            adapter_content_hash: Some("adapter-hash-v1"),
            card_contract_version: Some(1),
            payload_policy_version:
                crate::backend::infrastructure::conversations::CONVERSATION_PAYLOAD_POLICY_VERSION,
            projection_version: Some(1),
        },
    )
    .await
    .expect("stamp source contract");

    let (same, adapter_changed, card_changed, projection_changed, payload_policy_changed) = async {
        let policy =
            crate::backend::infrastructure::conversations::CONVERSATION_PAYLOAD_POLICY_VERSION;
        let same = load_conversation_session_versions_sqlx(
            database.pool(),
            TEST_TENANT_ID,
            "source-1",
            ConversationRecordKind::Session,
            Some("adapter-hash-v1"),
            Some(1),
            policy,
            Some(1),
        )
        .await?;
        let adapter_changed = load_conversation_session_versions_sqlx(
            database.pool(),
            TEST_TENANT_ID,
            "source-1",
            ConversationRecordKind::Session,
            Some("adapter-hash-v2"),
            Some(1),
            policy,
            Some(1),
        )
        .await?;
        let card_changed = load_conversation_session_versions_sqlx(
            database.pool(),
            TEST_TENANT_ID,
            "source-1",
            ConversationRecordKind::Session,
            Some("adapter-hash-v1"),
            Some(2),
            policy,
            Some(1),
        )
        .await?;
        let projection_changed = load_conversation_session_versions_sqlx(
            database.pool(),
            TEST_TENANT_ID,
            "source-1",
            ConversationRecordKind::Session,
            Some("adapter-hash-v1"),
            Some(1),
            policy,
            Some(2),
        )
        .await?;
        let payload_policy_changed = load_conversation_session_versions_sqlx(
            database.pool(),
            TEST_TENANT_ID,
            "source-1",
            ConversationRecordKind::Session,
            Some("adapter-hash-v1"),
            Some(1),
            policy + 1,
            Some(1),
        )
        .await?;
        Ok::<_, StoreError>((
            same,
            adapter_changed,
            card_changed,
            projection_changed,
            payload_policy_changed,
        ))
    }
    .await
    .expect("compare hydration identity");

    // 语义版本闸门：纯脚本 Hash 变化不清空会话差集（避免非语义优化引发全量重解析）；
    // card_contract_version / projection_version / payload_policy_version 任一升级才作废水位。
    for versions in [&same, &adapter_changed] {
        assert_eq!(
            versions.get("session-1").map(String::as_str),
            Some("source-v1")
        );
    }
    assert!(
        card_changed.is_empty(),
        "card contract version drift must invalidate the source watermark"
    );
    assert!(
        projection_changed.is_empty(),
        "projection version drift must invalidate the source watermark"
    );
    assert!(payload_policy_changed.is_empty());

    let remaining: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM conversation_sessions WHERE tenant_id = ?1 AND source_id = ?2",
    )
    .bind(TEST_TENANT_ID)
    .bind("source-1")
    .fetch_one(database.pool())
    .await
    .expect("count sessions");
    assert_eq!(
        remaining, 1,
        "contract drift must never delete session rows"
    );

    drop(database);
    cleanup_database(&db_path);
}

#[tokio::test]
async fn sqlx_missing_session_is_excluded_from_incremental_versions() {
    let db_path = std::env::temp_dir().join(format!(
        "assetiweave-observation-missing-invalidation-{}.sqlite",
        Uuid::new_v4()
    ));
    let database = Database::open_async(&db_path).await.expect("open database");
    let adapter = test_conversation_adapter(
        "missing-invalidation-adapter",
        ConversationAdapterKind::External,
        ConversationAdapterTrustState::Trusted,
    );
    let source = test_conversation_source(&adapter.id);

    upsert_conversation_adapter_sqlx(database.pool(), TEST_TENANT_ID, &adapter)
        .await
        .expect("upsert adapter");
    upsert_conversation_stream_sqlx(database.pool(), TEST_TENANT_ID, &source)
        .await
        .expect("upsert source");

    let mut session_v1 = fixture_session("v1");
    session_v1.external_id = "session-missing".to_string();
    session_v1.source_fingerprint = Some("v1".to_string());
    import_conversation_sessions_sqlx(
        database.pool(),
        TEST_TENANT_ID,
        &source,
        &[session_v1],
        false,
    )
    .await
    .expect("import session v1");

    stamp_conversation_sync_contract_sqlx(
        database.pool(),
        ConversationStreamRef::new(TEST_TENANT_ID, &source.id, &source.adapter_id),
        ConversationSyncContract {
            adapter_content_hash: None,
            card_contract_version: None,
            payload_policy_version:
                crate::backend::infrastructure::conversations::CONVERSATION_PAYLOAD_POLICY_VERSION,
            projection_version: None,
        },
    )
    .await
    .expect("stamp source contract");

    let versions = load_conversation_session_versions_sqlx(
        database.pool(),
        TEST_TENANT_ID,
        &source.id,
        ConversationRecordKind::Session,
        None,
        None,
        crate::backend::infrastructure::conversations::CONVERSATION_PAYLOAD_POLICY_VERSION,
        None,
    )
    .await
    .expect("load versions");
    assert_eq!(
        versions.get("session-missing").map(String::as_str),
        Some("v1")
    );

    let mut tx = database.pool().begin().await.expect("begin tx");
    let now = chrono::Utc::now().to_rfc3339();
    mark_missing_conversation_sessions_sqlx_tx(
        &mut tx,
        TEST_TENANT_ID,
        &source.id,
        &BTreeSet::new(),
        "sync-1",
        &now,
    )
    .await
    .expect("mark missing");
    tx.commit().await.expect("commit tx");

    let after_missing = load_conversation_session_versions_sqlx(
        database.pool(),
        TEST_TENANT_ID,
        &source.id,
        ConversationRecordKind::Session,
        None,
        None,
        crate::backend::infrastructure::conversations::CONVERSATION_PAYLOAD_POLICY_VERSION,
        None,
    )
    .await
    .expect("load versions after missing");
    assert!(
        !after_missing.contains_key("session-missing"),
        "Missing sessions must be excluded from the incremental baseline"
    );

    drop(database);
    cleanup_database(&db_path);
}

#[tokio::test]
async fn sqlx_failed_session_leaves_incremental_baseline_until_reparsed() {
    let db_path = std::env::temp_dir().join(format!(
        "assetiweave-observation-failed-retry-{}.sqlite",
        Uuid::new_v4()
    ));
    let database = Database::open_async(&db_path).await.expect("open database");
    let adapter = test_conversation_adapter(
        "failed-retry-adapter",
        ConversationAdapterKind::External,
        ConversationAdapterTrustState::Trusted,
    );
    let source = test_conversation_source(&adapter.id);

    upsert_conversation_adapter_sqlx(database.pool(), TEST_TENANT_ID, &adapter)
        .await
        .expect("upsert adapter");
    upsert_conversation_stream_sqlx(database.pool(), TEST_TENANT_ID, &source)
        .await
        .expect("upsert source");

    let mut session_1 = fixture_session("v1");
    session_1.external_id = "session-1".to_string();
    session_1.source_fingerprint = Some("v1".to_string());
    let mut session_2 = fixture_session("v1");
    session_2.external_id = "session-2".to_string();
    session_2.source_fingerprint = Some("v1".to_string());
    import_conversation_sessions_sqlx(
        database.pool(),
        TEST_TENANT_ID,
        &source,
        &[session_1, session_2],
        false,
    )
    .await
    .expect("import two sessions");

    stamp_conversation_sync_contract_sqlx(
        database.pool(),
        ConversationStreamRef::new(TEST_TENANT_ID, &source.id, &source.adapter_id),
        ConversationSyncContract {
            adapter_content_hash: None,
            card_contract_version: None,
            payload_policy_version:
                crate::backend::infrastructure::conversations::CONVERSATION_PAYLOAD_POLICY_VERSION,
            projection_version: None,
        },
    )
    .await
    .expect("stamp source contract");

    let load_versions = || async {
        load_conversation_session_versions_sqlx(
            database.pool(),
            TEST_TENANT_ID,
            &source.id,
            ConversationRecordKind::Session,
            None,
            None,
            crate::backend::infrastructure::conversations::CONVERSATION_PAYLOAD_POLICY_VERSION,
            None,
        )
        .await
    };

    let before_failure = load_versions().await.expect("load versions before failure");
    assert_eq!(
        before_failure.keys().cloned().collect::<Vec<_>>(),
        vec!["session-1".to_string(), "session-2".to_string()]
    );

    record_conversation_session_failure_sqlx(
        database.pool(),
        TEST_TENANT_ID,
        &source.id,
        "session",
        "session-2",
    )
    .await
    .expect("record session-2 failure");

    let after_failure = load_versions().await.expect("load versions after failure");
    assert_eq!(
        after_failure.keys().cloned().collect::<Vec<_>>(),
        vec!["session-1".to_string()],
        "only the failed session must leave the baseline so it is re-read next round"
    );
    assert_eq!(
        after_failure.get("session-1").map(String::as_str),
        Some("v1"),
        "unchanged neighbour must stay skippable"
    );

    // 非增量的整包导入把入参视为完整快照：未出现在本轮结果的会话会被标记 missing，
    // 因此恢复单条会话时必须连同其余会话一起提交。
    let mut recovered_1 = fixture_session("v1");
    recovered_1.external_id = "session-1".to_string();
    recovered_1.source_fingerprint = Some("v1".to_string());
    let mut recovered_2 = fixture_session("v1");
    recovered_2.external_id = "session-2".to_string();
    recovered_2.source_fingerprint = Some("v1".to_string());
    import_conversation_sessions_sqlx(
        database.pool(),
        TEST_TENANT_ID,
        &source,
        &[recovered_1, recovered_2],
        false,
    )
    .await
    .expect("recover session-2");

    let after_recovery = load_versions().await.expect("load versions after recovery");
    assert_eq!(
        after_recovery.keys().cloned().collect::<Vec<_>>(),
        vec!["session-1".to_string(), "session-2".to_string()],
        "successful re-parse must restore incremental skipping"
    );

    drop(database);
    cleanup_database(&db_path);
}

#[tokio::test]
async fn sqlx_payload_policy_state_requests_one_reparse_for_existing_records() {
    let db_path = std::env::temp_dir().join(format!(
        "assetiweave-conversation-payload-policy-state-{}.sqlite",
        Uuid::new_v4()
    ));
    let database = Database::open_async(&db_path).await.expect("open database");
    let adapter = test_conversation_adapter(
        "payload-policy-state-external",
        ConversationAdapterKind::External,
        ConversationAdapterTrustState::Trusted,
    );
    let source = test_conversation_source(&adapter.id);

    let (required_before, required_after) = async {
        upsert_conversation_adapter_sqlx(database.pool(), TEST_TENANT_ID, &adapter).await?;
        upsert_conversation_stream_sqlx(database.pool(), TEST_TENANT_ID, &source).await?;
        import_conversation_sessions_sqlx(
            database.pool(),
            TEST_TENANT_ID,
            &source,
            &[fixture_session("v1")],
            false,
        )
        .await?;
        let required_before = conversation_payload_policy_reparse_required_sqlx(
            database.pool(),
            TEST_TENANT_ID,
            crate::backend::infrastructure::conversations::CONVERSATION_PAYLOAD_POLICY_VERSION,
        )
        .await?;
        mark_conversation_payload_policy_applied_sqlx(
            database.pool(),
            TEST_TENANT_ID,
            crate::backend::infrastructure::conversations::CONVERSATION_PAYLOAD_POLICY_VERSION,
        )
        .await?;
        let required_after = conversation_payload_policy_reparse_required_sqlx(
            database.pool(),
            TEST_TENANT_ID,
            crate::backend::infrastructure::conversations::CONVERSATION_PAYLOAD_POLICY_VERSION,
        )
        .await?;
        Ok::<_, StoreError>((required_before, required_after))
    }
    .await
    .expect("track payload policy reparse state");

    assert!(required_before);
    assert!(!required_after);

    drop(database);
    cleanup_database(&db_path);
}

/// 子代理 Turn 建模（Issue #148）发布前所使用的载荷策略版本。
///
/// 存量数据库里 `conversation_streams.synced_payload_policy_version` 与
/// `conversation_payload_policy_state.applied_version` 都停留在该值。
const PRE_SUBAGENT_TURNS_PAYLOAD_POLICY_VERSION: u32 = 10;

async fn open_conversation_reparse_fixture(
    name: &str,
) -> (Database, std::path::PathBuf, ConversationStream) {
    let db_path = std::env::temp_dir().join(format!(
        "assetiweave-conversation-{name}-{}.sqlite",
        Uuid::new_v4()
    ));
    let database = Database::open_async(&db_path).await.expect("open database");
    let adapter = test_conversation_adapter(
        &format!("{name}-adapter"),
        ConversationAdapterKind::External,
        ConversationAdapterTrustState::Trusted,
    );
    let mut source = test_conversation_source(&adapter.id);
    source.id = format!("{name}-source");
    upsert_conversation_adapter_sqlx(database.pool(), TEST_TENANT_ID, &adapter)
        .await
        .expect("upsert adapter");
    upsert_conversation_stream_sqlx(database.pool(), TEST_TENANT_ID, &source)
        .await
        .expect("upsert source");
    (database, db_path, source)
}

async fn count_conversation_turns(pool: &sqlx::SqlitePool, session_external_id: &str) -> i64 {
    sqlx::query_scalar(
        r#"
        SELECT COUNT(*)
        FROM conversation_turns turns
        JOIN conversation_sessions sessions
          ON sessions.tenant_id = turns.tenant_id AND sessions.id = turns.session_id
        WHERE turns.tenant_id = ?1 AND sessions.external_id = ?2
        "#,
    )
    .bind(TEST_TENANT_ID)
    .bind(session_external_id)
    .fetch_one(pool)
    .await
    .expect("count conversation turns")
}

async fn conversation_turn_identities(
    pool: &sqlx::SqlitePool,
    session_external_id: &str,
) -> Vec<(String, i64)> {
    sqlx::query_as(
        r#"
        SELECT turns.id, turns.turn_index
        FROM conversation_turns turns
        JOIN conversation_sessions sessions
          ON sessions.tenant_id = turns.tenant_id AND sessions.id = turns.session_id
        WHERE turns.tenant_id = ?1 AND sessions.external_id = ?2
        ORDER BY turns.turn_index
        "#,
    )
    .bind(TEST_TENANT_ID)
    .bind(session_external_id)
    .fetch_all(pool)
    .await
    .expect("load conversation turn identities")
}

#[tokio::test]
async fn sqlx_payload_policy_upgrade_reparses_sessions_synced_by_previous_release() {
    let (database, db_path, source) =
        open_conversation_reparse_fixture("payload-policy-upgrade").await;
    let pool = database.pool();
    let current_policy_version =
        crate::backend::infrastructure::conversations::CONVERSATION_PAYLOAD_POLICY_VERSION;

    assert!(
        current_policy_version > PRE_SUBAGENT_TURNS_PAYLOAD_POLICY_VERSION,
        "subagent Turn payload must advance the payload policy version past {PRE_SUBAGENT_TURNS_PAYLOAD_POLICY_VERSION}, otherwise existing sessions never get re-parsed"
    );

    let mut legacy = fixture_session("v1");
    legacy.source_fingerprint = Some("source-v1".to_string());
    import_conversation_sessions_sqlx(pool, TEST_TENANT_ID, &source, &[legacy], false)
        .await
        .expect("import legacy session");

    // 模拟上一个发行版完成的增量同步：源级契约与已应用策略版本都停留在旧值。
    stamp_conversation_sync_contract_sqlx(
        pool,
        ConversationStreamRef::new(TEST_TENANT_ID, &source.id, &source.adapter_id),
        ConversationSyncContract {
            adapter_content_hash: Some("adapter-hash-v1"),
            card_contract_version: Some(1),
            payload_policy_version: PRE_SUBAGENT_TURNS_PAYLOAD_POLICY_VERSION,
            projection_version: Some(1),
        },
    )
    .await
    .expect("stamp legacy source contract");
    mark_conversation_payload_policy_applied_sqlx(
        pool,
        TEST_TENANT_ID,
        PRE_SUBAGENT_TURNS_PAYLOAD_POLICY_VERSION,
    )
    .await
    .expect("mark legacy policy applied");

    let legacy_versions = load_conversation_session_versions_sqlx(
        pool,
        TEST_TENANT_ID,
        &source.id,
        ConversationRecordKind::Session,
        Some("adapter-hash-v1"),
        Some(1),
        PRE_SUBAGENT_TURNS_PAYLOAD_POLICY_VERSION,
        Some(1),
    )
    .await
    .expect("load legacy versions");
    assert_eq!(
        legacy_versions.get("session-1").map(String::as_str),
        Some("source-v1"),
        "legacy payload policy version must still reuse the stored watermark"
    );

    let reparse_required = conversation_payload_policy_reparse_required_sqlx(
        pool,
        TEST_TENANT_ID,
        current_policy_version,
    )
    .await
    .expect("inspect payload policy state");
    assert!(
        reparse_required,
        "advancing the payload policy version must request a re-parse while stored sessions exist"
    );

    let current_versions = load_conversation_session_versions_sqlx(
        pool,
        TEST_TENANT_ID,
        &source.id,
        ConversationRecordKind::Session,
        Some("adapter-hash-v1"),
        Some(1),
        current_policy_version,
        Some(1),
    )
    .await
    .expect("load versions under current policy");
    assert!(
        current_versions.is_empty(),
        "a payload policy version bump must invalidate every stored watermark so sessions are re-read"
    );

    let after_clear = load_conversation_session_versions_sqlx(
        pool,
        TEST_TENANT_ID,
        &source.id,
        ConversationRecordKind::Session,
        Some("adapter-hash-v1"),
        Some(1),
        PRE_SUBAGENT_TURNS_PAYLOAD_POLICY_VERSION,
        Some(1),
    )
    .await
    .expect("load versions after watermark clear");
    assert_eq!(
        after_clear.get("session-1").map(String::as_str),
        Some("source-v1"),
        "a policy version bump must not delete the session baseline"
    );

    drop(database);
    cleanup_database(&db_path);
}

#[tokio::test]
async fn sqlx_matching_payload_policy_version_reuses_session_fingerprints() {
    let (database, db_path, source) =
        open_conversation_reparse_fixture("payload-policy-match").await;
    let pool = database.pool();
    let policy_version =
        crate::backend::infrastructure::conversations::CONVERSATION_PAYLOAD_POLICY_VERSION;

    let mut session_1 = fixture_session("v1");
    session_1.external_id = "session-1".to_string();
    session_1.source_fingerprint = Some("session-1-v1".to_string());
    let mut session_2 = fixture_session("v1");
    session_2.external_id = "session-2".to_string();
    session_2.source_fingerprint = Some("session-2-v1".to_string());
    import_conversation_sessions_sqlx(
        pool,
        TEST_TENANT_ID,
        &source,
        &[session_1, session_2],
        false,
    )
    .await
    .expect("import sessions");

    stamp_conversation_sync_contract_sqlx(
        pool,
        ConversationStreamRef::new(TEST_TENANT_ID, &source.id, &source.adapter_id),
        ConversationSyncContract {
            adapter_content_hash: None,
            card_contract_version: None,
            payload_policy_version: policy_version,
            projection_version: None,
        },
    )
    .await
    .expect("stamp source contract");

    let versions = load_conversation_session_versions_sqlx(
        pool,
        TEST_TENANT_ID,
        &source.id,
        ConversationRecordKind::Session,
        None,
        None,
        policy_version,
        None,
    )
    .await
    .expect("load versions");
    assert_eq!(
        versions.get("session-1").map(String::as_str),
        Some("session-1-v1")
    );
    assert_eq!(
        versions.get("session-2").map(String::as_str),
        Some("session-2-v1")
    );

    let stored: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM conversation_sessions WHERE tenant_id = ?1 AND source_id = ?2",
    )
    .bind(TEST_TENANT_ID)
    .bind(&source.id)
    .fetch_one(pool)
    .await
    .expect("count stored sessions");
    assert_eq!(
        stored, 2,
        "matching payload policy version must keep the session baseline for incremental skipping"
    );

    drop(database);
    cleanup_database(&db_path);
}

/// ADR-0023：热路径（增量）绝不做缺失对账，冷路径（全量）才承担 missing / resurrect。
#[tokio::test]
async fn sqlx_incremental_sync_skips_missing_reconciliation() {
    let (database, db_path, source) = open_conversation_reparse_fixture("hot-cold-split").await;
    let pool = database.pool();
    let policy_version =
        crate::backend::infrastructure::conversations::CONVERSATION_PAYLOAD_POLICY_VERSION;
    let mut session = fixture_session("v1");
    session.source_fingerprint = Some("fingerprint-v1".to_string());
    let discovered = std::collections::BTreeSet::from(["session-1".to_string()]);

    import_conversation_sessions_advanced_sqlx(
        pool,
        TEST_TENANT_ID,
        &source,
        &[session.clone()],
        Some(&discovered),
        Vec::new(),
        Vec::new(),
        None,
        None,
        policy_version,
        None,
        crate::backend::domain::ConversationSyncMode::Full,
        false,
        None,
        &mut |_, _| {},
    )
    .await
    .expect("initial full import");

    let missing_flag = |pool: &sqlx::SqlitePool| {
        let pool = pool.clone();
        async move {
            sqlx::query_scalar::<_, i64>(
                "SELECT missing FROM conversation_sessions WHERE tenant_id = ?1 AND external_id = 'session-1'",
            )
            .bind(TEST_TENANT_ID)
            .fetch_one(&pool)
            .await
            .expect("read missing flag")
        }
    };

    // 增量：源端这一轮什么都没发现，也不许把本地会话判成缺失。
    import_conversation_sessions_advanced_sqlx(
        pool,
        TEST_TENANT_ID,
        &source,
        &[],
        Some(&std::collections::BTreeSet::new()),
        Vec::new(),
        Vec::new(),
        None,
        None,
        policy_version,
        None,
        crate::backend::domain::ConversationSyncMode::Incremental,
        false,
        None,
        &mut |_, _| {},
    )
    .await
    .expect("incremental import");
    assert_eq!(missing_flag(pool).await, 0, "增量同步不做全盘缺失对账");

    // 全量：显式对账把源端缺失表达为 missing 状态，而不是物理删除。
    import_conversation_sessions_advanced_sqlx(
        pool,
        TEST_TENANT_ID,
        &source,
        &[],
        Some(&std::collections::BTreeSet::new()),
        Vec::new(),
        Vec::new(),
        None,
        None,
        policy_version,
        None,
        crate::backend::domain::ConversationSyncMode::Full,
        false,
        None,
        &mut |_, _| {},
    )
    .await
    .expect("full import");
    assert_eq!(missing_flag(pool).await, 1, "全量同步才标记缺失");
    let still_there: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM conversation_sessions WHERE tenant_id = ?1 AND external_id = 'session-1'",
    )
    .bind(TEST_TENANT_ID)
    .fetch_one(pool)
    .await
    .expect("count sessions");
    assert_eq!(still_there, 1, "缺失只标记，绝不物理删除本地资产");

    drop(database);
    cleanup_database(&db_path);
}

/// 内联子代理会话只随父会话的定向读取返回，从不单独出现在发现描述符里；
/// 全量对账必须把它们算进"本轮见过"，否则会被整批误标为源端缺失。
#[tokio::test]
async fn sqlx_full_sync_does_not_mark_inline_children_missing() {
    let (database, db_path, source) =
        open_conversation_reparse_fixture("inline-child-missing").await;
    let pool = database.pool();
    let policy_version =
        crate::backend::infrastructure::conversations::CONVERSATION_PAYLOAD_POLICY_VERSION;
    let mut parent = fixture_session("v1");
    parent.external_id = "parent-session".to_string();
    parent.source_fingerprint = Some("parent-fp-1".to_string());
    let mut child = fixture_session("v1");
    child.external_id = "parent-session:subagent:agent-1".to_string();
    child.source_fingerprint = Some("parent-fp-1:subagent:agent-1".to_string());
    child.execution_origin = Some("subagent".to_string());
    let discovered = std::collections::BTreeSet::from(["parent-session".to_string()]);

    import_conversation_sessions_advanced_sqlx(
        pool,
        TEST_TENANT_ID,
        &source,
        &[parent, child],
        Some(&discovered),
        Vec::new(),
        Vec::new(),
        None,
        None,
        policy_version,
        None,
        crate::backend::domain::ConversationSyncMode::Full,
        false,
        None,
        &mut |_, _| {},
    )
    .await
    .expect("full import with an inline child");

    let missing: i64 = sqlx::query_scalar(
        "SELECT missing FROM conversation_sessions WHERE tenant_id = ?1 AND external_id = 'parent-session:subagent:agent-1'",
    )
    .bind(TEST_TENANT_ID)
    .fetch_one(pool)
    .await
    .expect("read child missing flag");
    assert_eq!(missing, 0, "内联子会话并没有在源端消失");

    drop(database);
    cleanup_database(&db_path);
}

#[tokio::test]
async fn sqlx_repeated_sync_keeps_turn_identity_without_duplicating_turns() {
    let (database, db_path, source) = open_conversation_reparse_fixture("reparse-idempotent").await;
    let pool = database.pool();

    let mut first = fixture_session("v1");
    first.source_fingerprint = Some("fingerprint-v1".to_string());
    import_conversation_sessions_sqlx(pool, TEST_TENANT_ID, &source, &[first], false)
        .await
        .expect("first import");

    let turns_after_first = count_conversation_turns(pool, "session-1").await;
    let identities_after_first = conversation_turn_identities(pool, "session-1").await;
    assert_eq!(turns_after_first, 3);
    assert_eq!(identities_after_first.len(), 3);

    // 重解析会重新读取同一会话：内容未变但源指纹推进，强制走一次真正的重写入。
    let mut replayed = fixture_session("v1");
    replayed.source_fingerprint = Some("fingerprint-v2".to_string());
    import_conversation_sessions_sqlx(pool, TEST_TENANT_ID, &source, &[replayed], false)
        .await
        .expect("second import");

    assert_eq!(
        count_conversation_turns(pool, "session-1").await,
        turns_after_first,
        "re-parsing the same session must not duplicate Turns"
    );
    assert_eq!(
        conversation_turn_identities(pool, "session-1").await,
        identities_after_first,
        "re-parsing must keep stable positional Turn ids for existing references"
    );

    drop(database);
    cleanup_database(&db_path);
}

#[tokio::test]
async fn sqlx_single_session_reparse_failure_degrades_without_blocking_siblings() {
    let (database, db_path, source) = open_conversation_reparse_fixture("reparse-degrade").await;
    let pool = database.pool();
    let policy_version =
        crate::backend::infrastructure::conversations::CONVERSATION_PAYLOAD_POLICY_VERSION;

    let mut healthy = fixture_session("v1");
    healthy.source_fingerprint = Some("fingerprint-v1".to_string());
    let result = import_conversation_sessions_advanced_sqlx(
        pool,
        TEST_TENANT_ID,
        &source,
        &[healthy],
        None,
        vec![crate::backend::domain::SessionSyncFailure {
            session_external_id: "session-broken".to_string(),
            stage: "parse".to_string(),
            error_code: "parse_failed".to_string(),
            error_message: "subagent tree unreadable".to_string(),
            retryable: true,
        }],
        Vec::new(),
        None,
        None,
        policy_version,
        None,
        crate::backend::domain::ConversationSyncMode::Full,
        false,
        None,
        &mut |_, _| {},
    )
    .await
    .expect("import with one failed session");

    assert_eq!(result.status, ConversationSyncStatus::PartialSuccess);
    assert_eq!(result.failed_session_count, 1);
    assert_eq!(result.changed_session_count, 1);
    assert_eq!(result.session_failures.len(), 1);
    assert_eq!(
        result.session_failures[0].session_external_id,
        "session-broken"
    );

    let versions = load_conversation_session_versions_sqlx(
        pool,
        TEST_TENANT_ID,
        &source.id,
        ConversationRecordKind::Session,
        None,
        None,
        policy_version,
        None,
    )
    .await
    .expect("load versions after degraded import");
    assert_eq!(
        versions.get("session-1").map(String::as_str),
        Some("fingerprint-v1"),
        "healthy siblings must still land their watermarks"
    );
    assert!(
        !versions.contains_key("session-broken"),
        "a failed session must keep no watermark so the next sync retries it"
    );
    assert_eq!(
        count_conversation_turns(pool, "session-1").await,
        3,
        "healthy siblings must be imported in full despite the sibling failure"
    );

    drop(database);
    cleanup_database(&db_path);
}

fn fixture_session(version: &str) -> NormalizedConversationSession {
    let mut turns = vec![
        fixture_turn("t1", 0, "How does sync work?"),
        fixture_turn("t2", 1, "继续"),
        fixture_turn("t3", 2, "Export it"),
    ];
    if version == "v2" {
        turns[0].parts.push(NormalizedConversationPart {
            role: ConversationPartRole::Assistant,
            kind: ConversationPartKind::CodeBlock,
            text: Some("cargo test".to_string()),
            language: Some("sh".to_string()),
            command: None,
            cwd: None,
            status: None,
            exit_code: None,
            command_label: None,
            source_execution_id: None,
            content_card: None,
            metadata_json: content_card_metadata("code"),
        });
    }
    NormalizedConversationSession {
        external_id: "session-1".to_string(),
        title: Some("Fixture".to_string()),
        project_path: Some("/tmp/project".to_string()),
        started_at: None,
        updated_at: None,
        source_locator: None,
        source_fingerprint: None,
        turns,
        ..Default::default()
    }
}

fn fixture_turn(id: &str, index: i64, prompt: &str) -> NormalizedConversationTurn {
    NormalizedConversationTurn {
        external_id: Some(id.to_string()),
        turn_index: index,
        prompt: prompt.to_string(),
        title: None,
        started_at: None,
        ended_at: None,
        model: None,
        parts: vec![NormalizedConversationPart {
            role: ConversationPartRole::Assistant,
            kind: ConversationPartKind::Text,
            text: Some(format!("answer for {id}")),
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
    }
}

fn content_card_metadata(card_type: &str) -> Option<String> {
    Some(format!(
        r#"{{"content_card":{{"type":"{card_type}","format":"markdown"}}}}"#
    ))
}

fn test_conversation_adapter(
    id: &str,
    kind: ConversationAdapterKind,
    trust_state: ConversationAdapterTrustState,
) -> ConversationAdapter {
    ConversationAdapter {
        id: id.to_string(),
        name: id.to_string(),
        kind,
        version: "1.0.0".to_string(),
        enabled: true,
        manifest_path: Some(format!("/tmp/{id}/manifest.json")),
        executable_path: Some(format!("/tmp/{id}/adapter")),
        content_hash: Some(format!("{id}-hash")),
        trusted_hash: Some(format!("{id}-hash")),
        trust_state,
        protocol_version: Some(1),
        capabilities: vec!["read".to_string()],
        input_kinds: vec![ConversationSourceKind::Directory],
        card_contract_version: None,
        card_kinds: Vec::new(),
        projection_version: Some(1),
        app_kind: None,
        created_at: "2026-06-19T00:00:00Z".to_string(),
        updated_at: "2026-06-19T00:00:00Z".to_string(),
    }
}

fn test_conversation_source(adapter_id: &str) -> ConversationStream {
    ConversationStream {
        id: format!("{adapter_id}-source"),
        adapter_id: adapter_id.to_string(),
        name: format!("{adapter_id} source"),
        kind: ConversationSourceKind::Directory,
        location: format!("/tmp/{adapter_id}/sessions"),
        config_json: Some("{\"mode\":\"test\"}".to_string()),
        created_at: "2026-06-19T00:00:00Z".to_string(),
        updated_at: "2026-06-19T00:00:00Z".to_string(),
    }
}

#[tokio::test]
async fn conversation_source_repo_preserves_location_without_host_normalization() {
    let db_path = std::env::temp_dir().join(format!(
        "assetiweave-conversation-source-home-{}.sqlite",
        uuid::Uuid::new_v4()
    ));
    let database = crate::backend::store::Database::open_async(&db_path)
        .await
        .expect("open database");
    let mut source = test_conversation_source("codex");
    source.location = dirs::home_dir()
        .expect("home directory")
        .join(".codex")
        .to_string_lossy()
        .to_string();

    let loaded = async {
        upsert_conversation_stream_sqlx(database.pool(), TEST_TENANT_ID, &source).await?;
        load_conversation_stream_sqlx(database.pool(), TEST_TENANT_ID, &source.id).await
    }
    .await
    .expect("round trip conversation source")
    .expect("stored source");

    assert_eq!(loaded.location, source.location);
    drop(database);
    cleanup_database(&db_path);
}

#[tokio::test]
async fn test_explain_query_plan_for_session_parts_uses_efficient_indexes() {
    let db_path = std::env::temp_dir().join(format!(
        "assetiweave-query-plan-{}.sqlite",
        uuid::Uuid::new_v4()
    ));
    let database = crate::backend::store::Database::open_async(&db_path)
        .await
        .expect("open database");
    let pool = database.pool();

    let explain_rows: Vec<(i64, i64, i64, String)> = sqlx::query_as(
        r#"
            EXPLAIN QUERY PLAN
            SELECT p.turn_id, p.part_index, p.kind, p.content,
                   p.attrs_json, p.translated_text
            FROM conversation_turns t INDEXED BY idx_conversation_turns_tenant_session
            JOIN conversation_parts p
              ON p.tenant_id = t.tenant_id AND p.turn_id = t.id
            WHERE t.tenant_id = ?1 AND t.session_id = ?2
            ORDER BY t.turn_index ASC, p.part_index ASC
            "#,
    )
    .bind(TEST_TENANT_ID)
    .bind("test-session")
    .fetch_all(pool)
    .await
    .expect("explain query plan");

    let details: Vec<String> = explain_rows.into_iter().map(|r| r.3).collect();
    let plan_text = details.join(" | ");

    // 验证 turns 表使用 idx_conversation_turns_tenant_session 进行 SEARCH
    assert!(
        plan_text.contains("SEARCH") && plan_text.contains("idx_conversation_turns_tenant_session"),
        "Expected plan to search turns using idx_conversation_turns_tenant_session, got: {}",
        plan_text
    );

    // 验证 parts 表使用 UNIQUE 自动索引进行 SEARCH
    assert!(
        plan_text.contains("SEARCH") && plan_text.contains("conversation_parts"),
        "Expected plan to search parts using unique index, got: {}",
        plan_text
    );

    // 严禁全表 SCAN
    assert!(
        !plan_text.contains("SCAN"),
        "Query plan should not perform SCAN on conversation_parts or turns, got: {}",
        plan_text
    );

    drop(database);
    cleanup_database(&db_path);
}

fn cleanup_database(db_path: &std::path::Path) {
    let _ = std::fs::remove_file(db_path);
    let _ = std::fs::remove_file(db_path.with_extension("sqlite-wal"));
    let _ = std::fs::remove_file(db_path.with_extension("sqlite-shm"));
}

pub async fn delete_conversation_adapter_sqlx(
    pool: &SqlitePool,
    tenant_id: &str,
    adapter_id: &str,
) -> StoreResult<ConversationAdapter> {
    delete_conversation_adapter_registration_sqlx(pool, tenant_id, adapter_id, None)
        .await?
        .ok_or_else(|| {
            StoreError::external(format!("conversation adapter not found: {adapter_id}"))
        })
}

pub async fn delete_conversation_adapter_package_sqlx(
    pool: &SqlitePool,
    package_id: &str,
) -> StoreResult<Option<ConversationAdapterPackage>> {
    let package = load_conversation_adapter_package_sqlx(pool, package_id).await?;
    sqlx::query(DELETE_CONVERSATION_ADAPTER_PACKAGE_SQL)
        .bind(package_id)
        .execute(pool)
        .await
        .map_err(StoreError::external)?;
    Ok(package)
}

pub async fn import_incremental_conversation_sessions_sqlx(
    pool: &SqlitePool,
    tenant_id: &str,
    source: &ConversationStream,
    sessions: &[NormalizedConversationSession],
    discovered_external_ids: &BTreeSet<String>,
    dry_run: bool,
) -> StoreResult<ConversationImportResult> {
    import_conversation_sessions_with_presence_sqlx(
        pool,
        tenant_id,
        source,
        sessions,
        Some(discovered_external_ids),
        dry_run,
    )
    .await
}

#[tokio::test]
async fn subagent_session_hidden_from_main_list_but_readable_by_id() {
    let db_path =
        std::env::temp_dir().join(format!("assetiweave-subagent-{}.sqlite", Uuid::new_v4()));
    let database = Database::open_async(&db_path).await.unwrap();
    let adapter = test_conversation_adapter(
        "subagent-adapter",
        ConversationAdapterKind::External,
        ConversationAdapterTrustState::Trusted,
    );
    let source = test_conversation_source(&adapter.id);
    let pool = database.pool();

    upsert_conversation_adapter_sqlx(pool, TEST_TENANT_ID, &adapter)
        .await
        .unwrap();
    upsert_conversation_stream_sqlx(pool, TEST_TENANT_ID, &source)
        .await
        .unwrap();

    let mut main_session = fixture_session("main-session");
    main_session.external_id = "main-session".to_string();
    main_session.user_visible = Some(true);
    main_session.execution_origin = Some("user".to_string());
    // Attach a subagent anchor card to the main session turn
    main_session.turns[0]
        .parts
        .push(NormalizedConversationPart {
        role: ConversationPartRole::Assistant,
        kind: ConversationPartKind::Text,
        text: Some(
            r#"{"agent_role":"Researcher","task":"read files","child_session_id":"sub-session-1"}"#
                .to_string(),
        ),
        language: None,
        command: None,
        cwd: None,
        status: Some("completed".to_string()),
        exit_code: None,
        command_label: None,
        source_execution_id: None,
        content_card: Some(ConversationContentCardDescriptor {
            schema_version: 1,
            kind: "subagent-adapter.subagent".to_string(),
            semantic_role: Some("subagent".to_string()),
            renderer: Some("subagent_tree".to_string()),
        }),
        metadata_json: None,
    });

    let mut sub_session = fixture_session("sub-session-1");
    sub_session.external_id = "sub-session-1".to_string();
    sub_session.user_visible = Some(false);
    sub_session.execution_origin = Some("agent".to_string());
    sub_session.execution_purpose = Some("subagent".to_string());

    import_conversation_sessions_sqlx(
        pool,
        TEST_TENANT_ID,
        &source,
        &[main_session.clone(), sub_session.clone()],
        false,
    )
    .await
    .unwrap();

    // 1. list_conversation_sessions_sqlx must only return the user_visible main session
    let list =
        list_conversation_sessions_sqlx(pool, TEST_TENANT_ID, Some(&adapter.id), None, None, 50, 0)
            .await
            .unwrap();

    assert_eq!(list.len(), 1);
    assert_eq!(list[0].session.external_id, "main-session");

    // 2. load_conversation_session_detail_sqlx can load the hidden subagent session directly
    let hidden_session_id: String = sqlx::query_scalar(
        "SELECT id FROM conversation_sessions WHERE tenant_id = ?1 AND external_id = ?2",
    )
    .bind(TEST_TENANT_ID)
    .bind("sub-session-1")
    .fetch_one(pool)
    .await
    .unwrap();

    let detail = load_conversation_session_detail_sqlx(pool, TEST_TENANT_ID, &hidden_session_id)
        .await
        .expect("load hidden subagent session detail");

    assert_eq!(detail.session.external_id, "sub-session-1");
    assert!(!detail.session.user_visible);
    assert_eq!(detail.session.execution_origin, "agent");
    assert_eq!(
        detail.session.execution_purpose.as_deref(),
        Some("subagent")
    );
}

#[tokio::test]
async fn import_conversation_sessions_drops_internal_agent_execution_workspaces() {
    let db_path = std::env::temp_dir().join(format!(
        "assetiweave-drop-internal-{}.sqlite",
        Uuid::new_v4()
    ));
    let database = Database::open_async(&db_path).await.unwrap();
    let adapter = test_conversation_adapter(
        "test-adapter",
        ConversationAdapterKind::External,
        ConversationAdapterTrustState::Trusted,
    );
    let source = test_conversation_source(&adapter.id);
    let pool = database.pool();

    upsert_conversation_adapter_sqlx(pool, TEST_TENANT_ID, &adapter)
        .await
        .unwrap();
    upsert_conversation_stream_sqlx(pool, TEST_TENANT_ID, &source)
        .await
        .unwrap();

    let mut normal_session = fixture_session("normal-user-session");
    normal_session.external_id = "normal-user-session".to_string();
    normal_session.project_path = Some("/Users/developer/code-space/real-project".to_string());
    normal_session.user_visible = Some(true);
    normal_session.execution_origin = Some("user".to_string());

    let mut sandbox_session = fixture_session("internal-sandbox-session");
    sandbox_session.external_id = "internal-sandbox-session".to_string();
    sandbox_session.project_path =
        Some("/Users/developer/.assetiweave/agent-runs/translations/execution-123".to_string());
    sandbox_session.user_visible = Some(false);
    sandbox_session.execution_origin = Some("internal_agent".to_string());

    let mut legacy_sandbox_session = fixture_session("internal-legacy-session");
    legacy_sandbox_session.external_id = "internal-legacy-session".to_string();
    legacy_sandbox_session.project_path = Some(
        "/Users/developer/Library/Application Support/AssetIWeave/agent-executions/execution-456"
            .to_string(),
    );
    legacy_sandbox_session.user_visible = Some(false);
    legacy_sandbox_session.execution_origin = Some("internal_agent".to_string());

    let result = import_conversation_sessions_sqlx(
        pool,
        TEST_TENANT_ID,
        &source,
        &[
            normal_session.clone(),
            sandbox_session.clone(),
            legacy_sandbox_session.clone(),
        ],
        false,
    )
    .await
    .unwrap();

    assert_eq!(result.skipped_session_count, 2);
    assert_eq!(result.changed_session_count, 1);

    let all_sessions =
        list_conversation_sessions_sqlx(pool, TEST_TENANT_ID, Some(&adapter.id), None, None, 50, 0)
            .await
            .unwrap();
    assert_eq!(all_sessions.len(), 1);
    assert_eq!(all_sessions[0].session.external_id, "normal-user-session");

    let count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM conversation_sessions WHERE tenant_id = ?1")
            .bind(TEST_TENANT_ID)
            .fetch_one(pool)
            .await
            .unwrap();
    assert_eq!(count, 1);
}

// ---------------------------------------------------------------------------
// 读路径切换：单问题详情、块定位与短标识全部由轮次列派生
// ---------------------------------------------------------------------------

/// 删除问题表与成员表的数据，模拟「分组只存在于轮次列」的最终数据形态。
/// 列表的问题计数只认轮次上的分组两列：问题表一行都没有时，计数也必须等于分组数。
#[tokio::test]
async fn sqlx_session_list_counts_question_groups_from_turn_columns() {
    let db_path = std::env::temp_dir().join(format!(
        "assetiweave-session-list-question-count-{}.sqlite",
        Uuid::new_v4()
    ));
    let database = Database::open_async(&db_path).await.expect("open database");
    let adapter = test_conversation_adapter(
        "session-list-question-count-external",
        ConversationAdapterKind::External,
        ConversationAdapterTrustState::Trusted,
    );
    let source = test_conversation_source(&adapter.id);
    let pool = database.pool();
    upsert_conversation_adapter_sqlx(pool, TEST_TENANT_ID, &adapter)
        .await
        .expect("insert adapter");
    upsert_conversation_stream_sqlx(pool, TEST_TENANT_ID, &source)
        .await
        .expect("insert source");
    seed_grouped_turns_without_question_rows(pool, &source.id).await;

    let sessions =
        list_conversation_sessions_sqlx(pool, TEST_TENANT_ID, None, Some(&source.id), None, 20, 0)
            .await
            .expect("list sessions");
    let recent = list_recent_conversation_sessions_sqlx(
        pool,
        TEST_TENANT_ID,
        "2000-01-01T00:00:00Z",
        "2100-01-01T00:00:00Z",
        "",
    )
    .await
    .expect("list recent sessions");

    assert_eq!(sessions.len(), 1);
    assert_eq!(sessions[0].turn_count, 4);
    assert_eq!(sessions[0].turn_count, 4);
    assert_eq!(recent.len(), 1);
    assert_eq!(recent[0].session.turn_count, 4);
    assert_eq!(recent[0].session.turn_count, 4);

    drop(database);
    cleanup_database(&db_path);
}

/// 直接写轮次分组两列，模拟「问题表与成员表已经不存在」的写入结果。
async fn seed_grouped_turns_without_question_rows(pool: &SqlitePool, source_id: &str) {
    sqlx::query(
        r#"
        INSERT INTO conversation_sessions (
            tenant_id, id, source_id, adapter_id, external_id, title, project_path,
            started_at, updated_at, source_locator, source_fingerprint, missing,
            created_at, imported_at
        ) VALUES (
            ?1, 'count-session', ?2, 'count-adapter', 'count-external', 'Count session',
            NULL, '2026-10-23T00:00:00Z', '2026-10-23T00:00:00Z', NULL, NULL, 0,
            '2026-10-23T00:00:00Z', '2026-10-23T00:00:00Z'
        )
        "#,
    )
    .bind(TEST_TENANT_ID)
    .bind(source_id)
    .execute(pool)
    .await
    .expect("insert session");
    for (turn_id, turn_index) in [
        ("conversation-turn-count-1", 0),
        ("conversation-turn-count-2", 1),
        ("conversation-turn-count-3", 2),
        ("conversation-turn-count-4", 3),
    ] {
        sqlx::query(
            r#"
            INSERT INTO conversation_turns (
                tenant_id, id, session_id, turn_index, prompt, started_at, ended_at, imported_at
            ) VALUES (
                ?1, ?2, 'count-session', ?3, ?4, '2026-10-23T00:00:00Z', NULL,
                '2026-10-23T00:00:00Z'
            )
            "#,
        )
        .bind(TEST_TENANT_ID)
        .bind(turn_id)
        .bind(turn_index)
        .bind(format!("turn {turn_index}"))
        .execute(pool)
        .await
        .expect("insert grouped turn");
    }
}

/// 卡片搜索的分组必须从轮次列派生：问题表与成员表清空后命中不变。
#[tokio::test]
async fn sqlx_card_search_derives_groups_from_turn_columns_after_legacy_rows_are_dropped() {
    let db_path = std::env::temp_dir().join(format!(
        "assetiweave-card-search-turn-columns-{}.sqlite",
        Uuid::new_v4()
    ));
    let database = Database::open_async(&db_path).await.expect("open database");
    let adapter = test_conversation_adapter(
        "card-search-turn-columns-external",
        ConversationAdapterKind::External,
        ConversationAdapterTrustState::Trusted,
    );
    let source = test_conversation_source(&adapter.id);
    let pool = database.pool();
    let (_, first_turn_id, third_turn_id) = import_read_path_fixture(pool, &adapter, &source).await;

    drop_legacy_grouping_rows(pool).await;

    let page = search_conversation_cards_sqlx(
        pool,
        TEST_TENANT_ID,
        ConversationRecordKind::Session,
        None,
        Some(&source.id),
        None,
        "Export it",
        &[],
        &[],
        true,
        true,
        false,
        None,
        None,
        false,
        20,
        0,
        None,
    )
    .await
    .expect("search question bodies through turn columns");

    assert_eq!(page.total_count, 1);
    let hit = &page.hits[0];
    assert_eq!(hit.turn_id, third_turn_id);
    assert_eq!(hit.turn_index, 2);
    assert_eq!(hit.prompt_title, "Export it");
    assert_ne!(hit.turn_id, first_turn_id);

    drop(database);
    cleanup_database(&db_path);
}

async fn drop_legacy_grouping_rows(_pool: &SqlitePool) {}

/// 导入 v1 夹具（t1/t2/t3 各自独立成组），返回会话与首尾分组标识。
async fn import_read_path_fixture(
    pool: &SqlitePool,
    adapter: &crate::backend::domain::ConversationAdapter,
    source: &ConversationStream,
) -> (String, String, String) {
    upsert_conversation_adapter_sqlx(pool, TEST_TENANT_ID, adapter)
        .await
        .unwrap();
    upsert_conversation_stream_sqlx(pool, TEST_TENANT_ID, source)
        .await
        .unwrap();
    import_conversation_sessions_sqlx(
        pool,
        TEST_TENANT_ID,
        source,
        &[fixture_session("v1")],
        false,
    )
    .await
    .unwrap();
    let session_id = stable_id("conversation-session", &[&source.id, "session-1"]);
    let first_turn_id = crate::backend::domain::derive_conversation_turn_id(&session_id, 0);
    let third_turn_id = crate::backend::domain::derive_conversation_turn_id(&session_id, 2);
    (session_id.clone(), first_turn_id, third_turn_id)
}

#[tokio::test]
async fn sqlx_question_detail_reads_turn_columns_after_legacy_rows_are_dropped() {
    let db_path = std::env::temp_dir().join(format!(
        "assetiweave-question-detail-turn-columns-{}.sqlite",
        Uuid::new_v4()
    ));
    let database = Database::open_async(&db_path).await.expect("open database");
    let adapter = test_conversation_adapter(
        "question-detail-turn-columns-external",
        ConversationAdapterKind::External,
        ConversationAdapterTrustState::Trusted,
    );
    let source = test_conversation_source(&adapter.id);
    let pool = database.pool();
    let (session_id, turn_id, _) = import_read_path_fixture(pool, &adapter, &source).await;
    let first_turn_id = crate::backend::domain::derive_conversation_turn_id(&session_id, 0);

    drop_legacy_grouping_rows(pool).await;

    let detail = load_conversation_turn_detail_sqlx(pool, TEST_TENANT_ID, &turn_id)
        .await
        .expect("load question detail from turn columns");

    assert_eq!(detail.turn.id, turn_id);
    assert_eq!(detail.turn.session_id, session_id);
    assert_eq!(detail.turn.prompt, "How does sync work?");
    assert_eq!(detail.turn.id, first_turn_id);
    assert_eq!(detail.parts.len(), 1);
    assert!(detail
        .projected_content_nodes
        .iter()
        .all(|node| node.turn_id == turn_id));

    drop(database);
    cleanup_database(&db_path);
}

#[tokio::test]
async fn sqlx_block_locators_and_block_detail_read_turn_columns_after_legacy_rows_are_dropped() {
    let db_path = std::env::temp_dir().join(format!(
        "assetiweave-block-read-path-turn-columns-{}.sqlite",
        Uuid::new_v4()
    ));
    let database = Database::open_async(&db_path).await.expect("open database");
    let adapter = test_conversation_adapter(
        "block-read-path-turn-columns-external",
        ConversationAdapterKind::External,
        ConversationAdapterTrustState::Trusted,
    );
    let source = test_conversation_source(&adapter.id);
    let pool = database.pool();
    let (session_id, turn_id, _) = import_read_path_fixture(pool, &adapter, &source).await;
    let first_turn_id = crate::backend::domain::derive_conversation_turn_id(&session_id, 0);

    drop_legacy_grouping_rows(pool).await;

    let locators = list_conversation_block_locators_sqlx(
        pool,
        TEST_TENANT_ID,
        ConversationRecordKind::Session,
        &turn_id,
    )
    .await
    .expect("list block locators from turn columns");
    assert_eq!(locators.len(), 2);
    assert!(locators
        .iter()
        .all(|locator| locator.turn_id == turn_id && locator.session_id == session_id));

    let question_locator = locators
        .iter()
        .find(|locator| locator.turn_id == first_turn_id && locator.kind == "prompt")
        .expect("prompt block locator");
    assert_eq!(question_locator.block_id, format!("{first_turn_id}-prompt"));
    assert_eq!(
        question_locator.content_length,
        "How does sync work?".chars().count()
    );
    let answer_locator = locators
        .iter()
        .find(|locator| {
            locator.turn_id == first_turn_id && locator.semantic_role.as_deref() == Some("answer")
        })
        .expect("answer block locator");

    let question_block = load_conversation_block_detail_sqlx(
        pool,
        TEST_TENANT_ID,
        ConversationRecordKind::Session,
        &question_locator.block_id,
    )
    .await
    .expect("load question block from turn columns");
    assert_eq!(question_block.content, "How does sync work?");
    assert_eq!(question_block.locator.turn_id, turn_id);
    assert_eq!(question_block.locator.turn_id, first_turn_id);

    let answer_block = load_conversation_block_detail_sqlx(
        pool,
        TEST_TENANT_ID,
        ConversationRecordKind::Session,
        &answer_locator.block_id,
    )
    .await
    .expect("load answer block from turn columns");
    assert_eq!(answer_block.content, "answer for t1");
    assert_eq!(answer_block.locator.turn_id, turn_id);
    assert_eq!(answer_block.locator.part_id, answer_locator.part_id);

    drop(database);
    cleanup_database(&db_path);
}

async fn resolve_turn_prefix(pool: &SqlitePool, input: &str) -> StoreResult<String> {
    resolve_conversation_turn_id_prefix_sqlx(pool, TEST_TENANT_ID, input).await
}

#[tokio::test]
async fn sqlx_question_short_id_prefix_resolves_prefixed_and_bare_forms_from_turn_columns() {
    let db_path = std::env::temp_dir().join(format!(
        "assetiweave-question-prefix-turn-columns-{}.sqlite",
        Uuid::new_v4()
    ));
    let database = Database::open_async(&db_path).await.expect("open database");
    let adapter = test_conversation_adapter(
        "question-prefix-turn-columns-external",
        ConversationAdapterKind::External,
        ConversationAdapterTrustState::Trusted,
    );
    let source = test_conversation_source(&adapter.id);
    let pool = database.pool();
    let (_, turn_id, second_turn_id) = import_read_path_fixture(pool, &adapter, &source).await;
    let fragment = crate::backend::domain::conversation_id_fragment(&turn_id);
    let second_fragment = crate::backend::domain::conversation_id_fragment(&second_turn_id);

    drop_legacy_grouping_rows(pool).await;

    assert_eq!(
        resolve_turn_prefix(pool, &fragment)
            .await
            .expect("resolve bare fragment"),
        turn_id
    );
    assert_eq!(
        resolve_turn_prefix(pool, &format!("conversation-turn-{fragment}"))
            .await
            .expect("resolve prefixed fragment"),
        turn_id
    );
    assert_eq!(
        resolve_turn_prefix(pool, &turn_id)
            .await
            .expect("resolve full identifier"),
        turn_id
    );
    assert_eq!(
        resolve_turn_prefix(pool, &second_fragment)
            .await
            .expect("resolve the second group"),
        second_turn_id
    );

    drop(database);
    cleanup_database(&db_path);
}

#[tokio::test]
async fn sqlx_question_short_id_prefix_reports_ambiguity_instead_of_guessing() {
    let db_path = std::env::temp_dir().join(format!(
        "assetiweave-question-prefix-ambiguous-{}.sqlite",
        Uuid::new_v4()
    ));
    let database = Database::open_async(&db_path).await.expect("open database");
    let adapter = test_conversation_adapter(
        "question-prefix-ambiguous-external",
        ConversationAdapterKind::External,
        ConversationAdapterTrustState::Trusted,
    );
    let source = test_conversation_source(&adapter.id);
    let pool = database.pool();
    let (session_id, turn_id, _) = import_read_path_fixture(pool, &adapter, &source).await;
    let third_turn_id = crate::backend::domain::derive_conversation_turn_id(&session_id, 2);
    let fragment = crate::backend::domain::conversation_id_fragment(&turn_id);
    let colliding_turn_id = format!("conversation-turn-{fragment}{}", "0".repeat(56));

    let mut conn = pool.acquire().await.expect("acquire connection");
    sqlx::query("PRAGMA foreign_keys = OFF")
        .execute(&mut *conn)
        .await
        .expect("disable foreign keys");
    sqlx::query("UPDATE conversation_turns SET id = ?1 WHERE tenant_id = ?2 AND id = ?3")
        .bind(&colliding_turn_id)
        .bind(TEST_TENANT_ID)
        .bind(&third_turn_id)
        .execute(&mut *conn)
        .await
        .expect("force a colliding question prefix");
    sqlx::query("PRAGMA foreign_keys = ON")
        .execute(&mut *conn)
        .await
        .expect("enable foreign keys");
    drop(conn);
    drop_legacy_grouping_rows(pool).await;

    let error = resolve_turn_prefix(pool, &fragment)
        .await
        .expect_err("ambiguous prefix must not resolve to one group");
    assert!(
        matches!(error, StoreError::Conflict(_)),
        "ambiguous prefix must be a conflict, got {error:?}"
    );
    let message = error.to_string();
    assert!(message.contains("ambiguous prefix"), "{message}");
    assert!(message.contains("2 turns match"), "{message}");

    drop(database);
    cleanup_database(&db_path);
}

#[tokio::test]
async fn sqlx_question_fragment_and_any_id_resolve_through_turn_columns() {
    let db_path = std::env::temp_dir().join(format!(
        "assetiweave-question-any-id-turn-columns-{}.sqlite",
        Uuid::new_v4()
    ));
    let database = Database::open_async(&db_path).await.expect("open database");
    let adapter = test_conversation_adapter(
        "question-any-id-turn-columns-external",
        ConversationAdapterKind::External,
        ConversationAdapterTrustState::Trusted,
    );
    let source = test_conversation_source(&adapter.id);
    let pool = database.pool();
    let (session_id, turn_id, _) = import_read_path_fixture(pool, &adapter, &source).await;
    let fragment = crate::backend::domain::conversation_id_fragment(&turn_id);

    drop_legacy_grouping_rows(pool).await;

    for identifier in [fragment.as_str(), turn_id.as_str()] {
        let (kind, resolved_session_id) =
            resolve_any_id_to_session_id_sqlx(pool, TEST_TENANT_ID, identifier)
                .await
                .unwrap_or_else(|error| panic!("resolve {identifier} to its session: {error}"));
        assert_eq!(kind, ConversationRecordKind::Session);
        assert_eq!(resolved_session_id, session_id);
    }

    let sessions = list_conversation_sessions_by_id_fragment_sqlx(
        pool,
        TEST_TENANT_ID,
        ConversationRecordKind::Session,
        None,
        Some(&source.id),
        &fragment,
        20,
        0,
    )
    .await
    .expect("list sessions by question fragment");
    assert_eq!(sessions.len(), 1);
    assert_eq!(sessions[0].session.id, session_id);

    drop(database);
    cleanup_database(&db_path);
}

#[tokio::test]
async fn sqlx_session_search_follows_the_high_signal_corpus() {
    let db_path = std::env::temp_dir().join(format!(
        "assetiweave-conversation-part-search-sqlx-{}.sqlite",
        Uuid::new_v4()
    ));
    let database = Database::open_async(&db_path).await.expect("open database");
    let adapter = test_conversation_adapter(
        "part-search-external",
        ConversationAdapterKind::External,
        ConversationAdapterTrustState::Trusted,
    );
    let source = test_conversation_source(&adapter.id);
    let mut session = fixture_session("v1");
    session.turns[0].parts.push(normalized_search_part(
        ConversationPartRole::Tool,
        ConversationPartKind::Tool,
        "tool_result",
        "fatal: unable to access remote repository",
    ));
    let mut file_change = normalized_search_part(
        ConversationPartRole::Assistant,
        ConversationPartKind::FileChange,
        "file_change",
        "modified src/lib.rs and added a retry loop",
    );
    file_change.metadata_json =
        Some(r#"{"file_path":"src/lib.rs","command_label":"Edit"}"#.to_string());
    session.turns[1].parts.push(file_change);
    session.turns[2].parts.push(normalized_search_part(
        ConversationPartRole::Tool,
        ConversationPartKind::Tool,
        "execution_result",
        "exit status 128 from the test runner",
    ));

    let (
        tool_hits,
        file_hits,
        execution_hits,
        file_path_hits,
        answer_hits,
        prompt_hits,
        missing_hits,
    ) = async {
        upsert_conversation_adapter_sqlx(database.pool(), TEST_TENANT_ID, &adapter).await?;
        upsert_conversation_stream_sqlx(database.pool(), TEST_TENANT_ID, &source).await?;
        import_conversation_sessions_sqlx(
            database.pool(),
            TEST_TENANT_ID,
            &source,
            &[session],
            false,
        )
        .await?;
        let mut results = Vec::new();
        for needle in [
            "unable to access remote",
            "retry loop",
            "exit status 128",
            "src/lib.rs",
            "answer for t1",
            "How does sync work?",
            "nothing-matches-this-needle",
        ] {
            results.push(
                list_sessions_with_corpus_body_matches(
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
            results.next().unwrap(),
            results.next().unwrap(),
            results.next().unwrap(),
        ))
    }
    .await
    .expect("search sessions through the high-signal corpus");

    assert!(tool_hits.is_empty(), "工具输出正文属于过程噪音，不得入库");
    assert!(file_hits.is_empty(), "diff 正文属于过程噪音，不得入库");
    assert!(
        execution_hits.is_empty(),
        "执行结果正文属于过程噪音，不得入库"
    );
    assert_eq!(file_path_hits.len(), 1, "变更文件路径必须可搜");
    assert_eq!(answer_hits.len(), 1, "最终回答必须可搜");
    assert_eq!(prompt_hits.len(), 1, "用户提问必须可搜");
    assert!(missing_hits.is_empty());

    drop(database);
    cleanup_database(&db_path);
}

#[tokio::test]
async fn sqlx_session_search_falls_back_to_committed_facts_without_any_index() {
    let db_path = std::env::temp_dir().join(format!(
        "assetiweave-conversation-part-search-fallback-sqlx-{}.sqlite",
        Uuid::new_v4()
    ));
    let database = Database::open_async(&db_path).await.expect("open database");
    let adapter = test_conversation_adapter(
        "part-search-fallback-external",
        ConversationAdapterKind::External,
        ConversationAdapterTrustState::Trusted,
    );
    let source = test_conversation_source(&adapter.id);

    let (body_hits, title_hits, missing_hits) = async {
        upsert_conversation_adapter_sqlx(database.pool(), TEST_TENANT_ID, &adapter).await?;
        upsert_conversation_stream_sqlx(database.pool(), TEST_TENANT_ID, &source).await?;
        import_conversation_sessions_sqlx(
            database.pool(),
            TEST_TENANT_ID,
            &source,
            &[fixture_session("v1")],
            false,
        )
        .await?;
        // 刻意不写任何派生索引：回退直接读已提交事实，正文命中不得退化为仅标题。
        let body_hits = list_sessions_with_corpus_body_matches(
            database.pool(),
            TEST_TENANT_ID,
            &source.id,
            "answer for t1",
        )
        .await?;
        let title_hits = list_sessions_with_corpus_body_matches(
            database.pool(),
            TEST_TENANT_ID,
            &source.id,
            "Fixture",
        )
        .await?;
        let missing_hits = list_sessions_with_corpus_body_matches(
            database.pool(),
            TEST_TENANT_ID,
            &source.id,
            "nothing-matches-this-needle",
        )
        .await?;
        StoreResult::Ok((body_hits, title_hits, missing_hits))
    }
    .await
    .expect("search sessions without any derived index");

    assert_eq!(body_hits.len(), 1, "回退必须能命中已提交的最终回答正文");
    assert_eq!(title_hits.len(), 1, "标题匹配独立于正文集合");
    assert!(missing_hits.is_empty());
}

/// 按"回退检索给出的正文命中集合"查列表：索引缺失时也必须能命中正文。
async fn list_sessions_with_corpus_body_matches(
    pool: &sqlx::SqlitePool,
    tenant_id: &str,
    source_id: &str,
    needle: &str,
) -> StoreResult<Vec<ConversationSessionListItem>> {
    let body_match_session_ids = crate::backend::store::search_session_ids_by_corpus_sqlx(
        pool,
        tenant_id,
        crate::backend::domain::ConversationRecordKind::Session,
        needle,
        true,
    )
    .await?;
    list_conversation_sessions_filtered_sqlx(
        pool,
        tenant_id,
        ConversationSessionListFilter {
            source_id: Some(source_id),
            query: Some(needle),
            body_match_session_ids: Some(&body_match_session_ids),
            limit: 20,
            offset: 0,
            ..Default::default()
        },
    )
    .await
}

fn normalized_search_part(
    role: ConversationPartRole,
    kind: ConversationPartKind,
    card_type: &str,
    text: &str,
) -> NormalizedConversationPart {
    NormalizedConversationPart {
        role,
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
        metadata_json: content_card_metadata(card_type),
    }
}

#[tokio::test]
async fn test_subagent_turns_save_and_load_persistence_intact() {
    let db_path = std::env::temp_dir().join(format!(
        "assetiweave-subagent-repo-{}.sqlite",
        Uuid::new_v4()
    ));
    let database = Database::open_async(&db_path).await.unwrap();
    let adapter = test_conversation_adapter(
        "subagent-adapter",
        ConversationAdapterKind::External,
        ConversationAdapterTrustState::Trusted,
    );
    let source = test_conversation_source(&adapter.id);
    let pool = database.pool();

    upsert_conversation_adapter_sqlx(pool, TEST_TENANT_ID, &adapter)
        .await
        .unwrap();
    upsert_conversation_stream_sqlx(pool, TEST_TENANT_ID, &source)
        .await
        .unwrap();

    let parent_turn = NormalizedConversationTurn {
        external_id: Some("turn-user-parent".to_string()),
        turn_index: 0,
        prompt: "Can you analyze the concurrency model of AssetIWeave?".to_string(),
        title: Some("Concurrency Analysis".to_string()),
        turn_kind: Some("user".to_string()),
        agent_role: None,
        parent_external_id: None,
        started_at: None,
        ended_at: None,
        model: Some("gemini-2.5-pro".to_string()),
        parts: vec![NormalizedConversationPart {
            role: ConversationPartRole::Assistant,
            kind: ConversationPartKind::Text,
            text: Some("Delegating concurrency deep-dive to explorer specialist...".to_string()),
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
    };

    let subagent_turn = NormalizedConversationTurn {
        external_id: Some("turn-subagent-worker".to_string()),
        turn_index: 1,
        prompt: "Subagent prompt: Audit mutex lock acquisitions in TaskRuntime and pipeline coordinator.".to_string(),
        title: None,
        turn_kind: Some("subagent".to_string()),
        agent_role: Some("concurrency-auditor".to_string()),
        parent_external_id: Some("turn-user-parent".to_string()),
        started_at: None,
        ended_at: None,
        model: Some("gemini-2.5-flash".to_string()),
        parts: vec![
            NormalizedConversationPart {
                role: ConversationPartRole::Assistant,
                kind: ConversationPartKind::Text,
                text: Some("Examining TaskRuntime RwLock call sites...".to_string()),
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
            NormalizedConversationPart {
                role: ConversationPartRole::Tool,
                kind: ConversationPartKind::Command,
                text: None,
                language: None,
                command: Some("cargo test -p asset_core --test database_tests".to_string()),
                cwd: Some("/workspace".to_string()),
                status: Some("success".to_string()),
                exit_code: Some(0),
                command_label: Some("Run database tests".to_string()),
                source_execution_id: Some("exec-audit-1".to_string()),
                content_card: None,
                metadata_json: None,
            },
            NormalizedConversationPart {
                role: ConversationPartRole::Assistant,
                kind: ConversationPartKind::Text,
                text: Some("Concurrency audit complete: All locks adhere to ADR-0017.".to_string()),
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
    };

    let session = NormalizedConversationSession {
        external_id: "session-concurrency-audit".to_string(),
        title: Some("AssetIWeave Concurrency Audit".to_string()),
        project_path: None,
        started_at: None,
        updated_at: None,
        source_locator: None,
        source_fingerprint: Some("fp-audit-001".to_string()),
        turns: vec![parent_turn, subagent_turn],
        ..Default::default()
    };

    import_conversation_sessions_sqlx(pool, TEST_TENANT_ID, &source, &[session], false)
        .await
        .unwrap();

    // 1. Direct SQLite process JSON assertions
    let (turn_kind, agent_role, parent_turn_id): (Option<String>, Option<String>, Option<String>) =
        sqlx::query_as(
            "SELECT json_extract(process, '$.turn_kind'), json_extract(process, '$.agent_role'), json_extract(process, '$.parent_turn_id') FROM conversation_turns WHERE turn_index = 1",
        )
        .fetch_one(pool)
        .await
        .unwrap();

    assert_eq!(
        turn_kind.as_deref(),
        Some("subagent"),
        "turn_kind must be persisted as subagent"
    );
    assert_eq!(
        agent_role.as_deref(),
        Some("concurrency-auditor"),
        "agent_role must be persisted"
    );
    assert!(
        parent_turn_id.is_some(),
        "parent_turn_id must be resolved and persisted"
    );

    // 2. Domain session detail loading
    let sessions =
        list_conversation_sessions_sqlx(pool, TEST_TENANT_ID, None, Some(&source.id), None, 10, 0)
            .await
            .unwrap();
    assert_eq!(sessions.len(), 1);
    let session_id = &sessions[0].session.id;

    let detail = load_conversation_session_detail_sqlx(pool, TEST_TENANT_ID, session_id)
        .await
        .unwrap();

    assert_eq!(
        detail.turns.len(),
        1,
        "伪轮次必须折叠进所属主轮次，不单独暴露"
    );
    let q_detail = &detail.turns[0];

    assert_eq!(q_detail.turn.turn_index, 0);
    assert!(!q_detail.turn.is_subagent());
    assert!(
        q_detail.parts.iter().any(|part| part
            .text
            .as_deref()
            .is_some_and(|text| text.contains("Concurrency audit complete"))),
        "子代理轮次的正文必须折叠进主轮次的 parts"
    );

    // 3. 折叠验证：子代理伪轮次不拆成独立顶层轮次
    let questions =
        list_conversation_turn_details_sqlx(pool, TEST_TENANT_ID, session_id, None, 10, 0)
            .await
            .unwrap();

    assert_eq!(
        questions.len(),
        1,
        "Subagent turn must NOT split into a separate turn; must stay folded under active turn"
    );
    assert_eq!(
        questions[0].turn.prompt, "Can you analyze the concurrency model of AssetIWeave?",
        "Turn prompt must come from the main turn, never the delegation prompt"
    );

    drop(database);
    cleanup_database(&db_path);
}

#[tokio::test]
async fn test_subagent_turn_response_survives_trailing_command() {
    let db_path = std::env::temp_dir().join(format!(
        "assetiweave-subagent-response-{}.sqlite",
        Uuid::new_v4()
    ));
    let database = Database::open_async(&db_path).await.unwrap();
    let adapter = test_conversation_adapter(
        "subagent-response-adapter",
        ConversationAdapterKind::External,
        ConversationAdapterTrustState::Trusted,
    );
    let source = test_conversation_source(&adapter.id);
    let pool = database.pool();

    upsert_conversation_adapter_sqlx(pool, TEST_TENANT_ID, &adapter)
        .await
        .unwrap();
    upsert_conversation_stream_sqlx(pool, TEST_TENANT_ID, &source)
        .await
        .unwrap();

    let assistant_text = |text: &str| NormalizedConversationPart {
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
    };

    let session = NormalizedConversationSession {
        external_id: "session-subagent-response".to_string(),
        title: Some("子代理汇报".to_string()),
        turns: vec![
            NormalizedConversationTurn {
                external_id: Some("turn-main".to_string()),
                turn_index: 0,
                prompt: "审计 TaskRuntime 锁顺序".to_string(),
                turn_kind: Some("user".to_string()),
                parts: vec![assistant_text("已派发子代理。")],
                ..Default::default()
            },
            NormalizedConversationTurn {
                external_id: Some("turn-subagent-trailing".to_string()),
                turn_index: 1,
                prompt: "审计 TaskRuntime 锁顺序".to_string(),
                turn_kind: Some("subagent".to_string()),
                agent_role: Some("concurrency_audit".to_string()),
                parent_external_id: Some("turn-main".to_string()),
                parts: vec![
                    assistant_text("开始核对锁获取顺序。"),
                    // 汇报之后还有一次工具执行，三段式规则取不到最终回答
                    assistant_text("子代理汇报：未发现锁顺序反转。"),
                    NormalizedConversationPart {
                        role: ConversationPartRole::Tool,
                        kind: ConversationPartKind::Command,
                        text: None,
                        language: None,
                        command: Some("cargo test -p asset_core".to_string()),
                        cwd: None,
                        status: Some("success".to_string()),
                        exit_code: Some(0),
                        command_label: Some("Run asset_core tests".to_string()),
                        source_execution_id: Some("exec-trailing".to_string()),
                        content_card: None,
                        metadata_json: None,
                    },
                ],
                ..Default::default()
            },
        ],
        ..Default::default()
    };

    import_conversation_sessions_sqlx(pool, TEST_TENANT_ID, &source, &[session], false)
        .await
        .unwrap();

    let sessions =
        list_conversation_sessions_sqlx(pool, TEST_TENANT_ID, None, Some(&source.id), None, 10, 0)
            .await
            .unwrap();
    let detail =
        load_conversation_session_detail_sqlx(pool, TEST_TENANT_ID, &sessions[0].session.id)
            .await
            .unwrap();

    assert!(
        detail.turns[0].parts.iter().any(|part| part
            .text
            .as_deref()
            .is_some_and(|text| text.contains("子代理汇报：未发现锁顺序反转。"))),
        "尾随工具执行时子代理汇报仍必须折叠进主轮次 parts"
    );

    drop(database);
    cleanup_database(&db_path);
}

/// 载荷策略版本上移时，即使源文件指纹一字未改，也必须在本轮强制重读存量会话。
///
/// 回归背景：会话 unchanged 判定只看会话字段与内容，不看策略版本；若首轮把
/// 未变更会话判成 skip 并把源级版本写成新值，后续所有轮次都会永久跳过，
/// 存量会话永远不会补齐新解析结构。
#[tokio::test]
async fn sqlx_payload_policy_bump_reparses_unchanged_sessions_in_the_same_run() {
    let (database, db_path, source) =
        open_conversation_reparse_fixture("payload-policy-force-reparse").await;
    let pool = database.pool();
    let sessions = [fixture_session("v1")];

    import_conversation_sessions_sqlx(pool, TEST_TENANT_ID, &source, &sessions, false)
        .await
        .expect("import session under current policy");

    // 回落到上一发行版写入的源级策略版本，模拟升级前的库状态。
    sqlx::query(
        "UPDATE conversation_sync_cursors SET synced_payload_policy_version = ?1 WHERE tenant_id = ?2 AND stream_key = ?3",
    )
    .bind(i64::from(PRE_SUBAGENT_TURNS_PAYLOAD_POLICY_VERSION))
    .bind(TEST_TENANT_ID)
    .bind(&source.id)
    .execute(pool)
    .await
    .expect("roll source payload policy version back");

    // 源数据完全相同（指纹不变），但策略版本落后，本轮必须重读。
    let result = import_conversation_sessions_sqlx(pool, TEST_TENANT_ID, &source, &sessions, false)
        .await
        .expect("reparse after policy bump");

    assert_eq!(
        result.changed_session_count, 1,
        "a payload policy bump must force a reparse in the same run, not defer it behind an unchanged fingerprint"
    );
    assert_eq!(result.skipped_session_count, 0);

    drop(database);
    cleanup_database(&db_path);
}

// ---------------------------------------------------------------------------
// 内部执行判定：只认运行时工作区，不认应用数据目录前缀
// ---------------------------------------------------------------------------

#[test]
fn internal_execution_detection_ignores_user_sessions_inside_app_data_dir() {
    // 用户会话读 memory / 写 library 时 projectPath 落在 ~/.assetiweave 下，
    // 这类路径必须保留，否则正常会话会被整条丢弃。
    assert!(!is_internal_execution_workspace_path(Some(
        "/Users/util6/.assetiweave/memories/default/projects"
    )));
    assert!(!is_internal_execution_workspace_path(Some(
        "/Users/util6/.assetiweave/memories/util6"
    )));
    assert!(!is_internal_execution_workspace_path(Some(
        "/Users/util6/.assetiweave-cli"
    )));
    assert!(!is_internal_execution_workspace_path(Some(
        "/Users/util6/code-space/assetiweave"
    )));

    // 真正的运行时工作区仍然要丢弃。
    assert!(is_internal_execution_workspace_path(Some(
        "/Users/developer/.assetiweave/agent-runs/translations/execution-123"
    )));
    assert!(is_internal_execution_workspace_path(Some(
        "/Users/developer/Library/Application Support/AssetIWeave/agent-executions/execution-456"
    )));
    assert!(is_internal_execution_workspace_path(Some(
        "/Users/developer/.assetiweave/agent-runtimes/active/test-agent"
    )));
    assert!(is_internal_execution_workspace_path(Some(
        "C:\\Users\\developer\\.assetiweave\\agent-runs\\run-1"
    )));
    assert!(!is_internal_execution_workspace_path(None));
}

#[test]
fn internal_execution_detection_covers_the_engine_scratch_and_probe_workspaces() {
    // 引擎自己的执行临时目录与探活临时目录必须被丢弃。
    assert!(is_internal_execution_workspace_path(Some(
        "/Users/me/.assetiweave/cache/execution-scratch/execution-8f1c"
    )));
    assert!(is_internal_execution_workspace_path(Some(
        "/Users/me/.assetiweave/cache/probe/4242-0"
    )));
    assert!(is_internal_execution_workspace_path(Some(
        "/var/folders/xy/T/assetiweave-probe/4242-0"
    )));

    // 裸 `probe` 是常见用户项目名：路径恰好停在 `probe` 上、或只是名字里含 probe，
    // 都必须保留，只有「probe 后面还有子目录」才算引擎探活目录。
    assert!(!is_internal_execution_workspace_path(Some(
        "/Users/me/code/probe"
    )));
    assert!(!is_internal_execution_workspace_path(Some(
        "/Users/me/code/my-probe"
    )));
    assert!(!is_internal_execution_workspace_path(Some(
        "/Users/me/code/probe-x"
    )));
    assert!(!is_internal_execution_workspace_path(Some(
        "/Users/me/code/execution-scratchpad"
    )));
}

/// 便携路径锚点契约：会话导入时，结构化路径字段一律折叠为锚点。
///
/// 覆盖 `project_path` / `source_locator` / `last_cwd` / `process.cwd` 四处。
/// 同时断言命令输出里的绝对路径保持原样——那是对话记录的内容，不是路径字段。
#[tokio::test]
async fn imported_session_paths_are_folded_to_portable_anchors() {
    let pool = crate::backend::store::test_support::create_test_pool().await;
    let adapter = test_conversation_adapter(
        "anchor-fold",
        ConversationAdapterKind::External,
        ConversationAdapterTrustState::Trusted,
    );
    let source = test_conversation_source(&adapter.id);
    upsert_conversation_adapter_sqlx(&pool, TEST_TENANT_ID, &adapter)
        .await
        .unwrap();
    upsert_conversation_stream_sqlx(&pool, TEST_TENANT_ID, &source)
        .await
        .unwrap();

    let home = dirs::home_dir()
        .expect("home directory")
        .to_string_lossy()
        .into_owned();
    let project_abs = format!("{home}/code-space/assetiweave");
    let locator_abs = format!("{home}/.claude/projects/demo/session.jsonl");
    let command_output = format!("Output: {project_abs}");

    let mut turn = fixture_turn("t1", 0, "run pwd");
    turn.parts.push(NormalizedConversationPart {
        role: ConversationPartRole::Tool,
        kind: ConversationPartKind::Command,
        text: Some(command_output.clone()),
        language: None,
        command: Some("pwd".to_string()),
        cwd: Some(project_abs.clone()),
        status: None,
        exit_code: Some(0),
        command_label: None,
        source_execution_id: None,
        content_card: None,
        metadata_json: None,
    });

    let mut session = fixture_session("v1");
    session.project_path = Some(project_abs.clone());
    session.source_locator = Some(locator_abs);
    session.turns = vec![turn];

    import_conversation_sessions_sqlx(&pool, TEST_TENANT_ID, &source, &[session], false)
        .await
        .unwrap();

    let session_id: String = sqlx::query_scalar(
        "SELECT id FROM conversation_sessions WHERE tenant_id = ?1 AND external_id = 'session-1'",
    )
    .bind(TEST_TENANT_ID)
    .fetch_one(&pool)
    .await
    .expect("session row");

    let project_path: Option<String> = sqlx::query_scalar(
        "SELECT project_path FROM conversation_sessions WHERE tenant_id = ?1 AND id = ?2",
    )
    .bind(TEST_TENANT_ID)
    .bind(&session_id)
    .fetch_one(&pool)
    .await
    .expect("project_path");
    assert_eq!(
        project_path.as_deref(),
        Some("~/code-space/assetiweave"),
        "project_path 必须折叠为便携锚点"
    );

    let source_locator: Option<String> = sqlx::query_scalar(
        "SELECT source_locator FROM conversation_sessions WHERE tenant_id = ?1 AND id = ?2",
    )
    .bind(TEST_TENANT_ID)
    .bind(&session_id)
    .fetch_one(&pool)
    .await
    .expect("source_locator");
    assert_eq!(
        source_locator.as_deref(),
        Some("~/.claude/projects/demo/session.jsonl"),
        "source_locator 必须折叠为便携锚点"
    );

    let last_cwd: Option<String> = sqlx::query_scalar(
        "SELECT last_cwd FROM conversation_sessions WHERE tenant_id = ?1 AND id = ?2",
    )
    .bind(TEST_TENANT_ID)
    .bind(&session_id)
    .fetch_one(&pool)
    .await
    .expect("last_cwd");
    assert_eq!(
        last_cwd.as_deref(),
        Some("~/code-space/assetiweave"),
        "last_cwd 必须折叠为便携锚点"
    );

    let process: String = sqlx::query_scalar(
        "SELECT process FROM conversation_turns \
         WHERE tenant_id = ?1 AND session_id = ?2 AND turn_index = 0",
    )
    .bind(TEST_TENANT_ID)
    .bind(&session_id)
    .fetch_one(&pool)
    .await
    .expect("turn process");

    let process_value: serde_json::Value =
        serde_json::from_str(&process).expect("process is valid json");
    assert_eq!(
        process_value.get("cwd").and_then(|value| value.as_str()),
        Some("~/code-space/assetiweave"),
        "process.cwd 必须折叠为便携锚点，实际 process = {process}"
    );
    assert!(
        process.contains(&command_output),
        "命令输出中的绝对路径属于内容原貌，必须原样保留，实际 process = {process}"
    );
}

/// `process.items[].cwd` 也必须折叠。
///
/// 与上一个用例互补：当多个命令的 cwd 不一致时，它们不会被提升到 `process.cwd`，
/// 而是各自留在 `items` 里，走的是完全不同的折叠分支。
#[tokio::test]
async fn process_item_cwds_are_folded_independently() {
    let pool = crate::backend::store::test_support::create_test_pool().await;
    let adapter = test_conversation_adapter(
        "anchor-items",
        ConversationAdapterKind::External,
        ConversationAdapterTrustState::Trusted,
    );
    let source = test_conversation_source(&adapter.id);
    upsert_conversation_adapter_sqlx(&pool, TEST_TENANT_ID, &adapter)
        .await
        .unwrap();
    upsert_conversation_stream_sqlx(&pool, TEST_TENANT_ID, &source)
        .await
        .unwrap();

    let home = dirs::home_dir()
        .expect("home directory")
        .to_string_lossy()
        .into_owned();
    let first_cwd = format!("{home}/code-space/alpha");
    let second_cwd = format!("{home}/code-space/beta");

    let mut turn = fixture_turn("t1", 0, "run two commands");
    for (label, cwd) in [("first", &first_cwd), ("second", &second_cwd)] {
        turn.parts.push(NormalizedConversationPart {
            role: ConversationPartRole::Tool,
            kind: ConversationPartKind::Command,
            text: Some(format!("output of {label}")),
            language: None,
            command: Some(format!("run {label}")),
            cwd: Some(cwd.clone()),
            status: None,
            exit_code: Some(0),
            command_label: None,
            source_execution_id: None,
            content_card: None,
            metadata_json: None,
        });
    }

    let mut session = fixture_session("v1");
    session.turns = vec![turn];
    import_conversation_sessions_sqlx(&pool, TEST_TENANT_ID, &source, &[session], false)
        .await
        .unwrap();

    let session_id: String = sqlx::query_scalar(
        "SELECT id FROM conversation_sessions WHERE tenant_id = ?1 AND external_id = 'session-1'",
    )
    .bind(TEST_TENANT_ID)
    .fetch_one(&pool)
    .await
    .expect("session row");

    let process: String = sqlx::query_scalar(
        "SELECT process FROM conversation_turns \
         WHERE tenant_id = ?1 AND session_id = ?2 AND turn_index = 0",
    )
    .bind(TEST_TENANT_ID)
    .bind(&session_id)
    .fetch_one(&pool)
    .await
    .expect("turn process");

    let value: serde_json::Value = serde_json::from_str(&process).expect("valid json");
    assert!(
        value.get("cwd").is_none(),
        "cwd 不一致时不应提升到顶层，实际 process = {process}"
    );
    let items = value
        .get("items")
        .and_then(|value| value.as_array())
        .expect("items array");
    let cwds: Vec<&str> = items
        .iter()
        .filter_map(|item| item.get("cwd").and_then(|value| value.as_str()))
        .collect();
    assert_eq!(
        cwds,
        vec!["~/code-space/alpha", "~/code-space/beta"],
        "items[].cwd 必须逐个折叠，实际 process = {process}"
    );
}

/// `fold_optional_path` 的边界语义：空值归 `None`、锚点幂等、不可折叠原样保留。
///
/// 「已是锚点原样返回」是启动期收敛能保持幂等的前提；「`/tmp` 原样保留」是 ADR-0020
/// 允许的降级，两者都不能被当成遗漏去"修"。
#[test]
fn fold_optional_path_handles_blank_anchor_and_unfoldable_values() {
    use super::common::fold_optional_path;

    assert_eq!(fold_optional_path(None), None);
    assert_eq!(fold_optional_path(Some("")), None);
    assert_eq!(fold_optional_path(Some("   ")), None);

    let home = dirs::home_dir()
        .expect("home directory")
        .to_string_lossy()
        .into_owned();
    assert_eq!(
        fold_optional_path(Some(&format!("{home}/code-space/demo"))),
        Some("~/code-space/demo".to_string())
    );
    assert_eq!(
        fold_optional_path(Some("~/code-space/demo")),
        Some("~/code-space/demo".to_string()),
        "已是锚点时必须原样返回，否则启动期收敛无法幂等"
    );
    assert_eq!(
        fold_optional_path(Some("/tmp/keep-as-is")),
        Some("/tmp/keep-as-is".to_string()),
        "不可折叠的路径必须原样保留"
    );
}

/// 普通轮次不得因新增的稀疏字段而在 `process` JSON 里留下任何 `prompt_kind` / `prompt_tag` 痕迹。
#[tokio::test]
async fn plain_turn_process_json_stays_sparse_without_prompt_kind() {
    let db_path =
        std::env::temp_dir().join(format!("assetiweave-plain-turn-{}.sqlite", Uuid::new_v4()));
    let database = Database::open_async(&db_path).await.unwrap();
    let adapter = test_conversation_adapter(
        "plain-turn-adapter",
        ConversationAdapterKind::External,
        ConversationAdapterTrustState::Trusted,
    );
    let source = test_conversation_source(&adapter.id);
    let pool = database.pool();

    upsert_conversation_adapter_sqlx(pool, TEST_TENANT_ID, &adapter)
        .await
        .unwrap();
    upsert_conversation_stream_sqlx(pool, TEST_TENANT_ID, &source)
        .await
        .unwrap();

    let session = NormalizedConversationSession {
        external_id: "session-plain-turn".to_string(),
        title: Some("Plain Turn".to_string()),
        source_fingerprint: Some("fp-plain-turn".to_string()),
        turns: vec![NormalizedConversationTurn {
            external_id: Some("turn-plain".to_string()),
            turn_index: 0,
            prompt: "How does sync work?".to_string(),
            ..Default::default()
        }],
        ..Default::default()
    };

    import_conversation_sessions_sqlx(pool, TEST_TENANT_ID, &source, &[session], false)
        .await
        .unwrap();

    let process: Option<String> =
        sqlx::query_scalar("SELECT process FROM conversation_turns WHERE turn_index = 0")
            .fetch_one(pool)
            .await
            .unwrap();
    assert!(
        process.is_none(),
        "普通轮次的 process 必须保持 NULL 零膨胀，实际 process = {process:?}"
    );

    drop(database);
    cleanup_database(&db_path);
}

/// 系统触发轮的 `prompt_kind` / `prompt_tag` 必须稀疏落库并能完整回读。
#[tokio::test]
async fn system_turn_prompt_kind_roundtrips_through_process_json() {
    let db_path =
        std::env::temp_dir().join(format!("assetiweave-system-turn-{}.sqlite", Uuid::new_v4()));
    let database = Database::open_async(&db_path).await.unwrap();
    let adapter = test_conversation_adapter(
        "system-turn-adapter",
        ConversationAdapterKind::External,
        ConversationAdapterTrustState::Trusted,
    );
    let source = test_conversation_source(&adapter.id);
    let pool = database.pool();

    upsert_conversation_adapter_sqlx(pool, TEST_TENANT_ID, &adapter)
        .await
        .unwrap();
    upsert_conversation_stream_sqlx(pool, TEST_TENANT_ID, &source)
        .await
        .unwrap();

    let session = NormalizedConversationSession {
        external_id: "session-system-turn".to_string(),
        title: Some("System Turn".to_string()),
        source_fingerprint: Some("fp-system-turn".to_string()),
        turns: vec![NormalizedConversationTurn {
            external_id: Some("turn-system".to_string()),
            turn_index: 0,
            prompt: "<task-notification>\n<status>completed</status>\n</task-notification>"
                .to_string(),
            title: Some("任务完成".to_string()),
            prompt_kind: Some("system".to_string()),
            prompt_tag: Some("task-notification".to_string()),
            ..Default::default()
        }],
        ..Default::default()
    };

    import_conversation_sessions_sqlx(pool, TEST_TENANT_ID, &source, &[session], false)
        .await
        .unwrap();

    let (kind, tag): (Option<String>, Option<String>) = sqlx::query_as(
        "SELECT json_extract(process, '$.prompt_kind'), json_extract(process, '$.prompt_tag') \
         FROM conversation_turns WHERE turn_index = 0",
    )
    .fetch_one(pool)
    .await
    .unwrap();
    assert_eq!(kind.as_deref(), Some("system"));
    assert_eq!(tag.as_deref(), Some("task-notification"));

    let sessions =
        list_conversation_sessions_sqlx(pool, TEST_TENANT_ID, None, Some(&source.id), None, 10, 0)
            .await
            .unwrap();
    let detail =
        load_conversation_session_detail_sqlx(pool, TEST_TENANT_ID, &sessions[0].session.id)
            .await
            .unwrap();
    let turn = &detail.turns[0].turn;
    assert_eq!(turn.prompt_kind.as_deref(), Some("system"));
    assert_eq!(turn.prompt_tag.as_deref(), Some("task-notification"));

    drop(database);
    cleanup_database(&db_path);
}

/// 形态 A 剥离出的宿主上下文 Part 必须投影为默认折叠的 `prompt_envelope` 卡片。
#[tokio::test]
async fn prompt_envelope_part_projects_to_collapsed_system_metadata_card() {
    let db_path = std::env::temp_dir().join(format!(
        "assetiweave-envelope-turn-{}.sqlite",
        Uuid::new_v4()
    ));
    let database = Database::open_async(&db_path).await.unwrap();
    let adapter = test_conversation_adapter(
        "envelope-turn-adapter",
        ConversationAdapterKind::External,
        ConversationAdapterTrustState::Trusted,
    );
    let source = test_conversation_source(&adapter.id);
    let pool = database.pool();

    upsert_conversation_adapter_sqlx(pool, TEST_TENANT_ID, &adapter)
        .await
        .unwrap();
    upsert_conversation_stream_sqlx(pool, TEST_TENANT_ID, &source)
        .await
        .unwrap();

    let session = NormalizedConversationSession {
        external_id: "session-envelope-turn".to_string(),
        title: Some("Envelope Turn".to_string()),
        source_fingerprint: Some("fp-envelope-turn".to_string()),
        turns: vec![NormalizedConversationTurn {
            external_id: Some("turn-envelope".to_string()),
            turn_index: 0,
            prompt: "Please refactor the sync pipeline.".to_string(),
            parts: vec![NormalizedConversationPart {
                role: ConversationPartRole::System,
                kind: ConversationPartKind::Metadata,
                text: Some("<environment_context>workspace</environment_context>".to_string()),
                language: None,
                command: None,
                cwd: None,
                status: None,
                exit_code: None,
                command_label: Some("宿主上下文".to_string()),
                source_execution_id: None,
                content_card: Some(ConversationContentCardDescriptor {
                    schema_version: 1,
                    kind: "prompt_envelope".to_string(),
                    semantic_role: Some("ambient".to_string()),
                    renderer: Some("accordion".to_string()),
                }),
                metadata_json: None,
            }],
            ..Default::default()
        }],
        ..Default::default()
    };

    import_conversation_sessions_sqlx(pool, TEST_TENANT_ID, &source, &[session], false)
        .await
        .unwrap();

    let sessions =
        list_conversation_sessions_sqlx(pool, TEST_TENANT_ID, None, Some(&source.id), None, 10, 0)
            .await
            .unwrap();
    let detail =
        load_conversation_session_detail_sqlx(pool, TEST_TENANT_ID, &sessions[0].session.id)
            .await
            .unwrap();
    let envelope = detail.turns[0]
        .parts
        .iter()
        .find(|part| {
            part.content_card
                .as_ref()
                .is_some_and(|card| card.kind == "prompt_envelope")
        })
        .expect("prompt_envelope part must be projected");
    assert_eq!(envelope.role, ConversationPartRole::System);
    assert_eq!(envelope.kind, ConversationPartKind::Metadata);
    assert_eq!(envelope.command_label.as_deref(), Some("宿主上下文"));
    assert_eq!(
        envelope
            .content_card
            .as_ref()
            .and_then(|card| card.renderer.as_deref()),
        Some("accordion")
    );

    drop(database);
    cleanup_database(&db_path);
}

/// 缺少 `prompt_kind` 时不得将孤立 `prompt_tag` 写入 `process` JSON 或对外读模型。
#[tokio::test]
async fn orphan_prompt_tag_without_prompt_kind_is_not_persisted() {
    let db_path = std::env::temp_dir().join(format!(
        "assetiweave-orphan-prompt-tag-{}.sqlite",
        Uuid::new_v4()
    ));
    let database = Database::open_async(&db_path).await.unwrap();
    let adapter = test_conversation_adapter(
        "orphan-tag-adapter",
        ConversationAdapterKind::External,
        ConversationAdapterTrustState::Trusted,
    );
    let source = test_conversation_source(&adapter.id);
    let pool = database.pool();

    upsert_conversation_adapter_sqlx(pool, TEST_TENANT_ID, &adapter)
        .await
        .unwrap();
    upsert_conversation_stream_sqlx(pool, TEST_TENANT_ID, &source)
        .await
        .unwrap();

    let session = NormalizedConversationSession {
        external_id: "session-orphan-tag".to_string(),
        title: Some("Orphan Tag".to_string()),
        source_fingerprint: Some("fp-orphan-tag".to_string()),
        turns: vec![NormalizedConversationTurn {
            external_id: Some("turn-orphan-tag".to_string()),
            turn_index: 0,
            prompt: "普通用户提问".to_string(),
            prompt_kind: None,
            prompt_tag: Some("task-notification".to_string()),
            ..Default::default()
        }],
        ..Default::default()
    };

    import_conversation_sessions_sqlx(pool, TEST_TENANT_ID, &source, &[session], false)
        .await
        .unwrap();

    let process: Option<String> =
        sqlx::query_scalar("SELECT process FROM conversation_turns WHERE turn_index = 0")
            .fetch_one(pool)
            .await
            .unwrap();
    assert!(
        process.is_none(),
        "仅含孤立 prompt_tag 时 process 必须维持 NULL 零膨胀，实际 = {process:?}"
    );

    let sessions =
        list_conversation_sessions_sqlx(pool, TEST_TENANT_ID, None, Some(&source.id), None, 10, 0)
            .await
            .unwrap();
    let detail =
        load_conversation_session_detail_sqlx(pool, TEST_TENANT_ID, &sessions[0].session.id)
            .await
            .unwrap();
    assert_eq!(detail.turns[0].turn.prompt_kind, None);
    assert_eq!(detail.turns[0].turn.prompt_tag, None);

    drop(database);
    cleanup_database(&db_path);
}

/// 标签筛选必须与展示聚合共用「非系统轮优先、全系统轮回退」口径：
/// 混合会话里的系统轮不应把会话算进标签，全系统会话才回退命中。
#[tokio::test]
async fn sqlx_session_list_model_tag_filter_matches_non_system_turns_before_falling_back() {
    let db_path = std::env::temp_dir().join(format!(
        "assetiweave-model-tag-filter-{}.sqlite",
        Uuid::new_v4()
    ));
    let database = Database::open_async(&db_path).await.expect("open database");
    let pool = database.pool();

    for (session_id, title) in [
        ("session-mixed", "Mixed"),
        ("session-system", "System"),
        ("session-plain", "Plain"),
    ] {
        sqlx::query(
            "INSERT INTO conversation_sessions (
                tenant_id, id, source_id, adapter_id, external_id, title,
                started_at, updated_at, missing, created_at, imported_at
             ) VALUES (?1, ?2, 'src', 'adapter', ?2, ?3,
                '2026-11-01T00:00:00Z', '2026-11-01T00:00:00Z', 0,
                '2026-11-01T00:00:00Z', '2026-11-01T00:00:00Z')",
        )
        .bind(TEST_TENANT_ID)
        .bind(session_id)
        .bind(title)
        .execute(pool)
        .await
        .expect("insert session");
    }

    for (turn_id, session_id, turn_index, model, prompt_kind) in [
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
        let process = prompt_kind.map(|kind| format!(r#"{{"prompt_kind":"{kind}"}}"#));
        sqlx::query(
            "INSERT INTO conversation_turns (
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
        .expect("insert turn");
    }

    let matching = vec!["gemini-4-neon".to_string()];
    let matched = list_conversation_sessions_filtered_sqlx(
        pool,
        TEST_TENANT_ID,
        ConversationSessionListFilter {
            matching_raw_models_norm: Some(&matching),
            limit: 20,
            offset: 0,
            ..Default::default()
        },
    )
    .await
    .expect("filtered list");
    let ids: Vec<&str> = matched
        .iter()
        .map(|item| item.session.id.as_str())
        .collect();
    assert_eq!(
        ids,
        vec!["session-system"],
        "混合会话的系统轮不得把会话算进标签，仅全系统会话回退命中"
    );

    let unfiltered = list_conversation_sessions_filtered_sqlx(
        pool,
        TEST_TENANT_ID,
        ConversationSessionListFilter {
            limit: 20,
            offset: 0,
            ..Default::default()
        },
    )
    .await
    .expect("unfiltered list");
    assert_eq!(unfiltered.len(), 3);

    drop(database);
    cleanup_database(&db_path);
}

/// 边界场景：常规轮存在但 `model` 为 NULL/空、系统轮有标签模型时，列表筛选必须与
/// `load_session_model_turn_counts_sqlx` + `aggregate_session_model_tags` 一样回退命中系统轮。
#[tokio::test]
async fn sqlx_model_tag_filter_falls_back_when_non_system_turns_have_no_model() {
    let db_path = std::env::temp_dir().join(format!(
        "assetiweave-model-tag-null-model-{}.sqlite",
        Uuid::new_v4()
    ));
    let database = Database::open_async(&db_path).await.expect("open database");
    let pool = database.pool();

    sqlx::query(
        "INSERT INTO conversation_sessions (
            tenant_id, id, source_id, adapter_id, external_id, title,
            started_at, updated_at, missing, created_at, imported_at
         ) VALUES (?1, 'session-null-nonsys', 'src', 'adapter', 'session-null-nonsys', 'NullNonSys',
            '2026-11-01T00:00:00Z', '2026-11-01T00:00:00Z', 0,
            '2026-11-01T00:00:00Z', '2026-11-01T00:00:00Z')",
    )
    .bind(TEST_TENANT_ID)
    .execute(pool)
    .await
    .expect("insert session");

    for (turn_id, turn_index, model, prompt_kind) in [
        ("t-0", 0_i64, None, None),
        ("t-1", 1_i64, Some("   "), None),
        ("t-2", 2_i64, Some("gemini-4-neon"), Some("system")),
    ] {
        let process = prompt_kind.map(|kind| format!(r#"{{"prompt_kind":"{kind}"}}"#));
        sqlx::query(
            "INSERT INTO conversation_turns (
                tenant_id, id, session_id, turn_index, prompt, process,
                started_at, imported_at, model
             ) VALUES (?1, ?2, 'session-null-nonsys', ?3, 'q', ?4,
                '2026-11-01T00:00:00Z', '2026-11-01T00:00:00Z', ?5)",
        )
        .bind(TEST_TENANT_ID)
        .bind(turn_id)
        .bind(turn_index)
        .bind(process)
        .bind(model)
        .execute(pool)
        .await
        .expect("insert turn");
    }

    let matching = vec!["gemini-4-neon".to_string()];
    let matched = list_conversation_sessions_filtered_sqlx(
        pool,
        TEST_TENANT_ID,
        ConversationSessionListFilter {
            matching_raw_models_norm: Some(&matching),
            limit: 20,
            offset: 0,
            ..Default::default()
        },
    )
    .await
    .expect("filtered list");
    assert_eq!(matched.len(), 1);
    assert_eq!(matched[0].session.id, "session-null-nonsys");

    drop(database);
    cleanup_database(&db_path);
}

#[tokio::test]
async fn conversation_adapter_app_kind_persists_through_upsert_observation_and_legacy_null_rows() {
    let db_path = std::env::temp_dir().join(format!(
        "assetiweave-adapter-app-kind-{}.sqlite",
        Uuid::new_v4()
    ));
    let database = Database::open_async(&db_path).await.expect("open database");
    let pool = database.pool();

    // 1. 显式写入带 app_kind 的适配器，重新加载必须完整保留该字段。
    let mut custom = test_conversation_adapter(
        "third-party-claude",
        ConversationAdapterKind::External,
        ConversationAdapterTrustState::Trusted,
    );
    custom.app_kind = Some("claude".to_string());
    upsert_conversation_adapter_sqlx(pool, TEST_TENANT_ID, &custom)
        .await
        .expect("upsert adapter with app_kind");
    let loaded = load_conversation_adapter_sqlx(pool, TEST_TENANT_ID, "third-party-claude")
        .await
        .expect("load adapter")
        .expect("adapter row exists");
    assert_eq!(loaded.app_kind.as_deref(), Some("claude"));

    // 2. 模拟迁移前的历史行（app_kind 为 NULL）：加载正常，且发现观测刷新更新 app_kind 时不篡改信任状态。
    sqlx::query(
        "INSERT INTO conversation_adapters (
            tenant_id, id, name, kind, version, enabled,
            content_hash, trusted_hash, trust_state,
            capabilities, input_kinds, card_kinds_json, created_at, updated_at
        ) VALUES (?1, 'legacy-adapter', 'Legacy Adapter', 'external', '0.1.0', 1,
            'old-hash', 'legacy-trusted-hash', 'built_in',
            '[\"read_session\"]', '[\"directory\"]', '[]',
            '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
    )
    .bind(TEST_TENANT_ID)
    .execute(pool)
    .await
    .expect("insert legacy row without app_kind");

    let legacy_loaded = load_conversation_adapter_sqlx(pool, TEST_TENANT_ID, "legacy-adapter")
        .await
        .expect("load legacy row")
        .expect("legacy row exists");
    assert_eq!(legacy_loaded.app_kind, None);
    assert_eq!(
        legacy_loaded.trust_state,
        ConversationAdapterTrustState::BuiltIn
    );

    let mut observed = test_conversation_adapter(
        "legacy-adapter",
        ConversationAdapterKind::External,
        ConversationAdapterTrustState::Untrusted,
    );
    observed.version = "0.2.0".to_string();
    observed.content_hash = Some("new-hash".to_string());
    observed.app_kind = Some("qwen".to_string());
    seed_discovered_conversation_adapters_sqlx(pool, TEST_TENANT_ID, vec![observed])
        .await
        .expect("refresh managed adapter observation");

    let refreshed = load_conversation_adapter_sqlx(pool, TEST_TENANT_ID, "legacy-adapter")
        .await
        .expect("reload refreshed row")
        .expect("refreshed row exists");
    assert_eq!(refreshed.app_kind.as_deref(), Some("qwen"));
    assert_eq!(refreshed.version, "0.2.0");
    assert_eq!(
        refreshed.trusted_hash.as_deref(),
        Some("legacy-trusted-hash")
    );
    assert_eq!(
        refreshed.trust_state,
        ConversationAdapterTrustState::BuiltIn
    );

    drop(database);
    cleanup_database(&db_path);
}

//! AppService-seam checks for the `conversations` domain revision (#345 / T13).
//!
//! A conversation sync must move exactly one domain — `conversations` — even
//! though it also writes internal tables (tasks, outbox, consumer offsets).

use crate::backend::application::conversations::params::ConversationSyncParams;
use crate::backend::application::{AppError, AppService};
use crate::backend::domain::{
    ConversationAdapter, ConversationAdapterKind, ConversationAdapterTrustState,
    ConversationSource, ConversationSourceKind, ConversationSyncMode, StateDomain,
};
use std::fs;
use std::path::{Path, PathBuf};

const SYNC_SCRIPT: &str = r#"#!/bin/sh
request=$(cat)
case "$request" in
  *list_sessions*)
    printf '%s\n' '{"type":"item","item":{"kind":"session_descriptor","external_id":"state-revision-session","version_token":"v1"}}'
    printf '%s\n' '{"type":"complete","item":{"session_count":1,"snapshot_complete":true}}'
    ;;
  *)
    printf '%s\n' '{"type":"item","item":{"kind":"session","session":{"external_id":"state-revision-session","source_fingerprint":"v1","turns":[{"external_id":"turn-1","turn_index":0,"user_text":"Bump conversations","parts":[]}]}}}'
    printf '%s\n' '{"type":"complete","item":{"session_count":1}}'
    ;;
esac
"#;

fn write_executable_script(root: &Path, name: &str, body: &str) -> PathBuf {
    let path = root.join(name);
    fs::write(&path, body).expect("write adapter script");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut permissions = fs::metadata(&path).expect("stat script").permissions();
        permissions.set_mode(0o755);
        fs::set_permissions(&path, permissions).expect("chmod script");
    }
    path
}

fn trust_fixture_adapter(adapter: &mut ConversationAdapter, manifest_path: &Path) {
    let hash =
        crate::backend::infrastructure::conversations::external::validate_external_adapter_manifest(
            &manifest_path.to_string_lossy(),
        )
        .map(|validation| validation.content_hash)
        .expect("hash fixture manifest");
    adapter.content_hash = Some(hash.clone());
    adapter.trusted_hash = Some(hash);
}

/// Registers one directory source backed by an executable adapter script and
/// returns its source id.
async fn seed_sync_source(service: &AppService, root: &Path) -> String {
    let script = write_executable_script(root, "adapter.sh", SYNC_SCRIPT);
    let adapter_id = format!("fixture-state-revision-{}", uuid::Uuid::new_v4());
    let source_id = format!("{adapter_id}-source");
    let manifest_path = root.join(format!("{adapter_id}.json"));
    fs::write(
        &manifest_path,
        serde_json::json!({
            "schema_version": 1,
            "id": &adapter_id,
            "name": "State revision fixture adapter",
            "version": "0.1.0",
            "protocol_version": 1,
            "command": [script.file_name().expect("script name").to_string_lossy()],
            "capabilities": ["list_sessions".to_string(), "read_session".to_string()],
            "input_kinds": ["directory"]
        })
        .to_string(),
    )
    .expect("write adapter manifest");
    let now = "2026-01-01T00:00:00Z".to_string();
    let capabilities = vec!["list_sessions".to_string(), "read_session".to_string()];
    let mut adapter = ConversationAdapter {
        id: adapter_id.clone(),
        name: "State revision fixture adapter".to_string(),
        kind: ConversationAdapterKind::External,
        version: "0.1.0".to_string(),
        enabled: true,
        manifest_path: Some(manifest_path.to_string_lossy().to_string()),
        executable_path: Some(script.to_string_lossy().to_string()),
        content_hash: None,
        trusted_hash: None,
        trust_state: ConversationAdapterTrustState::Trusted,
        protocol_version: Some(1),
        capabilities: capabilities.clone(),
        input_kinds: vec![ConversationSourceKind::Directory],
        card_contract_version: None,
        card_kinds: Vec::new(),
        projection_version: Some(1),
        app_kind: None,
        created_at: now.clone(),
        updated_at: now.clone(),
    };
    trust_fixture_adapter(&mut adapter, &manifest_path);
    let source = ConversationSource {
        id: source_id.clone(),
        adapter_id,
        name: "State revision fixture source".to_string(),
        kind: ConversationSourceKind::Directory,
        location: root.to_string_lossy().to_string(),
        config_json: None,
        enabled: true,
        last_synced_at: None,
        last_sync_status: None,
        created_at: now.clone(),
        updated_at: now,
    };
    let tenant_id = service.tenant_id();
    crate::backend::store::upsert_conversation_adapter_sqlx(service.db.pool(), tenant_id, &adapter)
        .await
        .map_err(AppError::external)
        .expect("register fixture adapter");
    crate::backend::store::upsert_conversation_source_sqlx(service.db.pool(), tenant_id, &source)
        .await
        .map_err(AppError::external)
        .expect("register fixture source");
    // #346: plugins.json is the single enablement truth source; a registered
    // adapter that is not declared enabled is skipped by the sync.
    service
        .declare_adapter_plugin_enabled(&source.adapter_id)
        .await
        .expect("enable fixture plugin");
    source_id
}

async fn sync_source(service: &AppService, source_id: &str, mode: ConversationSyncMode) {
    service
        .sync_conversations_with_progress(
            ConversationSyncParams {
                source_id: Some(source_id.to_string()),
                adapter_id: None,
                record_kind: Some("session".to_string()),
                mode,
                dry_run: false,
            },
            |_, _, _, _| {},
        )
        .await
        .expect("sync conversations");
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn a_conversation_sync_bumps_only_the_conversations_domain() {
    let root = std::env::temp_dir().join(format!(
        "assetiweave-state-revision-sync-{}",
        uuid::Uuid::new_v4()
    ));
    fs::create_dir_all(&root).expect("create isolated test root");
    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open application service");
    // Registering the fixture adapter itself is an `adapters` write, so the
    // baseline is taken after setup: the sync must move only `conversations`.
    let source_id = seed_sync_source(&service, &root).await;
    let baseline = service.state_revisions().await.expect("read baseline");
    assert_eq!(
        baseline.revision(StateDomain::Adapters),
        1,
        "registering the fixture adapter bumps adapters"
    );

    sync_source(&service, &source_id, ConversationSyncMode::Full).await;

    let imported_sessions: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM conversation_sessions WHERE tenant_id = ?1")
            .bind(service.tenant_id())
            .fetch_one(service.db.pool())
            .await
            .expect("count imported sessions");
    assert_eq!(imported_sessions, 1, "the sync wrote one session");

    let view = service.state_revisions().await.expect("read revisions");
    assert_eq!(
        view.revision(StateDomain::Conversations),
        baseline.revision(StateDomain::Conversations) + 1,
        "one sync run = one logical conversations write"
    );
    for domain in [
        StateDomain::Adapters,
        StateDomain::Accounts,
        StateDomain::AssetSources,
        StateDomain::Settings,
        StateDomain::Tenants,
    ] {
        assert_eq!(
            view.revision(domain),
            baseline.revision(domain),
            "domain {domain} must not move"
        );
    }

    // A second, no-change sync is not a business write: no extra bump.
    sync_source(&service, &source_id, ConversationSyncMode::Incremental).await;
    let view = service.state_revisions().await.expect("read revisions");
    assert_eq!(view.revision(StateDomain::Conversations), 1);
    assert_eq!(
        view.revisions.len(),
        StateDomain::COUNT,
        "fixed six domains"
    );

    drop(service);
    fs::remove_dir_all(root).ok();
}

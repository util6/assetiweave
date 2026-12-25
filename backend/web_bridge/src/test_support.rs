//! In-crate test harness assembling `WebBridgeService` over an isolated
//! SQLite database so `-p web_bridge` exercises pairing, polling, ingest and
//! the single-transaction revision-bump guarantees without the composition
//! root (mirrors the `accounts` / `conversations` slice test harnesses).

#![allow(dead_code)]

use std::collections::HashSet;
use std::sync::Arc;

use ::accounts::AccountsService;
use ::conversations::{
    ConversationAdapter, ConversationAdapterKind, ConversationAdapterTrustState,
    ConversationSourceKind, ConversationsMigrationHook, ConversationsRuntime, ConversationsService,
    NormalizedConversationPart, NormalizedConversationSession, NormalizedConversationTurn,
};
use asset_core::contracts::execution::unconfigured_execution_port;
use asset_core::contracts::ports::{MemoryReferencePort, SourceRootLookupPort};
use asset_core::contracts::{AppErrorView, StateDomain};
use asset_core::db::{
    load_state_revisions_sqlx, open_migrated_database_with_hooks, DatabasePoolProfile,
};
use asset_core::runtime::{KernelRuntime, RuntimeConfig};
use asset_core::tasks::TaskRuntime;
use sqlx::SqlitePool;

use crate::service::WebBridgeService;
use crate::state::WebBridgeRuntime;

/// Bridge site id used by the crate-level bridge tests.
pub(crate) const TEST_SITE_ID: &str = "gemini-web";

struct NoopMemoryReferences;

#[async_trait::async_trait]
impl MemoryReferencePort for NoopMemoryReferences {
    async fn referenced_session_ids(&self) -> Result<HashSet<String>, AppErrorView> {
        Ok(HashSet::new())
    }
}

struct NoopSourceRoots;

#[async_trait::async_trait]
impl SourceRootLookupPort for NoopSourceRoots {
    async fn list_registered_repo_roots(&self) -> Result<Vec<String>, AppErrorView> {
        Ok(Vec::new())
    }
}

/// Isolated bridge service over a fresh migrated SQLite database.
pub(crate) struct TestBridge {
    pub(crate) service: WebBridgeService,
    pub(crate) kernel: Arc<KernelRuntime>,
    _dir: tempfile::TempDir,
}

impl TestBridge {
    pub(crate) fn pool(&self) -> &SqlitePool {
        self.kernel.pool()
    }

    pub(crate) async fn revision(&self, domain: StateDomain) -> i64 {
        load_state_revisions_sqlx(self.pool())
            .await
            .expect("load state revisions")
            .revision(domain)
    }

    pub(crate) async fn accounts_revision(&self) -> i64 {
        self.revision(StateDomain::Accounts).await
    }

    pub(crate) async fn conversations_revision(&self) -> i64 {
        self.revision(StateDomain::Conversations).await
    }

    pub(crate) async fn settings_revision(&self) -> i64 {
        self.revision(StateDomain::Settings).await
    }
}

pub(crate) async fn open_test_bridge() -> TestBridge {
    let dir = tempfile::tempdir().expect("create temp dir");
    let db_path = dir.path().join("app.db");
    let config = Arc::new(RuntimeConfig::for_isolated_db(db_path.clone()));
    let migration_hook = ConversationsMigrationHook::with_source_id_rebind(Arc::new(
        ::accounts::WebSyncSourceRebindHook,
    ));
    let db =
        open_migrated_database_with_hooks(&db_path, DatabasePoolProfile::Cli, &[&migration_hook])
            .await
            .expect("open migrated database");
    let pool = db.write_pool().expect("write pool").clone();
    let initial_settings =
        asset_core::runtime::settings_persistence::load_or_import_app_settings_sqlx(&pool)
            .await
            .unwrap_or_else(|_| serde_json::json!({}));
    let kernel = KernelRuntime::new(
        db_path,
        db,
        unconfigured_execution_port(),
        TaskRuntime::with_runtime_handle(tokio::runtime::Handle::current()),
        config,
        initial_settings,
    );
    let conversations = ConversationsService::new(
        Arc::clone(&kernel),
        ConversationsRuntime::new(Vec::new()),
        Arc::new(NoopMemoryReferences),
        Arc::new(NoopSourceRoots),
        Arc::new(asset_core::contracts::NoopConversationSearchPort),
        Arc::new(asset_core::contracts::NoopTrackedSkillCatalogPort),
    );
    let accounts = AccountsService::new(Arc::clone(&kernel), Arc::new(conversations.clone()));
    let service = WebBridgeService::new(
        Arc::clone(&kernel),
        WebBridgeRuntime::new(),
        accounts,
        conversations,
    );
    TestBridge {
        service,
        kernel,
        _dir: dir,
    }
}

/// Register a web conversation adapter row and declare its plugin enabled in
/// `plugin_enablements` (the single enablement authority).
pub(crate) async fn register_enabled_web_adapter(bridge: &TestBridge, site_id: &str) {
    let now = chrono::Utc::now().to_rfc3339();
    let adapter = ConversationAdapter {
        id: site_id.to_string(),
        name: site_id.to_string(),
        kind: ConversationAdapterKind::External,
        version: "1.0.0".to_string(),
        enabled: true,
        manifest_path: None,
        executable_path: None,
        content_hash: None,
        trusted_hash: None,
        trust_state: ConversationAdapterTrustState::BuiltIn,
        protocol_version: None,
        capabilities: Vec::new(),
        input_kinds: vec![ConversationSourceKind::Directory],
        card_contract_version: None,
        card_kinds: Vec::new(),
        projection_version: None,
        app_kind: None,
        created_at: now.clone(),
        updated_at: now,
    };
    ::conversations::upsert_conversation_adapter_sqlx(bridge.pool(), &adapter)
        .await
        .expect("upsert test conversation adapter");
    bridge
        .service
        .conversations
        .set_conversation_adapter_enabled(site_id, true)
        .await
        .expect("enable test conversation adapter plugin");
}

pub(crate) async fn create_companion_account(
    bridge: &TestBridge,
    identifier: &str,
) -> ::accounts::Account {
    crate::accounts::resolve_or_create_companion_account(
        &bridge.service,
        TEST_SITE_ID,
        identifier,
        Some(identifier),
        None,
    )
    .await
    .expect("resolve or create companion account")
}

/// Load the account's web sync config and bound conversation stream.
pub(crate) async fn load_account_source(
    bridge: &TestBridge,
    account_id: &str,
) -> (
    ::accounts::WebSyncAccountConfig,
    ::conversations::ConversationStream,
) {
    let config = ::accounts::load_web_sync_config_sqlx(bridge.pool(), account_id)
        .await
        .expect("load web sync config")
        .expect("web sync config exists");
    let source = ::conversations::load_source(bridge.pool(), &config.source_id)
        .await
        .expect("load conversation source")
        .expect("conversation source exists");
    (config, source)
}

/// One normalized web-record session with a single user turn.
pub(crate) fn test_session(external_id: &str, fingerprint: &str) -> NormalizedConversationSession {
    NormalizedConversationSession {
        external_id: external_id.to_string(),
        title: Some(format!("Session {external_id}")),
        project_path: None,
        started_at: Some("2026-12-10T00:00:00Z".to_string()),
        updated_at: Some("2026-12-10T00:00:00Z".to_string()),
        source_locator: None,
        source_fingerprint: Some(fingerprint.to_string()),
        turns: vec![NormalizedConversationTurn {
            external_id: None,
            turn_index: 0,
            prompt: "hello".to_string(),
            title: None,
            started_at: Some("2026-12-10T00:00:00Z".to_string()),
            ended_at: None,
            model: None,
            parts: vec![NormalizedConversationPart {
                role: ::conversations::ConversationPartRole::User,
                kind: ::conversations::ConversationPartKind::Text,
                text: Some("hello".to_string()),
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
            turn_kind: None,
            agent_role: None,
            parent_external_id: None,
            usage: None,
            prompt_kind: None,
            prompt_tag: None,
            skill_mentions: Vec::new(),
        }],
        execution_origin: None,
        execution_purpose: None,
        user_visible: None,
    }
}

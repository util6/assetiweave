//! In-crate test support assembling `AccountsService` over an isolated SQLite
//! database, mirroring the production `AppService` bootstrap and the
//! `ConversationsService` binding-port adapter without depending on the
//! `asset_service` composition root.

#![allow(dead_code)]

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use asset_core::application::account_ports::{
    AccountConversationBindingPort, AccountConversationStreamSpec, ResolvedWebBindingContext,
};
use asset_core::application::{AppError, AppResult};
use asset_core::domain::{ConversationSourceKind, ConversationStream, StateDomain};
use asset_core::infrastructure::path_utils::ensure_app_library_dirs_at;
use asset_core::infrastructure::runtime::{KernelRuntime, RuntimeConfig};
use asset_core::infrastructure::tasks::TaskRuntime;
use asset_core::store::Database;
use asset_core::store::DatabasePoolProfile;
use sqlx::SqliteConnection;

use crate::{AccountCredentialStore, AccountsService};

struct TestConversationBindingPort {
    kernel: Arc<KernelRuntime>,
}

#[async_trait::async_trait]
impl AccountConversationBindingPort for TestConversationBindingPort {
    async fn count_web_sessions_by_source(&self) -> AppResult<HashMap<String, u64>> {
        asset_core::store::count_web_record_sessions_by_source_sqlx(self.kernel.pool())
            .await
            .map_err(AppError::Store)
    }

    async fn resolve_web_binding_context(
        &self,
        site_id: &str,
        existing_source_id: Option<&str>,
    ) -> AppResult<ResolvedWebBindingContext> {
        let pool = self.kernel.pool();
        let adapter_exists = asset_core::store::load_conversation_adapter_sqlx(pool, site_id)
            .await
            .map_err(AppError::Store)?
            .is_some();
        let existing_stream_adapter_id = match existing_source_id {
            Some(source_id) => asset_core::store::load_conversation_stream_sqlx(pool, source_id)
                .await
                .map_err(AppError::Store)?
                .map(|stream| stream.adapter_id),
            None => None,
        };
        Ok(ResolvedWebBindingContext {
            adapter_exists,
            existing_stream_adapter_id,
        })
    }

    async fn upsert_stream_tx(
        &self,
        conn: &mut SqliteConnection,
        spec: &AccountConversationStreamSpec,
    ) -> AppResult<()> {
        let stream = ConversationStream {
            id: spec.id.clone(),
            adapter_id: spec.adapter_id.clone(),
            name: spec.name.clone(),
            kind: ConversationSourceKind::Directory,
            location: spec.location.clone(),
            config_json: None,
            created_at: spec.created_at.clone(),
            updated_at: spec.updated_at.clone(),
        };
        asset_core::store::upsert_conversation_stream_sqlx_tx(conn, &stream)
            .await
            .map_err(AppError::Store)
    }

    async fn purge_stream_history_tx(
        &self,
        conn: &mut SqliteConnection,
        source_id: &str,
    ) -> AppResult<()> {
        asset_core::store::purge_web_records_for_source_sqlx_tx(conn, source_id)
            .await
            .map_err(AppError::Store)?;
        asset_core::store::clear_legacy_conversation_records_for_source_sqlx_tx(conn, source_id)
            .await
            .map_err(AppError::Store)?;
        asset_core::store::delete_conversation_stream_sqlx_tx(conn, source_id)
            .await
            .map_err(AppError::Store)?;
        asset_core::store::bump_state_revision_sqlx(conn, StateDomain::Conversations)
            .await
            .map_err(AppError::Store)?;
        Ok(())
    }
}

pub struct TestRuntime {
    kernel: Arc<KernelRuntime>,
}

impl TestRuntime {
    pub fn task_runtime(&self) -> &TaskRuntime {
        self.kernel.task_runtime()
    }
}

pub struct AppService {
    pub db: Database,
    pub runtime: TestRuntime,
    inner: AccountsService,
}

impl AppService {
    pub async fn open_with_db_path(db_path: PathBuf) -> AppResult<Self> {
        let config = Arc::new(RuntimeConfig::for_isolated_db(db_path.clone()));
        ensure_app_library_dirs_at(&config.home_dir)?;
        let db =
            asset_core::store::open_migrated_database(&db_path, DatabasePoolProfile::Cli).await?;
        let pool = db.pool().clone();
        let _ = asset_core::application::system::settings_persistence::load_or_import_app_settings_with_home_sqlx(
            &pool,
            Some(&config.home_dir),
        )
        .await?;
        let catalog =
            asset_core::infrastructure::target_catalog::TargetCatalog::builtin_for_tests()?;
        asset_core::application::system::defaults::seed_defaults_with_catalog(&pool, &catalog)
            .await?;
        let initial_settings =
            asset_core::application::system::settings_persistence::load_or_import_app_settings_sqlx(
                &pool,
            )
            .await
            .unwrap_or_else(|_| serde_json::json!({}));
        let kernel = KernelRuntime::new(
            db_path,
            db,
            asset_core::infrastructure::agent_execution::unconfigured_execution_port(),
            TaskRuntime::with_runtime_handle(tokio::runtime::Handle::current()),
            config,
            initial_settings,
        );
        let binding_port = Arc::new(TestConversationBindingPort {
            kernel: Arc::clone(&kernel),
        });
        let inner = AccountsService::new(Arc::clone(&kernel), binding_port);
        Ok(Self {
            db: kernel.db().clone(),
            runtime: TestRuntime { kernel },
            inner,
        })
    }

    pub async fn list_accounts(
        &self,
        params: crate::AccountListParams,
    ) -> AppResult<Vec<crate::AccountView>> {
        self.inner.list_accounts(params).await
    }

    pub async fn get_account(&self, account_id: &str) -> AppResult<crate::AccountView> {
        self.inner.get_account(account_id).await
    }

    pub async fn create_account(
        &self,
        params: crate::AccountCreateParams,
    ) -> AppResult<crate::AccountView> {
        self.inner.create_account(params).await
    }

    pub async fn update_account(
        &self,
        params: crate::AccountUpdateParams,
    ) -> AppResult<crate::AccountView> {
        self.inner.update_account(params).await
    }

    pub async fn set_account_enabled(
        &self,
        params: crate::AccountSetEnabledParams,
    ) -> AppResult<crate::AccountView> {
        self.inner.set_account_enabled(params).await
    }

    pub async fn update_account_health(
        &self,
        params: crate::AccountHealthUpdateParams,
    ) -> AppResult<crate::AccountView> {
        self.inner.update_account_health(params).await
    }

    pub async fn verify_account(
        &self,
        params: crate::AccountVerifyParams,
    ) -> AppResult<crate::AccountVerifyResult> {
        self.inner.verify_account(params).await
    }

    pub async fn delete_account(
        &self,
        params: crate::AccountDeleteParams,
    ) -> AppResult<crate::AccountDeleteResult> {
        self.inner.delete_account(params).await
    }

    pub async fn project_account_as_agent(
        &self,
        account_id: &str,
    ) -> AppResult<Option<agent_engine::domain::account::AgentAccount>> {
        self.inner.project_account_as_agent(account_id).await
    }

    pub fn account_credential_store(&self) -> AccountCredentialStore {
        self.inner.account_credential_store()
    }

    pub fn remove_web_profile_directory(&self, account_id: &str, stored_path: &str) -> bool {
        self.inner
            .remove_web_profile_directory(account_id, stored_path)
    }

    /// Current `state_revisions.revision` for `StateDomain::Accounts` (0 when absent).
    pub async fn accounts_revision(&self) -> i64 {
        sqlx::query_scalar(
            "SELECT COALESCE((SELECT revision FROM state_revisions WHERE domain = 'accounts'), 0)",
        )
        .fetch_one(self.db.pool())
        .await
        .expect("read accounts revision")
    }
}

/// Create a fresh migrated SQLite pool for isolated store tests.
pub async fn create_test_pool() -> sqlx::SqlitePool {
    let dir = std::env::temp_dir().join(format!(
        "assetiweave-accounts-store-{}",
        uuid::Uuid::new_v4()
    ));
    std::fs::create_dir_all(&dir).expect("create temp dir");
    asset_core::store::open_migrated_pool(&dir.join("app.db"))
        .await
        .expect("open migrated pool")
}

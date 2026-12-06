use crate::backend::application::prelude::*;
use crate::backend::application::{AppError, AppResult};

impl AppService {
    pub async fn for_tenant(&self, tenant_id: &str) -> AppResult<Self> {
        let tenant = crate::backend::store::load_tenant_sqlx(self.db.pool(), tenant_id)
            .await?
            .ok_or_else(|| AppError::NotFound(format!("tenant not found: {tenant_id}")))?;
        let membership = crate::backend::store::load_tenant_membership_sqlx(
            self.db.pool(),
            tenant_id,
            &self.request_context().principal.id,
        )
        .await?
        .ok_or_else(|| AppError::Conflict(format!("tenant membership not found: {tenant_id}")))?;
        let mut context = self.context.clone();
        context.tenant = tenant;
        context.membership = membership;
        Ok(Self {
            runtime: self.runtime.clone(),
            db: self.db.clone(),
            db_path: self.db_path.clone(),
            context,
            agent_runtime_manager: self.agent_runtime_manager.clone(),
            agent_runtime: self.agent_runtime.clone(),
            agent_execution_port: self.agent_execution_port.clone(),
            browser_runtime: self.browser_runtime.clone(),
            system_browser_reader: self.system_browser_reader.clone(),
        })
    }

    pub async fn open_for_engine() -> AppResult<Self> {
        if let Some(runtime) = crate::backend::infrastructure::runtime::current_process_runtime() {
            return Ok(Self::from_runtime(&runtime));
        }

        let config = crate::backend::infrastructure::runtime::RuntimeConfig::from_environment()?;
        let runtime = AppService::bootstrap_runtime(
            config.db_path,
            crate::backend::infrastructure::runtime::RuntimeRole::OneShot,
        )
        .await?;
        Ok(Self::from_runtime(&runtime))
    }

    /// Bind a request to the process-level runtime without I/O.
    pub fn from_runtime(
        runtime: &std::sync::Arc<crate::backend::infrastructure::runtime::AppRuntime>,
    ) -> Self {
        let snapshot = runtime.context();
        Self {
            runtime: runtime.clone(),
            db: runtime.db().clone(),
            db_path: runtime.db_path().to_path_buf(),
            context: snapshot.request_context.clone(),
            agent_runtime_manager: snapshot.agent_runtime_manager.clone(),
            agent_runtime: snapshot.agent_runtime.clone(),
            agent_execution_port: snapshot.agent_execution_port.clone(),
            browser_runtime: runtime.browser_runtime(),
            system_browser_reader: runtime.system_browser_reader(),
        }
    }

    pub fn agent_execution_port(&self) -> std::sync::Arc<dyn agent_contracts::AgentExecutionPort> {
        self.agent_execution_port.clone()
    }

    /// Rebinds this service view onto a different execution port.
    ///
    /// This is the composition-root seam for hosts that hold an already-built
    /// `AppService` (the `aiwc` CLI) and want to install the provider control-plane
    /// execution bridge. `AppService` methods read the field directly, so both the
    /// field and any subsequent `from_runtime` views must observe the new port;
    /// callers that hold the runtime can also call
    /// [`crate::backend::infrastructure::runtime::AppRuntime::replace_execution_port`].
    pub fn with_execution_port(
        mut self,
        port: std::sync::Arc<dyn agent_contracts::AgentExecutionPort>,
    ) -> Self {
        self.runtime.replace_execution_port(port.clone());
        self.agent_execution_port = port;
        self
    }

    #[cfg(test)]
    pub async fn open_with_db_path(db_path: PathBuf) -> AppResult<Self> {
        let runtime = AppService::bootstrap_runtime_isolated(
            db_path,
            crate::backend::infrastructure::runtime::RuntimeRole::OneShot,
        )
        .await?;
        Ok(Self::from_runtime(&runtime))
    }

    #[cfg(test)]
    pub async fn open_with_db_path_and_runtime(
        db_path: PathBuf,
        agent_runtime: std::sync::Arc<
            dyn crate::backend::infrastructure::agent_execution::AgentExecutionRuntime,
        >,
    ) -> AppResult<Self> {
        let service = Self::open_with_db_path(db_path).await?;
        let runtime = crate::backend::infrastructure::runtime::AppRuntime::for_test(
            service.db_path.clone(),
            service.db.clone(),
            service.context.clone(),
            service.agent_runtime_manager.clone(),
            agent_runtime.clone(),
        )
        .await;
        Ok(Self {
            runtime: runtime.clone(),
            db: service.db,
            db_path: service.db_path,
            context: service.context,
            agent_runtime_manager: service.agent_runtime_manager,
            agent_execution_port: runtime.agent_execution_port(),
            agent_runtime,
            browser_runtime: runtime.browser_runtime(),
            system_browser_reader: runtime.system_browser_reader(),
        })
    }

    #[cfg(test)]
    pub async fn open_with_db_path_and_execution_port(
        db_path: PathBuf,
        agent_execution_port: std::sync::Arc<dyn agent_contracts::AgentExecutionPort>,
    ) -> AppResult<Self> {
        let service = Self::open_with_db_path(db_path).await?;
        let runtime =
            crate::backend::infrastructure::runtime::AppRuntime::for_test_with_execution_port(
                service.db_path.clone(),
                service.db.clone(),
                service.context.clone(),
                service.agent_runtime_manager.clone(),
                service.agent_runtime.clone(),
                agent_execution_port.clone(),
            )
            .await;
        Ok(Self {
            runtime: runtime.clone(),
            db: service.db,
            db_path: service.db_path,
            context: service.context,
            agent_runtime_manager: service.agent_runtime_manager,
            agent_runtime: service.agent_runtime,
            agent_execution_port,
            browser_runtime: runtime.browser_runtime(),
            system_browser_reader: runtime.system_browser_reader(),
        })
    }

    pub fn request_context(&self) -> &RequestContext {
        &self.context
    }

    pub fn tenant_id(&self) -> &str {
        &self.context.tenant.id
    }

    pub fn pool(&self) -> &sqlx::SqlitePool {
        self.db.pool()
    }

    pub async fn overview(&self) -> AppResult<AppOverview> {
        let pool = self.db.pool();
        let tenant_id = self.tenant_id();
        Ok(AppOverview {
            source_count: crate::backend::store::count_rows_sqlx(pool, tenant_id, "sources")
                .await
                .map_err(AppError::external)?,
            asset_count: crate::backend::store::count_rows_sqlx(pool, tenant_id, "assets")
                .await
                .map_err(AppError::external)?,
            profile_count: crate::backend::store::count_rows_sqlx(pool, tenant_id, "profiles")
                .await
                .map_err(AppError::external)?,
            last_scan_status: crate::backend::store::latest_scan_status_sqlx(pool, tenant_id)
                .await
                .map_err(AppError::external)?,
        })
    }

    pub fn list_target_profile_descriptors(
        &self,
    ) -> AppResult<Vec<crate::backend::domain::TargetProfileDescriptor>> {
        Ok(self.runtime.target_catalog().descriptors().to_vec())
    }

    pub async fn refresh_target_profile_descriptors(
        &self,
    ) -> AppResult<Vec<crate::backend::domain::TargetProfileDescriptor>> {
        Ok(self
            .refresh_target_catalog_from_disk()
            .await?
            .descriptors()
            .to_vec())
    }

    async fn refresh_target_catalog_from_disk(
        &self,
    ) -> AppResult<std::sync::Arc<crate::backend::infrastructure::target_catalog::TargetCatalog>>
    {
        let catalog =
            crate::backend::infrastructure::target_catalog::TargetCatalog::load_with_overrides(
                self.runtime.target_catalog_dir(),
            )?;
        self.reconcile_tenants_with_target_catalog(&catalog).await?;
        Ok(self.runtime.publish_target_catalog(catalog))
    }

    #[cfg(test)]
    pub async fn refresh_target_catalog(
        &self,
        descriptors: Vec<crate::backend::domain::TargetProfileDescriptor>,
    ) -> AppResult<std::sync::Arc<crate::backend::infrastructure::target_catalog::TargetCatalog>>
    {
        let catalog =
            crate::backend::infrastructure::target_catalog::TargetCatalog::from_descriptors(
                descriptors,
            )?;
        self.reconcile_tenants_with_target_catalog(&catalog).await?;
        Ok(self.runtime.publish_target_catalog(catalog))
    }

    async fn reconcile_tenants_with_target_catalog(
        &self,
        catalog: &crate::backend::infrastructure::target_catalog::TargetCatalog,
    ) -> AppResult<()> {
        let principal_id = self.request_context().principal.id.clone();
        let tenants =
            crate::backend::store::list_tenants_for_principal_sqlx(self.pool(), &principal_id)
                .await?;
        for tenant in tenants {
            crate::backend::application::system::defaults::seed_tenant_defaults_with_catalog(
                self.pool(),
                &tenant.id,
                catalog,
            )
            .await?;
        }
        Ok(())
    }

    pub fn logs_get_snapshot(
        &self,
        file_name: Option<String>,
        line_limit: Option<usize>,
    ) -> AppResult<crate::backend::infrastructure::logs::LogSnapshot> {
        Ok(crate::backend::infrastructure::logs::logs_get_snapshot(
            file_name, line_limit,
        )?)
    }

    pub fn logs_open_log_directory(&self) -> AppResult<()> {
        Ok(crate::backend::infrastructure::logs::logs_open_log_directory()?)
    }

    pub fn logs_write_operation(
        &self,
        level: String,
        operation: String,
        message: String,
        fields: Option<BTreeMap<String, String>>,
    ) -> AppResult<()> {
        Ok(crate::backend::infrastructure::logs::logs_write_operation(
            level, operation, message, fields,
        )?)
    }

    pub fn app_settings_value(&self) -> Value {
        self.runtime.app_settings_value()
    }

    pub async fn get_app_settings(
        &self,
    ) -> AppResult<crate::backend::infrastructure::app_settings::AppSettingsFile> {
        let home = self.runtime.config().home_dir.clone();
        let file = crate::backend::infrastructure::app_settings::get_app_settings_with_home_sqlx(
            self.db.pool(),
            Some(&home),
        )
        .await?;
        self.runtime
            .update_app_settings_value(file.settings.clone());
        Ok(file)
    }

    pub async fn save_app_settings(
        &self,
        settings: Value,
    ) -> AppResult<crate::backend::infrastructure::app_settings::AppSettingsFile> {
        self.validate_agent_capability_assignments(&settings)
            .await?;
        self.validate_memory_settings(&settings).await?;
        let home = self.runtime.config().home_dir.clone();
        // #345: a settings save bumps this tenant's `settings` revision in the
        // same transaction as the persisted document.
        let file = crate::backend::infrastructure::app_settings::save_app_settings_for_tenant_with_home_sqlx(
            self.db.pool(),
            self.tenant_id(),
            settings,
            Some(&home),
        )
        .await?;
        self.runtime
            .update_app_settings_value(file.settings.clone());
        Ok(file)
    }

    pub async fn initialize_app_locale_if_unset(
        &self,
        locale: crate::backend::infrastructure::app_settings::AppLocale,
    ) -> AppResult<crate::backend::infrastructure::app_settings::AppSettingsFile> {
        let home = self.runtime.config().home_dir.clone();
        let file =
            crate::backend::infrastructure::app_settings::initialize_app_locale_with_home_sqlx(
                self.db.pool(),
                locale,
                Some(&home),
            )
            .await?;
        self.runtime
            .update_app_settings_value(file.settings.clone());
        Ok(file)
    }

    async fn validate_agent_capability_assignments(&self, settings: &Value) -> AppResult<()> {
        let Some(assignments) = settings.get("agentAssignments").and_then(Value::as_object) else {
            return Ok(());
        };
        let previous = self.app_settings_value();
        let previous_assignments = previous.get("agentAssignments").and_then(Value::as_object);
        let repository =
            crate::backend::store::system::AgentInstallationRepository::new(self.db.pool().clone());
        for (action_id, value) in assignments {
            let Some(agent_id) = value
                .get("agentId")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|value| !value.is_empty())
            else {
                return Err(AppError::Validation(format!(
                    "agent_not_installed: invalid assignment for {action_id}"
                )));
            };
            if previous_assignments
                .and_then(|values| values.get(action_id))
                .and_then(|assignment| assignment.get("agentId"))
                .and_then(Value::as_str)
                == Some(agent_id)
            {
                continue;
            }
            let installation = repository
                .get(agent_id)
                .await
                .map_err(AppError::external)?
                .ok_or_else(|| AppError::NotFound(format!("agent_not_installed: {agent_id}")))?;
            if !installation.enabled || !installation.execution_ready() {
                return Err(AppError::Conflict(format!("agent_not_ready: {agent_id}")));
            }
            let repo = crate::backend::store::system::ExtensionCatalogReleaseRepository::new(
                self.db.pool().clone(),
            );
            let item = if let Ok(Some((_, meta))) = repo.get_latest_agent_meta(agent_id).await {
                meta.item
            } else {
                let catalog =
                    crate::backend::domain::agents::market::catalog::CatalogService::bundled()
                        .map_err(AppError::external)?;
                catalog.item(agent_id).cloned().ok_or_else(|| {
                    AppError::Validation(format!("agent_capability_unsupported: {agent_id}"))
                })?
            };
            let purpose = match action_id.as_str() {
                "translation.card" => "card_translation",
                "memory.extraction" | "memory.generation" | "memory.project" | "memory.global"
                | "memory.recall" => "memory",
                "prompt.optimization" => "prompt_optimization",
                other => {
                    return Err(AppError::Validation(format!(
                        "agent_capability_unsupported: unknown action {other}"
                    )));
                }
            };
            if !item
                .capabilities
                .purposes
                .iter()
                .any(|candidate| candidate == purpose)
            {
                return Err(AppError::Validation(format!(
                    "agent_capability_unsupported: {agent_id}/{purpose}"
                )));
            }
        }
        Ok(())
    }

    pub async fn run_doctor(&self) -> AppResult<Value> {
        let home = self.runtime.config().home_dir.clone();
        let backup_root =
            crate::backend::application::catalog::catalog_ops::skill_backup_root_with_home_sqlx(
                self.db.pool(),
                self.tenant_id(),
                Some(&home),
            )
            .await?;
        let runtime_statuses = self.list_conversation_adapter_runtime_statuses().await?;
        let (runtime_status, runtime_message) =
            conversation_runtime_doctor_summary(&runtime_statuses);
        let pool = self.db.pool();
        let tenant_id = self.tenant_id();
        let source_count = crate::backend::store::count_rows_sqlx(pool, tenant_id, "sources")
            .await
            .map_err(AppError::external)?;
        Ok(json!({
            "checks": [
                { "name": "database", "status": "pass", "message": self.db_path.to_string_lossy() },
                {
                    "name": "skill_backup_root",
                    "status": if backup_root.exists() { "pass" } else { "fail" },
                    "message": backup_root.to_string_lossy()
                },
                {
                    "name": "sources",
                    "status": "pass",
                    "message": format!("{source_count} sources")
                },
                {
                    "name": "tenant",
                    "status": "pass",
                    "message": self.tenant_id()
                },
                {
                    "name": "conversation_adapter_runtimes",
                    "status": runtime_status,
                    "message": runtime_message,
                    "details": runtime_statuses
                }
            ]
        }))
    }
}

fn conversation_runtime_doctor_summary(
    runtime_statuses: &[crate::backend::infrastructure::conversations::ConversationAdapterRuntimeStatus],
) -> (&'static str, String) {
    let available_runtime_count = runtime_statuses
        .iter()
        .filter(|status| status.available)
        .count();
    let unavailable_required = runtime_statuses
        .iter()
        .filter(|status| status.required_version.is_some() && !status.available)
        .map(|status| {
            let requirement = status.required_version.as_deref().unwrap_or_default();
            format!("{:?} {requirement}", status.kind).to_ascii_lowercase()
        })
        .collect::<Vec<_>>();
    if unavailable_required.is_empty() {
        (
            "pass",
            format!(
                "{available_runtime_count}/{} runtimes available; all required conversation plugin runtimes available",
                runtime_statuses.len()
            ),
        )
    } else {
        (
            "warn",
            format!(
                "missing required conversation plugin runtimes: {}; {available_runtime_count}/{} runtimes available",
                unavailable_required.join(", "),
                runtime_statuses.len()
            ),
        )
    }
}

#[cfg(test)]
#[path = "system_tests.rs"]
mod tests;

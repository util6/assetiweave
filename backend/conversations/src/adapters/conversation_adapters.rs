use crate::model::{ConversationAdapter, ConversationStream};
use crate::params::{ConversationAdapterPackageChangeParams, ConversationAdapterUnregisterParams};
use serde_json::{json, Value};

use crate::service::ConversationsService;
use asset_core::contracts::{AppError, AppResult};

pub fn conversation_storage_error<E: Into<AppError>>(error: E) -> AppError {
    error.into()
}

pub fn conversation_external_error(error: impl std::fmt::Display) -> AppError {
    AppError::external(error)
}

impl ConversationsService {
    pub async fn conversation_payload_policy_reparse_required(&self) -> AppResult<bool> {
        crate::storage::conversation_payload_policy_reparse_required_sqlx(
            self.kernel.pool(),
            crate::adapters::runner::CONVERSATION_PAYLOAD_POLICY_VERSION,
        )
        .await
        .map_err(conversation_storage_error)
    }

    /// List adapters with the effective enablement from SQLite `plugin_enablements`.
    ///
    /// Adapter metadata comes from `conversation_adapters`; `enabled` is always
    /// overwritten from `plugin_enablements` on this call so cross-process
    /// changes are visible without a restart and no cached enabled set exists.
    pub async fn list_conversation_adapters(&self) -> AppResult<Vec<ConversationAdapter>> {
        let mut adapters =
            crate::sync::conversation_storage::list_adapters(self.kernel.pool()).await?;
        let enablement = self.load_plugin_enablement().await?;
        enablement.apply(&mut adapters);
        Ok(adapters)
    }

    pub fn scaffold_conversation_adapter(
        &self,
        params: crate::adapters::runner::ExternalAdapterScaffoldParams,
    ) -> AppResult<crate::adapters::runner::ExternalAdapterScaffoldResult> {
        crate::adapters::runner::scaffold_external_adapter(params)
            .map_err(conversation_external_error)
    }

    pub fn validate_conversation_adapter(
        &self,
        params: crate::adapters::runner::ExternalAdapterValidateParams,
    ) -> AppResult<crate::adapters::runner::ExternalAdapterValidationResult> {
        Ok(crate::adapters::runner::validate_external_adapter(params)?)
    }

    pub async fn list_conversation_adapter_runtime_statuses(
        &self,
    ) -> AppResult<Vec<crate::adapters::runner::ConversationAdapterRuntimeStatus>> {
        let adapters = self.list_conversation_adapters().await?;
        let sources = self.list_conversation_streams().await?;
        let settings = self.kernel.app_settings_value();
        crate::adapters::runner::list_conversation_adapter_runtime_statuses_with_settings(
            &adapters, &sources, &settings,
        )
        .await
        .map_err(conversation_external_error)
    }

    pub async fn register_conversation_adapter(
        &self,
        params: crate::adapters::runner::ExternalAdapterRegisterParams,
    ) -> AppResult<Value> {
        let dry_run = params.dry_run;
        let settings = self.kernel.app_settings_value();
        let preview =
            crate::adapters::runner::register_external_adapter_with_settings(params, &settings)
                .await
                .map_err(conversation_external_error)?;
        let mut adapter =
            crate::adapters::runner::adapter_from_registration_preview(preview.clone())?;
        let pool = self.kernel.pool();
        let existing = crate::sync::conversation_storage::load_adapter(pool, &adapter.id)
            .await
            .map_err(conversation_storage_error)?;
        let reactivating_builtin = existing.as_ref().is_some_and(|existing| {
            existing.trust_state == crate::model::ConversationAdapterTrustState::BuiltIn
        });
        if reactivating_builtin {
            adapter.trust_state = crate::model::ConversationAdapterTrustState::BuiltIn;
            adapter.enabled = true;
        }
        let preflight = self
            .prepare_conversation_adapter_package_change(ConversationAdapterPackageChangeParams {
                action: crate::model::ConversationAdapterPackageChangeAction::Register,
                package_id: None,
                adapter_id: Some(adapter.id.clone()),
            })
            .await?;
        if !preflight.task_conflicts.is_empty() {
            return Err(AppError::Conflict(format!(
                "conversation adapter registration conflicts with running tasks: {}",
                preflight.task_conflicts.join(", ")
            )));
        }
        if !dry_run {
            crate::sync::conversation_storage::save_adapter(pool, &adapter)
                .await
                .map_err(conversation_storage_error)?;
            // Registration is an explicit user action: record the declaration in
            // SQLite `plugin_enablements`, the single enablement authority (#346).
            self.declare_adapter_plugin_enabled(&adapter.id).await?;
            // 注册是适配器进入系统的另一条入口：内置数据流可能因为适配器此前
            // 不存在而从未落库，这里补一次（幂等，不覆盖用户改过的行）。
            crate::sync::conversation_storage::seed_builtin_sources(pool).await;
        }
        Ok(preview)
    }

    pub async fn unregister_conversation_adapter(
        &self,
        params: ConversationAdapterUnregisterParams,
    ) -> AppResult<Value> {
        let preflight = self
            .prepare_conversation_adapter_package_change(ConversationAdapterPackageChangeParams {
                action: crate::model::ConversationAdapterPackageChangeAction::Unregister,
                package_id: None,
                adapter_id: Some(params.adapter_id.clone()),
            })
            .await?;
        if !preflight.task_conflicts.is_empty() {
            return Err(AppError::Conflict(format!(
                "conversation adapter unregister conflicts with running tasks: {}",
                preflight.task_conflicts.join(", ")
            )));
        }
        if !params.dry_run && !params.yes {
            return Err(AppError::Validation(
                "conversation.adapter.unregister requires --yes".to_string(),
            ));
        }
        let pool = self.kernel.pool();
        let adapter = crate::sync::conversation_storage::load_adapter(pool, &params.adapter_id)
            .await
            .map_err(conversation_storage_error)?
            .ok_or_else(|| {
                AppError::NotFound(format!(
                    "conversation adapter not found: {}",
                    params.adapter_id
                ))
            })?;
        if params.dry_run {
            return Ok(json!({
                "dry_run": true,
                "unregistered": false,
                "adapter": adapter,
                "preflight": preflight
            }));
        }
        if adapter.trust_state == crate::model::ConversationAdapterTrustState::BuiltIn {
            // `plugin_enablements` is the single enablement truth source; never
            // write back to the legacy SQLite `conversation_adapters.enabled` column.
            self.set_conversation_adapter_enabled(&params.adapter_id, false)
                .await?;
            let mut adapter = adapter;
            adapter.enabled = false;
            return Ok(json!({
                "dry_run": false,
                "unregistered": false,
                "disabled": true,
                "adapter": adapter
            }));
        }
        // #355: remove the declaration before the row/package disappears so the
        // adapter→package bridge can still resolve the branded plugin id. Disabling
        // an id that was never declared is a no-op, so this never deletes an entry
        // the user made elsewhere.
        self.set_conversation_adapter_enabled(&params.adapter_id, false)
            .await?;
        let adapter = crate::adapters::adapters::delete_conversation_adapter_registration_sqlx(
            pool,
            &params.adapter_id,
            preflight.package_id.as_deref(),
        )
        .await
        .map_err(conversation_storage_error)?
        .ok_or_else(|| {
            AppError::NotFound(format!(
                "conversation adapter not found: {}",
                params.adapter_id
            ))
        })?;
        Ok(json!({
            "dry_run": false,
            "unregistered": true,
            "adapter": adapter
        }))
    }

    pub async fn try_run_conversation_adapter(
        &self,
        params: crate::adapters::runner::ExternalAdapterTryRunParams,
    ) -> AppResult<crate::adapters::runner::ExternalAdapterRunResult> {
        let settings = self.kernel.app_settings_value();
        crate::adapters::runner::try_run_external_adapter_with_settings(params, &settings)
            .await
            .map_err(conversation_external_error)
    }

    pub async fn project_conversation_command_parts(
        &self,
        params: crate::adapters::runner::ConversationCommandProjectionParams,
    ) -> AppResult<Vec<crate::adapters::runner::ConversationCommandProjection>> {
        let adapter = self
            .list_conversation_adapters()
            .await?
            .into_iter()
            .find(|adapter| adapter.id == params.adapter_id)
            .ok_or_else(|| {
                AppError::NotFound(format!(
                    "conversation adapter not found: {}",
                    params.adapter_id
                ))
            })?;
        let supports_adapter_projection = adapter
            .capabilities
            .iter()
            .any(|capability| capability == "project_command_parts");
        let settings = self.kernel.app_settings_value();
        if supports_adapter_projection {
            match crate::adapters::runner::project_external_adapter_command_parts_with_settings(
                &adapter,
                &params.parts,
                &settings,
            )
            .await
            {
                Ok(projections) => return Ok(projections),
                Err(error) => tracing::warn!(
                    action = "conversation.command_projection.fallback",
                    adapter_id = %adapter.id,
                    error = %error,
                    "adapter command projector failed; using the core projector"
                ),
            }
        }

        let common_dir = self.kernel.config().common_runtime_dir();
        let core_projector =
            crate::adapters::runner::ensure_shell_command_projector_at(&common_dir)?;
        crate::adapters::runner::project_external_adapter_command_parts_with_settings(
            &core_projector,
            &params.parts,
            &settings,
        )
        .await
        .map_err(conversation_external_error)
    }

    /// List the persisted conversation data streams.
    ///
    /// This is an internal/test-facing accessor, **not** a user surface: the
    /// legacy conversation-source CLI/Tauri/UI concept was removed (#351). It
    /// only feeds runtime-status derivation and sync fan-out.
    pub async fn list_conversation_streams(&self) -> AppResult<Vec<ConversationStream>> {
        crate::sync::conversation_streams::list_sources(self.kernel.pool())
            .await
            .map_err(conversation_storage_error)
    }

    /// Persist a single data stream identity (test / internal seeding helper).
    pub async fn save_conversation_stream(&self, stream: &ConversationStream) -> AppResult<()> {
        crate::sync::conversation_streams::save_source(self.kernel.pool(), stream)
            .await
            .map_err(conversation_storage_error)
    }
}

#[cfg(test)]
#[path = "conversation_adapters_tests.rs"]
mod tests;

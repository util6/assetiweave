use super::*;
use crate::backend::application::prelude::*;
use crate::backend::domain::ConversationAdapterPackageChangeAction;
use plugin_manager::ProgressReporter;

impl AppService {
    pub async fn install_conversation_adapter_package(
        &self,
        params: ConversationAdapterPackageInstallParams,
    ) -> AppResult<Value> {
        self.install_conversation_adapter_package_with_progress(params, ProgressReporter::none())
            .await
    }

    /// #340：安装写路径的公共实现。`progress` 会一路桥接到
    /// `plugin_manager::ArtifactInstaller`，供 ADR-0017 流水线展示阶段进度。
    pub(crate) async fn install_conversation_adapter_package_with_progress(
        &self,
        params: ConversationAdapterPackageInstallParams,
        progress: ProgressReporter,
    ) -> AppResult<Value> {
        let preflight = self
            .prepare_conversation_adapter_package_change(ConversationAdapterPackageChangeParams {
                action: ConversationAdapterPackageChangeAction::Install,
                package_id: Some(params.package_id.clone()),
                adapter_id: None,
            })
            .await?;
        reject_conversation_package_task_conflicts(&preflight)?;
        if !params.dry_run && !params.yes {
            return Err(AppError::Validation(
                "conversation adapter package install requires --yes".to_string(),
            ));
        }
        if params
            .version
            .as_deref()
            .and_then(clean_non_empty_string)
            .is_some()
        {
            let result = self
                .install_conversation_adapter_package_release_with_progress(params, progress)
                .await?;
            self.runtime.refresh_conversation_adapter_catalog().await?;
            return Ok(result);
        }

        if let Some(result) = promote_pending_local_workspace(
            self,
            &params.package_id,
            ConversationAdapterPackageChangeAction::Install,
            params.dry_run,
        )
        .await?
        {
            if !params.dry_run {
                self.runtime.refresh_conversation_adapter_catalog().await?;
            }
            return Ok(result);
        }

        let catalog = load_conversation_script_catalog(params.catalog_url.as_deref())?;
        let package_id = params.package_id.trim();
        let item = catalog
            .items
            .into_iter()
            .find(|item| item.package_id() == package_id)
            .ok_or_else(|| format!("conversation adapter package not found: {package_id}"))
            .map_err(AppError::external)?;
        validate_conversation_script_catalog_item(&item)?;

        let result = install_conversation_adapter_package_from_item_with_progress(
            self,
            &item,
            params.dry_run,
            params.catalog_url.as_deref(),
            progress,
        )
        .await?;
        if !params.dry_run {
            self.runtime.refresh_conversation_adapter_catalog().await?;
        }
        Ok(result)
    }

    pub async fn update_conversation_adapter_package(
        &self,
        params: ConversationAdapterPackageInstallParams,
    ) -> AppResult<Value> {
        self.update_conversation_adapter_package_with_progress(params, ProgressReporter::none())
            .await
    }

    /// #340：升级写路径。升级前用 #339 的四态判定拦截 `AheadOfRemote`：
    /// 本地版本领先远端时「更新」不得静默覆盖（显式指定 version 的版本切换除外）。
    pub(crate) async fn update_conversation_adapter_package_with_progress(
        &self,
        params: ConversationAdapterPackageInstallParams,
        progress: ProgressReporter,
    ) -> AppResult<Value> {
        let preflight = self
            .prepare_conversation_adapter_package_change(ConversationAdapterPackageChangeParams {
                action: ConversationAdapterPackageChangeAction::Update,
                package_id: Some(params.package_id.clone()),
                adapter_id: None,
            })
            .await?;
        reject_conversation_package_task_conflicts(&preflight)?;
        if !params.dry_run && !params.yes {
            return Err(AppError::Validation(
                "conversation adapter package update requires --yes".to_string(),
            ));
        }
        if params
            .version
            .as_deref()
            .and_then(clean_non_empty_string)
            .is_some()
        {
            // 显式版本切换 / 回滚：跳过 AheadOfRemote 拦截，这是用户主动选择。
            let result = self
                .install_conversation_adapter_package_release_with_progress(params, progress)
                .await?;
            self.runtime.refresh_conversation_adapter_catalog().await?;
            return Ok(result);
        }

        if let Some(result) = promote_pending_local_workspace(
            self,
            &params.package_id,
            ConversationAdapterPackageChangeAction::Update,
            params.dry_run,
        )
        .await?
        {
            if !params.dry_run {
                self.runtime.refresh_conversation_adapter_catalog().await?;
            }
            return Ok(result);
        }

        let catalog = load_conversation_script_catalog(params.catalog_url.as_deref())?;
        let package_id = params.package_id.trim();
        let item = catalog
            .items
            .into_iter()
            .find(|item| item.package_id() == package_id)
            .ok_or_else(|| format!("conversation adapter package not found: {package_id}"))
            .map_err(AppError::external)?;
        validate_conversation_script_catalog_item(&item)?;
        if !params.dry_run {
            ensure_update_not_behind_remote(self, package_id, &item.version).await?;
        }
        let result = install_conversation_adapter_package_from_item_with_progress(
            self,
            &item,
            params.dry_run,
            params.catalog_url.as_deref(),
            progress,
        )
        .await?;
        if !params.dry_run {
            self.runtime.refresh_conversation_adapter_catalog().await?;
        }
        Ok(result)
    }

    pub async fn uninstall_conversation_adapter_package(
        &self,
        params: ConversationAdapterPackageUninstallParams,
    ) -> AppResult<Value> {
        let preflight = self
            .prepare_conversation_adapter_package_change(ConversationAdapterPackageChangeParams {
                action: ConversationAdapterPackageChangeAction::Uninstall,
                package_id: Some(params.package_id.clone()),
                adapter_id: None,
            })
            .await?;
        reject_conversation_package_task_conflicts(&preflight)?;
        if !params.dry_run && !params.yes {
            return Err(AppError::Validation(
                "conversation adapter package uninstall requires --yes".to_string(),
            ));
        }
        let package_id = params.package_id.trim();
        if package_id.is_empty() {
            return Err(AppError::Validation(
                "conversation adapter package id is required".to_string(),
            ));
        }
        let package = self
            .load_conversation_adapter_package(package_id)
            .await?
            .ok_or_else(|| format!("conversation adapter package not found: {package_id}"))
            .map_err(AppError::external)?;

        if params.dry_run {
            return Ok(json!({
                "dry_run": true,
                "uninstalled": false,
                "package": package,
                "preflight": preflight
            }));
        }

        let uninstalled = super::super::conversation_storage::deactivate_package(
            self.db.pool(),
            &package.package_id,
            &package.adapter_id,
        )
        .await
        .map_err(AppError::external)?;
        self.runtime.refresh_conversation_adapter_catalog().await?;
        Ok(json!({
            "dry_run": false,
            "uninstalled": true,
            "package": uninstalled,
            "preserved_managed_paths": preflight.managed_paths
        }))
    }

    pub async fn install_conversation_script(
        &self,
        params: ConversationScriptInstallParams,
    ) -> AppResult<Value> {
        self.install_conversation_adapter_package(ConversationAdapterPackageInstallParams {
            catalog_url: params.catalog_url,
            source_dir: None,
            package_id: params.item_id,
            version: None,
            dry_run: params.dry_run,
            yes: params.yes,
        })
        .await
    }
}

/// #340：升级前的四态拦截。本地版本严格领先远端（`AheadOfRemote`）时，
/// 「更新」不得用旧版本静默覆盖；显式版本切换 / 回滚不走这里。
pub(crate) fn conversation_update_blocked(
    installed_version: Option<&str>,
    target_version: &str,
) -> bool {
    decide_market_update(MarketUpdateInput {
        install_source: crate::backend::domain::InstallSourceKind::Registry,
        installed_version,
        remote: RemoteCatalog::Latest(target_version),
        pending_local_change: false,
    })
    .ahead_of_remote
}

async fn ensure_update_not_behind_remote(
    service: &AppService,
    package_id: &str,
    target_version: &str,
) -> AppResult<()> {
    let Some(package) = service
        .load_conversation_adapter_package(package_id)
        .await?
    else {
        return Ok(());
    };
    if conversation_update_blocked(Some(package.version.as_str()), target_version.trim()) {
        return Err(AppError::Domain {
            code: "conversation.update.ahead_of_remote".to_string(),
            message: format!(
                "installed conversation adapter package {package_id} {} is ahead of the catalog version {target_version}; use an explicit version switch or rollback to change it",
                package.version
            ),
            retryable: false,
            details: None,
        });
    }
    Ok(())
}

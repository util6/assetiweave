use crate::backend::application::prelude::*;
use crate::backend::application::AppResult as RuntimeAppResult;
use crate::backend::infrastructure::tasks::{InfraError, StageGuard};
use agent_providers::{
    acp_market::effective_runtime_driver, AcpMarketEntry, DriverKind, ManagedRuntimeRequest,
    PackageRunnerKind, ProviderInstanceConfig, ProviderInstanceId, ProviderService,
    ProviderServiceError, RuntimeForm,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum DistributionPreference {
    Auto,
    BinaryArchive,
    Npx,
    Uvx,
}

impl DistributionPreference {
    pub(super) fn parse(raw: Option<&str>) -> RuntimeAppResult<Self> {
        let Some(value) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
            return Ok(Self::Auto);
        };
        match value {
            "auto" => Ok(Self::Auto),
            "binary" | "binary_archive" => Ok(Self::BinaryArchive),
            "npx" => Ok(Self::Npx),
            "uvx" => Ok(Self::Uvx),
            other => Err(AppError::Validation(format!(
                "不支持的分发形态「{other}」（支持 auto / binary_archive / npx / uvx）"
            ))),
        }
    }

    pub(super) fn resolve(
        self,
        entry: &AcpMarketEntry,
        installed: Option<RuntimeForm>,
    ) -> Result<RuntimeForm, String> {
        let explicit = match self {
            Self::Auto => None,
            Self::BinaryArchive => Some(RuntimeForm::BinaryArchive),
            Self::Npx => Some(RuntimeForm::Npx),
            Self::Uvx => Some(RuntimeForm::Uvx),
        };
        if let Some(form) = explicit {
            if is_form_available(entry, form) {
                return Ok(form);
            }
            return Err(format!(
                "「{}」在当前平台没有可用的 {} 分发包。",
                entry.name,
                form.as_str()
            ));
        }
        if let Some(form) =
            installed.filter(|form| form.is_managed() && is_form_available(entry, *form))
        {
            return Ok(form);
        }
        for candidate in [
            RuntimeForm::BinaryArchive,
            RuntimeForm::Npx,
            RuntimeForm::Uvx,
        ] {
            if is_form_available(entry, candidate) {
                return Ok(candidate);
            }
        }
        Err(format!(
            "「{}」当前没有适配本机平台的可安装分发包。",
            entry.name
        ))
    }
}

fn is_form_available(entry: &AcpMarketEntry, form: RuntimeForm) -> bool {
    match form {
        RuntimeForm::BinaryArchive => entry.usable_binary().is_some(),
        RuntimeForm::Npx => entry.package_form(RuntimeForm::Npx).is_some(),
        RuntimeForm::Uvx => entry.package_form(RuntimeForm::Uvx).is_some(),
        RuntimeForm::CustomCommand => false,
    }
}

pub(super) fn request_for_form(
    entry: &AcpMarketEntry,
    form: RuntimeForm,
) -> Result<ManagedRuntimeRequest, String> {
    match form {
        RuntimeForm::BinaryArchive => entry
            .binary_install()
            .map(ManagedRuntimeRequest::Binary)
            .ok_or_else(|| format!("「{}」缺少当前平台的二进制构建信息。", entry.name)),
        RuntimeForm::Npx => entry
            .package_install(PackageRunnerKind::Npx)
            .map(ManagedRuntimeRequest::Package)
            .ok_or_else(|| format!("「{}」未提供 npx 分发包。", entry.name)),
        RuntimeForm::Uvx => entry
            .package_install(PackageRunnerKind::Uvx)
            .map(ManagedRuntimeRequest::Package)
            .ok_or_else(|| format!("「{}」未提供 uvx 分发包。", entry.name)),
        RuntimeForm::CustomCommand => Err("自定义命令不能通过 ACP 市场安装或升级。".to_string()),
    }
}

/// Maps `ProviderServiceError` into a stable diagnostic `(code, bilingual_message, retryable)`
/// so both Task Center failures and inline UI banners present actionable guidance.
pub(super) fn format_provider_error(error: &ProviderServiceError) -> (String, String, bool) {
    match error {
        ProviderServiceError::RuntimeHasActiveSessions {
            driver,
            active_sessions,
        } => (
            "runtime_active_sessions".to_string(),
            format!(
                "活跃会话租约占用，已安全拦截卸载（{driver} 当前仍有 {active_sessions} 个活跃会话正在运行）。请等待或关闭相关会话后再重试。[active_sessions={active_sessions}]"
            ),
            true,
        ),
        ProviderServiceError::RuntimeInUse {
            driver,
            instance_count,
        } => (
            "runtime_in_use".to_string(),
            format!(
                "运行时仍被 {instance_count} 个已启用实例使用（{driver}），请先停用相关实例后再卸载。[enabled_instances={instance_count}]"
            ),
            true,
        ),
        ProviderServiceError::RuntimeHostMissing { runner, hint } => (
            "runtime_host_missing".to_string(),
            format!(
                "宿主缺少 `{runner}` 运行器，无法准备受管包环境：{hint}。请在系统安装 `{runner}` 后重试，或切换为「二进制包」分发形态。[missing_runner={runner}]"
            ),
            false,
        ),
        ProviderServiceError::RuntimeManualOnly { driver } => (
            "runtime_manual_only".to_string(),
            format!(
                "运行时「{driver}」为手动或系统环境维护，应用不会修改或卸载外部可执行文件。[manual_only]"
            ),
            false,
        ),
        ProviderServiceError::MaintenanceBusy { target } => (
            "maintenance_busy".to_string(),
            format!(
                "目标「{target}」正在执行其他维护操作（单飞锁冲突），请等待当前任务完成后再试。[maintenance_busy]"
            ),
            true,
        ),
        ProviderServiceError::Registry(err) => (
            "plugin_registry_error".to_string(),
            format!("ACP 注册表访问失败，请检查网络连接或使用离线缓存：{err}"),
            true,
        ),
        ProviderServiceError::PackageRunner(err) => (
            "package_runner_error".to_string(),
            format!("受管包运行器准备失败：{err}"),
            false,
        ),
        _ => (error.code().to_string(), error.user_message(), false),
    }
}

pub(super) fn fail_stage_with_provider_error(
    guard: &mut StageGuard,
    error: &ProviderServiceError,
) -> InfraError {
    let (code, message, retryable) = format_provider_error(error);
    guard.record_failure(&code, message.clone(), retryable);
    InfraError::external(message)
}

pub(super) async fn ensure_default_acp_instance(
    provider: &ProviderService,
    entry: &AcpMarketEntry,
    driver: &DriverKind,
) -> Result<Option<ProviderInstanceId>, ProviderServiceError> {
    let existing = provider.list_instances().await?;
    if let Some(found) = existing
        .iter()
        .find(|record| effective_runtime_driver(&record.config) == *driver)
    {
        if !found.config.enabled {
            provider
                .set_instance_enabled(found.instance_id(), true)
                .await?;
        }
        return Ok(Some(found.config.instance_id.clone()));
    }
    let Ok(instance_id) = ProviderInstanceId::parse(entry.id.as_str()) else {
        return Ok(None);
    };
    if let Ok(found) = provider.get_instance(&instance_id).await {
        return Ok(Some(found.config.instance_id));
    }
    let mut config = ProviderInstanceConfig::new(instance_id.clone(), DriverKind::GenericAcp);
    config.display_name = Some(if entry.name.trim().is_empty() {
        entry.id.clone()
    } else {
        entry.name.clone()
    });
    config.driver_config = Some(serde_json::json!({ "agent": entry.id }));
    provider.create_instance(config, None).await?;
    Ok(Some(instance_id))
}

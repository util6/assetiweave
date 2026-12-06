//! `aiwc provider` 的安装/升级/卸载计划规划、预览令牌与错误映射（#381）。
//!
//! 将纯规划与错误投影从 [`super::provider::ProviderOperations`] 拆出，使两者均保持在
//! 500 行关注线以下，并消除命令层对 `&'static str` 动作标签的裸字符串分派。

use agent_contracts::DriverKind;
use agent_providers::{
    runtime_driver_for_agent, AcpMarketEntry, BinaryArchiveInstall, ManagedRuntimeRequest,
    PackageRuntimeInstall, ProviderServiceError, RuntimeForm,
};
use plugin_manager::PackageRunnerKind;

use crate::args::provider::RuntimeDistribution;
use crate::error::CliError;

/// 受管运行时的安装或升级动作枚举，替代裸 `&'static str` 字符串字面量。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlanAction {
    Install,
    Upgrade,
}

impl PlanAction {
    /// 用于稳定 JSON 字段、CLI 提示与预览令牌的规范名称。
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Install => "install",
            Self::Upgrade => "upgrade",
        }
    }

    /// 是否为就地升级既有受管运行时。
    pub const fn is_upgrade(self) -> bool {
        matches!(self, Self::Upgrade)
    }
}

/// 一次安装/升级的完整计划；预览与生效共用同一份解析结果。
#[derive(Debug, Clone)]
pub struct InstallPlan {
    pub action: PlanAction,
    pub id: String,
    pub entry_name: String,
    pub driver: DriverKind,
    pub version: String,
    pub distribution: RuntimeForm,
    pub source: Option<String>,
    pub binary: Option<BinaryArchiveInstall>,
    pub package: Option<PackageRuntimeInstall>,
}

impl InstallPlan {
    /// 确定性预览令牌：同一 (动作, 条目, 版本, 分发形态) 永远得到同一 token。
    pub fn preview_token(&self) -> String {
        preview_token(&[
            self.action.as_str(),
            &self.id,
            self.driver.as_str(),
            &self.version,
            self.distribution.as_str(),
        ])
    }

    pub(crate) fn request(&self) -> Option<ManagedRuntimeRequest> {
        if let Some(binary) = &self.binary {
            return Some(ManagedRuntimeRequest::Binary(binary.clone()));
        }
        self.package.clone().map(ManagedRuntimeRequest::Package)
    }
}

/// 一次卸载的完整计划（含安全门禁所需的引用计数）。
#[derive(Debug, Clone)]
pub struct UninstallPlan {
    pub id: String,
    pub driver: DriverKind,
    pub managed_dir: Option<String>,
    pub enabled_instances: u64,
}

impl UninstallPlan {
    pub fn preview_token(&self) -> String {
        preview_token(&["uninstall", &self.id, self.driver.as_str()])
    }
}

/// Picks the distribution form: an explicit request wins, otherwise the installed
/// form, otherwise auto (binary → npx → uvx).
pub(crate) fn resolve_form(
    entry: &AcpMarketEntry,
    requested: RuntimeDistribution,
    installed: Option<RuntimeForm>,
) -> Result<RuntimeForm, Box<CliError>> {
    let explicit = match requested {
        RuntimeDistribution::Binary => Some(RuntimeForm::BinaryArchive),
        RuntimeDistribution::Npx => Some(RuntimeForm::Npx),
        RuntimeDistribution::Uvx => Some(RuntimeForm::Uvx),
        RuntimeDistribution::Auto => None,
    };
    if let Some(form) = explicit {
        let available = match form {
            RuntimeForm::BinaryArchive => entry.usable_binary().is_some(),
            RuntimeForm::Npx => entry.package_form(RuntimeForm::Npx).is_some(),
            RuntimeForm::Uvx => entry.package_form(RuntimeForm::Uvx).is_some(),
            RuntimeForm::CustomCommand => false,
        };
        if !available {
            return Err(Box::new(CliError::new_with_hint(
                "DISTRIBUTION_UNAVAILABLE",
                format!(
                    "'{}' publishes no usable {} distribution for this host",
                    entry.id,
                    form.as_str()
                ),
                format!("run 'aiwc provider market inspect {}'", entry.id),
            )));
        }
        return Ok(form);
    }
    if let Some(form) = installed.filter(|form| form.is_managed()) {
        return Ok(form);
    }
    if entry.usable_binary().is_some() {
        return Ok(RuntimeForm::BinaryArchive);
    }
    if entry.package_form(RuntimeForm::Npx).is_some() {
        return Ok(RuntimeForm::Npx);
    }
    if entry.package_form(RuntimeForm::Uvx).is_some() {
        return Ok(RuntimeForm::Uvx);
    }
    Err(Box::new(CliError::new_with_hint(
        "DISTRIBUTION_UNAVAILABLE",
        format!(
            "'{}' publishes no installable distribution for this host",
            entry.id
        ),
        format!("run 'aiwc provider market inspect {}'", entry.id),
    )))
}

pub(crate) fn plan_for(
    action: PlanAction,
    entry: &AcpMarketEntry,
    form: RuntimeForm,
    version: String,
) -> Result<InstallPlan, Box<CliError>> {
    let mut plan = InstallPlan {
        action,
        id: entry.id.clone(),
        entry_name: if entry.name.trim().is_empty() {
            entry.id.clone()
        } else {
            entry.name.clone()
        },
        driver: runtime_driver_for_agent(&entry.id),
        version: version.clone(),
        distribution: form,
        source: None,
        binary: None,
        package: None,
    };
    match form {
        RuntimeForm::BinaryArchive => {
            if version != entry.version {
                return Err(Box::new(CliError::new_with_hint(
                    "VERSION_NOT_AVAILABLE",
                    format!(
                        "binary distribution of '{}' only publishes version {}",
                        entry.id, entry.version
                    ),
                    "drop --version to install the published binary, or pick --distribution npx|uvx to pin a package version",
                )));
            }
            let mut spec = entry.binary_install().ok_or_else(|| {
                Box::new(CliError::new(
                    "DISTRIBUTION_UNAVAILABLE",
                    format!("'{}' has no host-matched binary build", entry.id),
                ))
            })?;
            spec.version = version;
            plan.source = Some(spec.archive_url.clone());
            plan.binary = Some(spec);
        }
        RuntimeForm::Npx | RuntimeForm::Uvx => {
            let kind = if form == RuntimeForm::Npx {
                PackageRunnerKind::Npx
            } else {
                PackageRunnerKind::Uvx
            };
            let mut spec = entry.package_install(kind).ok_or_else(|| {
                Box::new(CliError::new(
                    "DISTRIBUTION_UNAVAILABLE",
                    format!("'{}' publishes no {} package", entry.id, form.as_str()),
                ))
            })?;
            spec.version = Some(version);
            plan.source = Some(spec.package.clone());
            plan.package = Some(spec);
        }
        RuntimeForm::CustomCommand => {
            return Err(Box::new(CliError::new_with_hint(
                "RUNTIME_MANUAL_ONLY",
                "custom commands are registered manually and cannot be installed from the marketplace",
                "run 'aiwc provider list' to inspect the existing manual runtime",
            )));
        }
    }
    Ok(plan)
}

pub(crate) fn parse_driver(id: &str) -> Result<DriverKind, Box<CliError>> {
    DriverKind::parse(id).map_err(|_| Box::new(not_found(id)))
}

pub(crate) fn not_found(id: &str) -> CliError {
    CliError::new_with_hint(
        "PROVIDER_NOT_FOUND",
        format!("provider not found: {id}"),
        "run 'aiwc provider list' or 'aiwc provider market list'",
    )
}

/// FNV-1a 64-bit over the plan identity: stable across processes and platforms.
pub fn preview_token(parts: &[&str]) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for part in parts {
        for byte in part.as_bytes() {
            hash ^= u64::from(*byte);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
        hash ^= 0xff;
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{hash:016x}")
}

pub(crate) fn map_error(error: ProviderServiceError) -> CliError {
    let (code, hint) = match error.code() {
        "not_found" => (
            "PROVIDER_NOT_FOUND",
            "run 'aiwc provider list' to see what is installed",
        ),
        "already_exists" => (
            "PROVIDER_ALREADY_EXISTS",
            "run 'aiwc provider inspect <id>' to see the existing provider",
        ),
        "runtime_in_use" => (
            "RUNTIME_IN_USE",
            "disable the instances that still use it first: 'aiwc provider disable <id>'",
        ),
        "runtime_manual_only" => (
            "RUNTIME_MANUAL_ONLY",
            "the app only upgrades or removes runtimes it installed itself; external files are untouched",
        ),
        "runtime_host_missing" => (
            "RUNTIME_HOST_MISSING",
            "install the package runner (npx or uvx) or pick '--distribution binary'",
        ),
        "maintenance_busy" => (
            "MAINTENANCE_BUSY",
            "another install/upgrade is already running for this driver; retry when it finishes",
        ),
        "invalid_request" | "contract_error" => (
            "INVALID_PARAMETER",
            "run 'aiwc provider market inspect <id>' and retry with a supported value",
        ),
        "plugin_registry_error" => (
            "MARKET_UNAVAILABLE",
            "check the network or retry with '--offline' to use the cached snapshot",
        ),
        "adapter_unavailable" => (
            "ADAPTER_UNAVAILABLE",
            "no adapter is registered for this driver in this build",
        ),
        _ => ("PROVIDER_FAILED", "run 'aiwc provider list' and retry"),
    };
    CliError::new_with_hint(code, error.user_message(), hint)
        .with_details(serde_json::json!({ "providerCode": error.code() }))
}

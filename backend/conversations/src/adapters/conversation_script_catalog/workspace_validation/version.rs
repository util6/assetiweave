//! 门禁 3：版本向上迭代判定矩阵（#322）。
//!
//! 纯函数，不碰文件系统与数据库，因此判定矩阵的五个分支可以被逐条覆盖。

use asset_core::contracts::{AppError, AppResult};
use serde_json::json;
use std::path::Path;

use super::*;
use semver::Version;

/// 预检对某个候选包的版本判定。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdapterUpgradeDecision {
    /// 该适配器从未安装过：用户模式需要显式确认。
    Install,
    /// 有效内容与当前激活快照完全一致，且运行时受信任就绪。
    Unchanged,
    /// 候选版本高于已激活版本。
    Upgrade,
    /// 内容变了但版本号没动。
    VersionNotIncremented,
    /// 候选版本低于已激活版本。
    Downgrade,
}

impl AdapterUpgradeDecision {
    /// 该判定是否需要进入阶段 B 的落盘/入库动作。
    pub fn writes(&self) -> bool {
        matches!(self, Self::Install | Self::Upgrade)
    }

    pub fn status(&self) -> &'static str {
        match self {
            Self::Install => "installed",
            Self::Unchanged => "unchanged",
            Self::Upgrade => "upgraded",
            Self::VersionNotIncremented => "version_not_incremented",
            Self::Downgrade => "version_downgrade",
        }
    }
}

/// 判定矩阵本体。
///
/// | 场景 | 内容 | 版本 | 判定 |
/// | --- | --- | --- | --- |
/// | 全新适配器 | N/A | 无已激活版本 | [`AdapterUpgradeDecision::Install`] |
/// | 完全未变更 | 有效哈希一致 | `source == active` | [`AdapterUpgradeDecision::Unchanged`] |
/// | 有修改未升版本 | 哈希不同 | `source == active` | [`AdapterUpgradeDecision::VersionNotIncremented`] |
/// | 版本倒退 | 任意 | `source < active` | [`AdapterUpgradeDecision::Downgrade`] |
/// | 正常迭代 | 任意 | `source > active` | [`AdapterUpgradeDecision::Upgrade`] |
pub fn decide_adapter_upgrade(
    source_version: &Version,
    active_version: Option<&Version>,
    content_unchanged: bool,
) -> AdapterUpgradeDecision {
    let Some(active_version) = active_version else {
        return AdapterUpgradeDecision::Install;
    };
    match source_version.cmp(active_version) {
        std::cmp::Ordering::Less => AdapterUpgradeDecision::Downgrade,
        std::cmp::Ordering::Equal => {
            if content_unchanged {
                AdapterUpgradeDecision::Unchanged
            } else {
                AdapterUpgradeDecision::VersionNotIncremented
            }
        }
        std::cmp::Ordering::Greater => AdapterUpgradeDecision::Upgrade,
    }
}

/// 用户模式下待安装的全新适配器事实。
pub struct NewAdapterConfirmation<'a> {
    pub adapter_id: &'a str,
    pub package_id: &'a str,
    pub version: &'a str,
    pub source_dir: &'a Path,
}

/// 用户模式下的全新适配器必须显式确认；`--dry-run` 始终只做预览。
pub fn require_new_adapter_confirmation(
    dry_run: bool,
    yes: bool,
    candidate: &NewAdapterConfirmation<'_>,
) -> AppResult<()> {
    if dry_run || yes {
        return Ok(());
    }
    Err(confirmation_required(
        format!(
            "conversation adapter {} ({}) is not installed yet: installing a new conversation adapter requires --yes or --dry-run",
            candidate.package_id, candidate.adapter_id
        ),
        json!({
            "adapter_id": candidate.adapter_id,
            "package_id": candidate.package_id,
            "version": candidate.version,
            "source_dir": candidate.source_dir.to_string_lossy(),
            "hint": "run with --dry-run to preview the preflight, or pass --yes to install",
        }),
    ))
}

/// 内容变了但版本号没动：把结构化 Diff 一并带出，指引同步递增两份清单的 `version`。
pub fn version_not_incremented_error(
    adapter_id: &str,
    package_id: &str,
    version: &Version,
    diff: &PackageFileDiff,
) -> AppError {
    version_not_incremented(
        format!(
            "conversation adapter package {package_id} ({adapter_id}) changed {} file(s) but keeps version {version}; \
             increment `version` in both conversation-adapter-package.json and conversation-adapter.json. Changes: {}",
            diff.change_count(),
            diff.summary_lines()
        ),
        json!({
            "adapter_id": adapter_id,
            "package_id": package_id,
            "version": version.to_string(),
            "file_diff": diff,
        }),
    )
}

/// 版本倒退：候选版本低于当前已激活版本。
pub fn version_downgrade_error(
    adapter_id: &str,
    package_id: &str,
    source_version: &Version,
    active_version: &Version,
    diff: Option<&PackageFileDiff>,
) -> AppError {
    let details = json!({
        "adapter_id": adapter_id,
        "package_id": package_id,
        "version": source_version.to_string(),
        "activated_version": active_version.to_string(),
        "file_diff": diff,
    });
    version_downgrade(
        format!(
            "conversation adapter package {package_id} ({adapter_id}) version {source_version} is lower than the active version {active_version}; \
             downgrades are rejected, publish a version greater than {active_version}"
        ),
        details,
    )
}

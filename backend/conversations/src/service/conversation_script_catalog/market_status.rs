//! #339：市场读路径的四态判定与安装来源三态。
//!
//! 列表、刷新目录、检查更新三条读入口此前各自比较版本字符串，于是出现了
//! 「开发态已是最新却提示更新」和「版本号解析失败被当成有更新」两类误报。
//! 这里把它们收敛成**同一个**判定函数 [`decide_market_update`]：
//!
//! | 关系 | 判定 |
//! | --- | --- |
//! | `remote > local` | [`UpdateStatus::UpdateAvailable`] |
//! | `remote == local` | [`UpdateStatus::UpToDate`] |
//! | `remote < local` | [`UpdateStatus::AheadOfRemote`] |
//! | 远端不可读、仅有缓存 | [`UpdateStatus::Offline`] |
//!
//! 版本比较本身完全交给 `plugin_manager::UpdateStatus`（严格 SemVer，构建元数据
//! 不影响优先级）；本模块只负责「远端快照是否可用」「来源是哪一类」「本地工作区
//! 是否有待晋升内容」这三件读路径上的事，从而保证三个入口给出同一份答案。

use chrono::{DateTime, Utc};
use plugin_manager::{UpdateStatus, Version};

use crate::domain::{ConversationAdapterPackageOrigin, InstallSourceKind};

use super::types::{ConversationScriptCatalogItem, ConversationScriptCatalogSourceKind};

/// 远端目录在一次读操作里的可用性快照。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RemoteCatalog<'a> {
    /// 目录可读；`version` 是该包（兼容）可用的最新发布版本。
    Latest(&'a str),
    /// 目录不可读，只能沿用上次确认过的缓存；`cached_at` 是确认时间。
    CachedOffline(DateTime<Utc>),
    /// 没有可比较的远端版本：尚未发布、尚未检查，或该包只有本地来源。
    Unavailable,
}

/// 一次四态判定的输入。
#[derive(Debug, Clone, Copy)]
pub struct MarketUpdateInput<'a> {
    /// 该包的安装来源三态。
    pub install_source: InstallSourceKind,
    /// 已安装版本；未安装时为 `None`。
    pub installed_version: Option<&'a str>,
    /// 远端目录快照。
    pub remote: RemoteCatalog<'a>,
    /// 受管工作区候选是否有待晋升的内容变化（版本相同但内容不同）。
    ///
    /// 这是「需要用户动作」的独立信号，不参与四态版本判定。
    pub pending_local_change: bool,
}

/// 一次四态判定的结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MarketUpdate {
    /// 归一到 `plugin_manager` 的四态判定。
    pub status: UpdateStatus,
    /// 是否应当提供「更新」主操作。
    ///
    /// 只有 `UpdateAvailable` 才为真；工作区来源的待晋升内容另算，
    /// 因为那是「应用本地改动」，不是「从市场取新版」。
    pub update_available: bool,
    /// 本地版本严格领先远端（开发态典型情形）。
    pub ahead_of_remote: bool,
}

impl MarketUpdate {
    /// 归一后的状态字符串，取值与 `plugin_manager` 的 wire tag 完全一致。
    #[allow(dead_code)]
    pub fn state(&self) -> &'static str {
        match self.status {
            UpdateStatus::UpToDate => STATE_UP_TO_DATE,
            UpdateStatus::UpdateAvailable { .. } => STATE_UPDATE_AVAILABLE,
            UpdateStatus::AheadOfRemote { .. } => STATE_AHEAD_OF_REMOTE,
            UpdateStatus::Offline { .. } => STATE_OFFLINE,
        }
    }
}

/// 四态字符串：`UpToDate`。
#[allow(dead_code)]
pub const STATE_UP_TO_DATE: &str = "upToDate";
/// 四态字符串：`UpdateAvailable`。
#[allow(dead_code)]
pub const STATE_UPDATE_AVAILABLE: &str = "updateAvailable";
/// 四态字符串：`AheadOfRemote`。
#[allow(dead_code)]
pub const STATE_AHEAD_OF_REMOTE: &str = "aheadOfRemote";
/// 四态字符串：`Offline`。
#[allow(dead_code)]
pub const STATE_OFFLINE: &str = "offline";

/// 判定一个包在当前市场里的四态与来源。
///
/// 三个读入口（列表 / 刷新目录 / 检查更新）必须共用本函数，不允许再各自
/// compare 版本字符串。
pub fn decide_market_update(input: MarketUpdateInput<'_>) -> MarketUpdate {
    let MarketUpdateInput {
        install_source,
        installed_version,
        remote,
        pending_local_change,
    } = input;

    let status = match remote {
        // 远端不可读时只报告缓存年龄，绝不猜一个版本出来。
        RemoteCatalog::CachedOffline(cached_at) => UpdateStatus::offline(cached_at),
        RemoteCatalog::Unavailable => UpdateStatus::UpToDate,
        RemoteCatalog::Latest(remote_version) => installed_version
            .and_then(|local| evaluate_versions(local, remote_version))
            // 未安装或版本号不是严格 SemVer：没有证据表明存在更新。
            .unwrap_or(UpdateStatus::UpToDate),
    };

    // 工作区来源的未晋升内容需要用户动作；其余来源以市场为准，
    // 受管目录里残留的同 id 副本不得凭空造出更新。
    let pending_is_actionable = pending_local_change && install_source.promotes_from_workspace();

    MarketUpdate {
        update_available: matches!(status, UpdateStatus::UpdateAvailable { .. })
            || pending_is_actionable,
        ahead_of_remote: matches!(status, UpdateStatus::AheadOfRemote { .. }),
        status,
    }
}

fn evaluate_versions(local: &str, remote: &str) -> Option<UpdateStatus> {
    UpdateStatus::evaluate(local, remote).ok()
}

/// 安装来源三态：由安装记录（或目录条目的取包方式）推导，前端不再自行猜测。
pub fn install_source_for_package(
    origin: Option<ConversationAdapterPackageOrigin>,
    item: &ConversationScriptCatalogItem,
) -> InstallSourceKind {
    origin
        .map(InstallSourceKind::from_origin)
        .unwrap_or_else(|| install_source_for_catalog_item(item))
}

/// 尚未安装的目录条目：按「装下来会是什么来源」给出三态。
pub fn install_source_for_catalog_item(item: &ConversationScriptCatalogItem) -> InstallSourceKind {
    match item.source.kind {
        ConversationScriptCatalogSourceKind::LocalDirectory => InstallSourceKind::Developer,
        ConversationScriptCatalogSourceKind::Github
        | ConversationScriptCatalogSourceKind::ArtifactZip => InstallSourceKind::Registry,
    }
}

/// 远端版本字符串解析为 SemVer，供需要比较多个候选版本的调用方复用。
pub fn parse_remote_version(version: &str) -> Option<Version> {
    Version::parse(version.trim()).ok()
}

#[cfg(test)]
#[path = "market_status_tests.rs"]
mod tests;

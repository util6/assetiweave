//! 主库空间健康与紧实报告的读模型。
//!
//! 触发边界（红线）：本模型只描述"显式维护入口"的观测结果。
//! 严禁在 CLI 启动、常规状态读取或数据库迁移路径中隐式采集或执行空间紧实；
//! 唯一合法触发点是 [`crate::backend::application::AppService`] 的显式整理任务、
//! 备份流水线与显式 CLI 维护命令。

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// 主库（`app.db`）空间健康指标。
///
/// 通过 `PRAGMA page_size / page_count / freelist_count / auto_vacuum / journal_mode`
/// 采集，`database_bytes` 取主库文件（含 WAL 折叠后的落盘体积）的实际字节数。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct DatabaseSpaceHealth {
    pub page_size: i64,
    pub page_count: i64,
    pub freelist_count: i64,
    /// `freelist_count / page_count`，`page_count == 0` 时为 `0.0`。
    pub freelist_ratio: f64,
    pub database_bytes: i64,
    /// `PRAGMA auto_vacuum` 原始模式值：`0` NONE、`1` FULL、`2` INCREMENTAL。
    pub auto_vacuum_mode: i64,
    pub journal_mode: String,
}

impl DatabaseSpaceHealth {
    /// 由原始 `PRAGMA` 结果构造健康指标，并统一推导空洞率。
    pub fn from_pragmas(
        page_size: i64,
        page_count: i64,
        freelist_count: i64,
        database_bytes: i64,
        auto_vacuum_mode: i64,
        journal_mode: impl Into<String>,
    ) -> Self {
        Self {
            page_size,
            page_count,
            freelist_count,
            freelist_ratio: freelist_ratio(freelist_count, page_count),
            database_bytes,
            auto_vacuum_mode,
            journal_mode: journal_mode.into(),
        }
    }
}

/// 空洞页占全库页数的比例；空库（`page_count == 0`）视为无空洞。
pub fn freelist_ratio(freelist_count: i64, page_count: i64) -> f64 {
    if page_count <= 0 {
        return 0.0;
    }
    freelist_count.max(0) as f64 / page_count as f64
}

/// 本次整理实际使用的回收方式。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum DatabaseSpaceVacuumMode {
    /// 首次引导：`auto_vacuum = INCREMENTAL` + 唯一一次全量 `VACUUM`。
    Full,
    /// 已是 INCREMENTAL 模式，使用分步 `PRAGMA incremental_vacuum(N)` 渐进回收。
    Incremental,
    /// 无空洞或环境受限（磁盘不足 / 持续 BUSY），本次未做任何重建。
    Skipped,
}

/// 一次显式空间整理的结果报告。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct DatabaseSpaceReclaimReport {
    pub mode_before: i64,
    pub mode_after: i64,
    pub pages_before: i64,
    pub pages_after: i64,
    pub freelist_before: i64,
    pub freelist_after: i64,
    pub bytes_before: i64,
    pub bytes_after: i64,
    pub vacuum_mode: DatabaseSpaceVacuumMode,
    /// 环境受限导致未能完成预期整理时为 `true`，与 `degraded_reason` 成对出现。
    pub degraded: bool,
    pub degraded_reason: Option<String>,
    pub duration_ms: u64,
}

#[cfg(test)]
#[path = "database_space_tests.rs"]
mod tests;

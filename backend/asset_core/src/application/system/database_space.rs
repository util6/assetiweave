//! 主库空间整理的显式维护入口。
//!
//! # 触发边界（红线）
//!
//! 空间紧实是**用户/运维显式发起**的维护动作，只允许经由本模块的两个方法触发：
//! [`AppService::database_space_health`]（只读观测）与
//! [`AppService::start_database_space_reclaim_task`]（受控整理任务）。
//!
//! 严禁把任一方法挂到 CLI 启动、`AppService` 构造、数据库迁移或任何高频读路径上：
//! 全量 `VACUUM` 会复制整库，属于典型的秒级以上长任务。

use crate::backend::application::prelude::*;
use crate::backend::application::{AppError, AppResult};
use crate::backend::domain::system::database_space::{
    DatabaseSpaceHealth, DatabaseSpaceReclaimReport,
};
use crate::backend::infrastructure::sqlite_space::{
    read_database_space_health, reclaim_database_space, DatabaseSpaceReclaimOptions,
};

impl AppService {
    /// 采集主库空间健康指标（只读，不做任何紧实动作）。
    ///
    /// 该调用会打开一次独立连接读取 `PRAGMA`，属于诊断口径而非热读路径：
    /// 界面应在用户显式查看存储诊断时调用，不要在每次状态轮询里调用。
    pub async fn database_space_health(&self) -> AppResult<DatabaseSpaceHealth> {
        let db_path = self.db_path.clone();
        tokio::task::spawn_blocking(move || read_database_space_health(&db_path))
            .await
            .map_err(|error| AppError::external(format!("database space probe failed: {error}")))?
            .map_err(AppError::from)
    }

    /// 显式同步执行一次空间紧实（CLI 一次性维护进程使用）。
    ///
    /// 一次性 CLI 进程没有可等待的任务运行时，因此这里直接在当前调用栈执行；
    /// 它同样只允许被显式维护命令触发，绝不进入启动或热读路径。
    pub async fn reclaim_database_space_now(&self) -> AppResult<DatabaseSpaceReclaimReport> {
        let db_path = self.db_path.clone();
        reclaim_database_space(&db_path, &DatabaseSpaceReclaimOptions::default())
            .await
            .map_err(AppError::from)
    }

    /// 显式触发一次受控的数据库空间整理（后台流水线，ADR-0017）。
    ///
    /// 整理策略：空闲页为零时直接 `skipped`；`auto_vacuum` 尚未是 `INCREMENTAL`
    /// 时做唯一一次全量 `VACUUM` 引导；此后每次只做有界的渐进回收。
    /// 磁盘不足或写锁持续占用会以 `degraded = true` 返回而不是让任务失败。
    pub fn start_database_space_reclaim_task(
        &self,
    ) -> AppResult<crate::backend::infrastructure::tasks::TaskHandle<DatabaseSpaceReclaimReport>>
    {
        use crate::backend::infrastructure::tasks;

        let pipeline = tasks::PipelineDescriptor::builder()
            .stage(tasks::stages::PREPARE, "采集空闲页与磁盘水位")
            .stage(tasks::stages::VACUUM, "执行受控空间紧实")
            .stage(tasks::stages::VERIFY, "复核空间健康指标")
            .build();
        let spec = tasks::TaskSpec::new(
            tasks::TaskKind::DatabaseSpaceReclaim,
            Some(format!("database-space:{}", self.tenant_id())),
        )
        .with_pipeline(pipeline)
        .with_title("整理数据库空间");

        let service = self.clone();
        self.spawn_pipeline_task(spec, move |cx| async move {
            let db_path = service.db_path.clone();
            let before = {
                let mut stage = cx.enter_stage(tasks::stages::PREPARE);
                let probe_path = db_path.clone();
                let health =
                    tokio::task::spawn_blocking(move || read_database_space_health(&probe_path))
                        .await
                        .map_err(|error| {
                            crate::backend::infrastructure::error::InfraError::external(
                                error.to_string(),
                            )
                        })??;
                stage.record_metric(
                    "freelist_count",
                    u64::try_from(health.freelist_count).unwrap_or(0),
                );
                stage.record_metric("page_count", u64::try_from(health.page_count).unwrap_or(0));
                stage.progress(
                    0,
                    None,
                    Some(format!("空闲页 {} 页", health.freelist_count)),
                );
                health
            };

            let reclaim_path = db_path.clone();
            let report =
                reclaim_database_space(&reclaim_path, &DatabaseSpaceReclaimOptions::default())
                    .await?;

            {
                let mut stage = cx.enter_stage(tasks::stages::VACUUM);
                stage.record_metric(
                    "freelist_before",
                    u64::try_from(report.freelist_before).unwrap_or(0),
                );
                stage.record_metric(
                    "freelist_after",
                    u64::try_from(report.freelist_after).unwrap_or(0),
                );
                stage.record_metric(
                    "reclaimed_bytes",
                    u64::try_from((before.database_bytes - report.bytes_after).max(0)).unwrap_or(0),
                );
                stage.progress(1, Some(1), Some(vacuum_mode_label(&report)));
            }
            {
                let mut stage = cx.enter_stage(tasks::stages::VERIFY);
                let verify_path = db_path.clone();
                let after =
                    tokio::task::spawn_blocking(move || read_database_space_health(&verify_path))
                        .await
                        .map_err(|error| {
                            crate::backend::infrastructure::error::InfraError::external(
                                error.to_string(),
                            )
                        })??;
                stage.record_metric(
                    "freelist_ratio_ppm",
                    u64::try_from((after.freelist_ratio * 1_000_000.0).round() as i64).unwrap_or(0),
                );
                stage.progress(
                    1,
                    Some(1),
                    Some(format!("空洞率 {:.2}%", after.freelist_ratio * 100.0)),
                );
            }

            let summary = vacuum_mode_label(&report);
            Ok(tasks::TaskOutput::with_summary(report, summary))
        })
    }
}

/// 人类可读的整理结论，同时用于进度文案与任务摘要。
fn vacuum_mode_label(report: &DatabaseSpaceReclaimReport) -> String {
    use crate::backend::domain::system::database_space::DatabaseSpaceVacuumMode;

    let freed = (report.bytes_before - report.bytes_after).max(0);
    match report.vacuum_mode {
        DatabaseSpaceVacuumMode::Skipped => report
            .degraded_reason
            .clone()
            .unwrap_or_else(|| format!("无空闲页可回收，库体积保持 {} 字节", report.bytes_before)),
        DatabaseSpaceVacuumMode::Full => format!("已完成整库紧实，回收 {freed} 字节"),
        DatabaseSpaceVacuumMode::Incremental => {
            format!("已渐进回收 {freed} 字节空闲页")
        }
    }
}

#[cfg(test)]
#[path = "database_space_tests.rs"]
mod tests;

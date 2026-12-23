//! 会话搜索索引的磁盘维护收口（启动期回收与三口径指标持久化）。
//!
//! 这里只放**维护侧**的编排：代际/漂移目录回收、归属标记刷新、磁盘指标度量与落库。
//! 搜索与重建主流程留在 `conversation_search`，避免那个文件同时承担两类变更原因。

use std::path::{Path, PathBuf};

use chrono::Utc;
use serde_json::json;
use sqlx::SqlitePool;

use crate::search::engine::cleanup_old_generations;
use crate::search::engine::cleanup_orphan_temporary_generations;
use crate::search::engine::conversation_search_index_base;
use crate::search::engine::conversation_search_index_root;
use crate::search::engine::index_root_owner_directory;
use crate::search::engine::migrate_legacy_default_search_index_dir_if_needed;
use crate::search::engine::reclaim_orphan_index_roots;
use crate::search::engine::storage::{measure_index_disk_usage, IndexDiskUsage};
use crate::search::engine::write_index_owner_marker;
use crate::search::engine::GenerationCleanupReport;
use crate::search::engine::IndexRootReclaimReport;

/// 以当前时间为基准、在后台线程里收敛代际。
pub(super) async fn cleanup_generations_async(
    root: PathBuf,
    active_generation: String,
) -> GenerationCleanupReport {
    tokio::task::spawn_blocking(move || cleanup_old_generations(&root, &active_generation))
        .await
        .unwrap_or_default()
}

/// 度量并持久化单个租户索引根目录的三口径磁盘指标（best-effort）。
///
/// # 为什么只能在这些地方调用
///
/// 度量需要遍历该租户的索引根目录，属于有界但非零成本的磁盘 I/O。本函数只服务于
/// 索引重建、增量推进与显式维护收口；状态读取接口
/// （`AppService::get_conversation_search_index_status`）
/// 必须只读持久化投影，严禁接上实时扫描，否则每次查状态都会拖慢 UI。
///
/// 度量或落库失败只告警，绝不让已经发布的索引代际因诊断信息失败而回滚。
pub(super) async fn persist_index_disk_metrics(
    pool: &SqlitePool,
    db_path: &Path,
    active_generation: Option<String>,
) -> Option<IndexDiskUsage> {
    let root = conversation_search_index_root(db_path);
    let usage = match tokio::task::spawn_blocking(move || {
        measure_index_disk_usage(&root, active_generation.as_deref(), None)
    })
    .await
    {
        Ok(Ok(usage)) => usage,
        Ok(Err(error)) => {
            tracing::warn!(
                error = %error,
                "cannot measure conversation search index disk usage"
            );
            return None;
        }
        Err(error) => {
            tracing::warn!(
                error = %error,
                "conversation search index disk usage measurement aborted"
            );
            return None;
        }
    };
    if let Err(error) =
        crate::search::state_repo::update_conversation_search_index_disk_metrics_sqlx(
            pool,
            usage.active_size_bytes,
            usage.total_disk_bytes,
            usage.orphan_generation_count,
        )
        .await
    {
        tracing::warn!(
            error = %error,
            "cannot persist conversation search index disk usage"
        );
    }
    Some(usage)
}

pub(super) fn report_generation_cleanup(stage: &str, report: &GenerationCleanupReport) {
    if !report.removed_anything() {
        return;
    }
    tracing::info!(
        stage,
        removed_generations = report.removed_generations,
        removed_bytes = report.removed_bytes,
        protected_temporaries = report.protected_temporary_generations,
        retained_previous = report.retained_previous.as_deref().unwrap_or(""),
        "conversation search index generations reclaimed"
    );
}

pub(super) fn report_index_root_reclaim(report: &IndexRootReclaimReport) {
    if !report.removed_anything() {
        return;
    }
    tracing::info!(
        removed_roots = report.removed_roots.len(),
        removed_bytes = report.removed_bytes,
        retained_roots = report.retained_roots,
        "drifted conversation search index roots reclaimed"
    );
}

/// 刷新哈希索引根目录的归属标记。
///
/// 标记只服务于后续漂移巡检，写入失败绝不能让索引重建失败。
pub(super) fn refresh_index_owner_marker(db_path: &Path) {
    let owner_dir = index_root_owner_directory(db_path);
    if let Err(error) = write_index_owner_marker(&owner_dir, db_path, Utc::now()) {
        tracing::warn!(
            error = %error,
            owner_dir = %owner_dir.display(),
            "cannot write conversation search index owner marker"
        );
    }
}

use crate::service::service::ConversationsService;

impl ConversationsService {
    /// 启动期收口：刷新归属标记，并回收孤儿代际与漂移索引根目录。
    ///
    /// # 为什么是影子任务而不是裸后台线程
    ///
    /// 升级后首次启动可能要删除数十 GiB 的历史遗留孤儿代，属于典型的长耗时磁盘
    /// I/O。按 ADR-0017 它必须由任务运行时纳管（`Shadow` 准入：后台静默执行、
    /// 对 UI 隐形），而不是裸 `tokio::spawn`；同时它是**发起即返回**的，不会把
    /// 启动关键路径拖到秒级以上。
    pub(super) async fn schedule_index_storage_reclaim(&self, active_generation: Option<String>) {
        use asset_core::tasks;

        let pipeline = tasks::PipelineDescriptor::builder()
            .stage(tasks::stages::PREPARE, "刷新归属标记并巡检索引根目录")
            .stage(tasks::stages::PRUNE, "回收孤儿代际并刷新磁盘指标")
            .build();
        let spec = tasks::TaskSpec::new(
            tasks::TaskKind::SearchIndexReclaim,
            Some("search-index-reclaim".to_string()),
        )
        .with_pipeline(pipeline)
        .with_admission(tasks::TaskAdmission::Shadow)
        .with_title("回收搜索索引空间");

        let db_path = self.kernel.db_path().to_path_buf();
        let pool = self.kernel.pool().clone();
        let result = self
            .kernel
            .execute_task(spec, move |cx| async move {
                let generation_for_cleanup = active_generation.clone();
                let reclaim_path = db_path.clone();
                let (roots, generations) = {
                    let _stage = cx.enter_stage(tasks::stages::PREPARE);
                    tokio::task::spawn_blocking(move || {
                        let _ = migrate_legacy_default_search_index_dir_if_needed(&reclaim_path);
                        refresh_index_owner_marker(&reclaim_path);
                        let base = conversation_search_index_base(&reclaim_path);
                        let roots = reclaim_orphan_index_roots(&base, &reclaim_path);
                        let index_root = conversation_search_index_root(&reclaim_path);
                        let generations = match generation_for_cleanup.as_deref() {
                            Some(active) => cleanup_old_generations(&index_root, active),
                            None => cleanup_orphan_temporary_generations(
                                &index_root,
                                None,
                                std::time::SystemTime::now(),
                            ),
                        };
                        (roots, generations)
                    })
                    .await
                    .map_err(|error| {
                        asset_core::contracts::infra_error::InfraError::external(error.to_string())
                    })?
                };

                report_index_root_reclaim(&roots);
                report_generation_cleanup("startup", &generations);

                // 清理完孤儿代之后再度量：投影记录清理后的稳态，而不是清理前的遗留。
                let usage = persist_index_disk_metrics(&pool, &db_path, active_generation).await;

                let summary = reclaim_summary(&roots, &generations, usage.as_ref());
                {
                    let mut stage = cx.enter_stage(tasks::stages::PRUNE);
                    stage.record_metric(
                        "removed_roots",
                        u64::try_from(roots.removed_roots.len()).unwrap_or(0),
                    );
                    stage.record_metric(
                        "removed_generations",
                        u64::try_from(generations.removed_generations).unwrap_or(0),
                    );
                    stage.progress(1, Some(1), Some(summary.clone()));
                }
                Ok(tasks::TaskOutput::with_summary(
                    json!({
                        "removed_roots": roots.removed_roots,
                        "removed_generations": generations.removed_generations,
                        "removed_bytes": roots
                            .removed_bytes
                            .saturating_add(generations.removed_bytes),
                        "total_disk_bytes": usage.as_ref().map(|usage| usage.total_disk_bytes),
                        "orphan_generation_count": usage
                            .as_ref()
                            .map(|usage| usage.orphan_generation_count),
                    }),
                    summary.clone(),
                ))
            })
            .await;

        if let Err(error) = result {
            tracing::warn!(
                error = %error,
                "cannot schedule conversation search index storage reclaim"
            );
        }
    }
}

/// 面向任务摘要的一句话结论。
fn reclaim_summary(
    roots: &IndexRootReclaimReport,
    generations: &GenerationCleanupReport,
    usage: Option<&IndexDiskUsage>,
) -> String {
    let removed_bytes = roots
        .removed_bytes
        .saturating_add(generations.removed_bytes);
    let removed_count = roots.removed_roots.len() + generations.removed_generations;
    if removed_count == 0 {
        return match usage {
            Some(usage) => format!("索引无需回收，磁盘实占 {} 字节", usage.total_disk_bytes),
            None => "索引无需回收".to_string(),
        };
    }
    format!("已回收 {removed_count} 个索引目录，释放 {removed_bytes} 字节")
}

//! Application orchestration and ADR-0017 managed pipeline for cross-device
//! conflict-free `ATTACH DATABASE` conversation merges (#493).

use crate::params::ConversationDatabaseMergeParams;
use asset_core::contracts::{AppError, AppResult};

use crate::service::ConversationsService;
use std::path::PathBuf;
use std::time::Instant;

use serde::{Deserialize, Serialize};

use crate::maintenance::merge_repo::merge_conversation_database_sqlx;
use crate::maintenance::merge_repo::ConversationDatabaseMergeStoreReport;
use crate::maintenance::merge_repo::ConversationMergeFamilyCounts;
use asset_core::contracts::infra_error::InfraError;
use asset_core::tasks::{
    self, PipelineDescriptor, TaskAdmission, TaskHandle, TaskKind, TaskOutput, TaskSpec, TaskState,
};

pub const CONVERSATION_MERGE_SCHEMA_VERSION: u32 = 1;

/// Lightweight summary returned by preview, direct merge, and ADR-0017 task snapshots.
/// Never embeds large session ID lists so `TaskSnapshot::result` stays compact.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConversationDatabaseMergeReport {
    pub schema_version: u32,
    pub dry_run: bool,
    pub confirmed: bool,
    pub peer_db_path: String,
    pub conversations: ConversationMergeFamilyCounts,
    pub web_records: ConversationMergeFamilyCounts,
    pub changed_sessions_count: usize,
    pub state_revision_bumped: bool,
    pub search_source_revision: Option<i64>,
    pub index_status: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub index_warning: Option<String>,
    pub merge_duration_ms: u64,
    pub index_duration_ms: u64,
}

impl ConversationDatabaseMergeReport {
    fn from_store(
        store: ConversationDatabaseMergeStoreReport,
        confirmed: bool,
        index_status: String,
        index_warning: Option<String>,
        index_duration_ms: u64,
    ) -> Self {
        Self {
            schema_version: CONVERSATION_MERGE_SCHEMA_VERSION,
            dry_run: store.dry_run,
            confirmed,
            peer_db_path: store.peer_db_path,
            conversations: store.conversations,
            web_records: store.web_records,
            changed_sessions_count: store.changed_session_ids.len(),
            state_revision_bumped: store.state_revision_bumped,
            search_source_revision: store.search_source_revision,
            index_status,
            index_warning,
            merge_duration_ms: store.merge_duration_ms,
            index_duration_ms,
        }
    }

    pub fn summary_label(&self) -> String {
        let conv_changed =
            self.conversations.sessions_inserted + self.conversations.sessions_replaced;
        let web_changed = self.web_records.sessions_inserted + self.web_records.sessions_replaced;
        if self.dry_run {
            format!(
                "预览完成：会话待变更 {}（新增 {} / 覆盖 {}），网页记录待变更 {}（新增 {} / 覆盖 {}）",
                conv_changed,
                self.conversations.sessions_inserted,
                self.conversations.sessions_replaced,
                web_changed,
                self.web_records.sessions_inserted,
                self.web_records.sessions_replaced
            )
        } else {
            format!(
                "合并完成：会话变更 {}（新增 {} / 覆盖 {}），网页记录变更 {}（新增 {} / 覆盖 {}），索引 {}",
                conv_changed,
                self.conversations.sessions_inserted,
                self.conversations.sessions_replaced,
                web_changed,
                self.web_records.sessions_inserted,
                self.web_records.sessions_replaced,
                self.index_status
            )
        }
    }
}

fn validate_peer_param(raw: &str) -> AppResult<PathBuf> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(AppError::Validation(
            "peer database path must not be empty".to_string(),
        ));
    }
    Ok(PathBuf::from(trimmed))
}

fn to_infra_error(err: AppError) -> InfraError {
    match err {
        AppError::Validation(msg) => InfraError::Validation(msg),
        AppError::NotFound(msg) => InfraError::NotFound(msg),
        AppError::Conflict(msg) => InfraError::Conflict(msg),
        AppError::Cancelled(msg) => InfraError::Cancelled(msg),
        other => InfraError::external(other.to_string()),
    }
}

async fn advance_post_merge_index(
    service: &ConversationsService,
    store_report: &ConversationDatabaseMergeStoreReport,
) -> (String, Option<String>, u64) {
    if store_report.changed_session_ids.is_empty() {
        return ("noop".to_string(), None, 0);
    }
    service.kernel.notify_domain_events();
    if service.kernel.has_event_dispatcher() {
        return ("event_dispatched".to_string(), None, 0);
    }
    let started = Instant::now();
    let write_pool = match service.kernel.write_pool() {
        Ok(pool) => pool,
        Err(err) => {
            return (
                "stale_error".to_string(),
                Some(err.to_string()),
                u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
            );
        }
    };
    let consumer_offset = store_report
        .outbox_seq
        .map(|seq| ("search.index_advance", seq));
    match crate::search::index_service::advance_conversation_search_index_with_pools(
        service.kernel.read_pool(),
        write_pool,
        service.kernel.db_path(),
        &store_report.changed_session_ids,
        consumer_offset,
    )
    .await
    {
        Ok(()) => (
            "ready".to_string(),
            None,
            u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
        ),
        Err(AppError::Conflict(msg)) => (
            "stale_pending".to_string(),
            Some(msg),
            u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
        ),
        Err(err) => (
            "stale_error".to_string(),
            Some(err.to_string()),
            u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
        ),
    }
}

fn record_family_metrics(
    stage: &mut tasks::StageGuard,
    prefix: &str,
    counts: &ConversationMergeFamilyCounts,
) {
    stage.record_metric(
        format!("{prefix}_sessions_inserted"),
        u64::try_from(counts.sessions_inserted).unwrap_or(0),
    );
    stage.record_metric(
        format!("{prefix}_sessions_replaced"),
        u64::try_from(counts.sessions_replaced).unwrap_or(0),
    );
    stage.record_metric(
        format!("{prefix}_turns_written"),
        u64::try_from(counts.turns_written).unwrap_or(0),
    );
    stage.record_metric(
        format!("{prefix}_part_index_written"),
        u64::try_from(counts.part_index_written).unwrap_or(0),
    );
    stage.record_metric(
        format!("{prefix}_translations_changed"),
        u64::try_from(counts.translations_inserted + counts.translations_updated).unwrap_or(0),
    );
}

impl ConversationsService {
    /// Read-only preview of a cross-device local database merge (zero writes).
    pub async fn preview_conversation_database_merge(
        &self,
        peer_db_path: impl Into<PathBuf>,
    ) -> AppResult<ConversationDatabaseMergeReport> {
        let peer_path = peer_db_path.into();
        let store_report = merge_conversation_database_sqlx(
            self.kernel.db(),
            self.kernel.db_path(),
            &peer_path,
            true,
        )
        .await?;
        Ok(ConversationDatabaseMergeReport::from_store(
            store_report,
            false,
            "dry_run".to_string(),
            None,
            0,
        ))
    }

    /// Directly execute a merge preview or apply (`dry_run` defaults on unless `yes && !dry_run`).
    pub async fn merge_conversation_database(
        &self,
        params: ConversationDatabaseMergeParams,
    ) -> AppResult<ConversationDatabaseMergeReport> {
        let peer_path = validate_peer_param(&params.peer_db_path)?;
        let effective_dry_run = params.dry_run || !params.yes;
        if effective_dry_run {
            let store_report = merge_conversation_database_sqlx(
                self.kernel.db(),
                self.kernel.db_path(),
                &peer_path,
                true,
            )
            .await?;
            return Ok(ConversationDatabaseMergeReport::from_store(
                store_report,
                params.yes,
                "dry_run".to_string(),
                None,
                0,
            ));
        }
        let store_report = {
            let _import_guard = self.conversations.import_gate().lock().await;
            merge_conversation_database_sqlx(
                self.kernel.db(),
                self.kernel.db_path(),
                &peer_path,
                false,
            )
            .await?
        };
        let (index_status, index_warning, index_duration_ms) =
            advance_post_merge_index(self, &store_report).await;
        Ok(ConversationDatabaseMergeReport::from_store(
            store_report,
            true,
            index_status,
            index_warning,
            index_duration_ms,
        ))
    }

    /// Start an ADR-0017 managed 3-stage pipeline for cross-device local database merge.
    pub fn start_conversation_database_merge_task(
        &self,
        params: ConversationDatabaseMergeParams,
    ) -> AppResult<TaskHandle<ConversationDatabaseMergeReport>> {
        let peer_path = validate_peer_param(&params.peer_db_path)?;
        let effective_dry_run = params.dry_run || !params.yes;

        let pipeline = PipelineDescriptor::builder()
            .stage(
                tasks::stages::CONVERSATION_MERGE_PREFLIGHT,
                "校验对端库并预览合并差异",
            )
            .stage(
                tasks::stages::CONVERSATION_MERGE_APPLY,
                "执行单事务无冲突合并",
            )
            .stage(
                tasks::stages::CONVERSATION_MERGE_INDEX,
                "推进状态修订与增量检索索引",
            )
            .build();
        let spec = TaskSpec::new(
            TaskKind::ConversationDataMaintenance,
            Some("conversation-merge".to_string()),
        )
        .with_admission(TaskAdmission::Managed)
        .with_category("conversation/merge")
        .with_title("合并本地会话数据库")
        .with_pipeline(pipeline);

        let service = self.clone();
        self.kernel
            .spawn_pipeline_task(spec, move |cx| async move {
                let preview = {
                    let mut stage = cx.enter_stage(tasks::stages::CONVERSATION_MERGE_PREFLIGHT);
                    let report = merge_conversation_database_sqlx(
                        service.kernel.db(),
                        service.kernel.db_path(),
                        &peer_path,
                        true,
                    )
                    .await
                    .map_err(|err| to_infra_error(AppError::from(err)))?;
                    record_family_metrics(&mut stage, "preview_conv", &report.conversations);
                    record_family_metrics(&mut stage, "preview_web", &report.web_records);
                    stage.progress(1, Some(1), Some("对端库校验与差异预览完成".to_string()));
                    report
                };

                if effective_dry_run {
                    {
                        let mut stage = cx.enter_stage(tasks::stages::CONVERSATION_MERGE_APPLY);
                        stage.skip("dry_run", "dry-run preview; merge apply skipped");
                    }
                    {
                        let mut stage = cx.enter_stage(tasks::stages::CONVERSATION_MERGE_INDEX);
                        stage.skip("dry_run", "dry-run preview; index advance skipped");
                    }
                    let report = ConversationDatabaseMergeReport::from_store(
                        preview,
                        params.yes,
                        "dry_run".to_string(),
                        None,
                        0,
                    );
                    let summary = report.summary_label();
                    return Ok(TaskOutput::with_summary(report, summary));
                }

                if cx.cancellation().is_cancelled() {
                    return Err(InfraError::Cancelled(
                        "conversation database merge cancelled before apply".to_string(),
                    ));
                }

                let store_report = {
                    let mut stage = cx.enter_stage(tasks::stages::CONVERSATION_MERGE_APPLY);
                    let report = {
                        let _import_guard = service.conversations.import_gate().lock().await;
                        merge_conversation_database_sqlx(
                            service.kernel.db(),
                            service.kernel.db_path(),
                            &peer_path,
                            false,
                        )
                        .await
                        .map_err(|err| to_infra_error(AppError::from(err)))?
                    };
                    record_family_metrics(&mut stage, "conv", &report.conversations);
                    record_family_metrics(&mut stage, "web", &report.web_records);
                    stage.progress(
                        1,
                        Some(1),
                        Some(format!("单事务合并完成（{} ms）", report.merge_duration_ms)),
                    );
                    report
                };

                let (index_status, index_warning, index_duration_ms) = {
                    let mut stage = cx.enter_stage(tasks::stages::CONVERSATION_MERGE_INDEX);
                    let (status, warning, duration_ms) =
                        advance_post_merge_index(&service, &store_report).await;
                    stage.record_metric(
                        "changed_sessions",
                        u64::try_from(store_report.changed_session_ids.len()).unwrap_or(0),
                    );
                    stage.record_metric("index_duration_ms", duration_ms);
                    stage.progress(1, Some(1), Some(format!("索引状态：{status}")));
                    (status, warning, duration_ms)
                };

                let report = ConversationDatabaseMergeReport::from_store(
                    store_report,
                    true,
                    index_status,
                    index_warning,
                    index_duration_ms,
                );
                let summary = report.summary_label();
                Ok(TaskOutput::with_summary(report, summary))
            })
            .map_err(AppError::from)
    }

    /// Wait for a merge pipeline task handle to finish and decode its summary report.
    pub async fn wait_conversation_database_merge_task(
        &self,
        handle: &TaskHandle<ConversationDatabaseMergeReport>,
    ) -> AppResult<ConversationDatabaseMergeReport> {
        let snapshot = handle
            .wait_until_finished(self.kernel.task_runtime())
            .await
            .ok_or_else(|| {
                AppError::external("conversation merge task terminated without snapshot")
            })?;
        match snapshot.state {
            TaskState::Succeeded => {
                let result = snapshot.result.ok_or_else(|| {
                    AppError::external("conversation merge task succeeded without result payload")
                })?;
                serde_json::from_value(result).map_err(|err| {
                    AppError::external(format!("failed to decode conversation merge result: {err}"))
                })
            }
            TaskState::Canceled => Err(AppError::Cancelled(
                "conversation database merge was cancelled".to_string(),
            )),
            _ => {
                if let Some(error) = snapshot.error {
                    let message = error.message;
                    match error.code.as_str() {
                        "validation_error" => Err(AppError::Validation(message)),
                        "not_found" => Err(AppError::NotFound(message)),
                        "conflict" => Err(AppError::Conflict(message)),
                        "cancelled" => Err(AppError::Cancelled(message)),
                        _ => Err(AppError::external(message)),
                    }
                } else {
                    Err(AppError::external(
                        "conversation database merge failed without error details",
                    ))
                }
            }
        }
    }
}

#[cfg(test)]
#[path = "conversation_merge_tests.rs"]
mod tests;

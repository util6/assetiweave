//! 本地存量会话的 legacy 重投影（#204 收尾半步）。
//!
//! 从 `conversation_sync_pipeline.rs` 拆出（#422 触达该文件时已贴近 1000 行硬上限）：
//! 全量同步收尾会把本租户的存量会话按当前解析契约重新投影，失败只会累积进报告，
//! 不影响主同步结果；取消检查点在每批（64 条）之间。

use crate::adapters::conversation_adapters::conversation_storage_error;
use crate::service::ConversationsService;
use crate::sync::conversation_sync_support::ensure_conversation_sync_not_cancelled;
use asset_core::contracts::{AppError, AppResult};

impl ConversationsService {
    pub async fn reproject_legacy_stored_sessions(
        &self,
        source_id: Option<&str>,
        adapter_id: Option<&str>,
        exclude_session_ids: &std::collections::BTreeSet<String>,
        cancellation: Option<&tokio_util::sync::CancellationToken>,
    ) -> AppResult<crate::maintenance::reproject::LegacyReprojectionReport> {
        self.reproject_legacy_stored_sessions_with_progress(
            source_id,
            adapter_id,
            exclude_session_ids,
            cancellation,
            &mut |_, _, _| {},
        )
        .await
    }

    pub async fn reproject_legacy_stored_sessions_with_progress(
        &self,
        source_id: Option<&str>,
        adapter_id: Option<&str>,
        exclude_session_ids: &std::collections::BTreeSet<String>,
        cancellation: Option<&tokio_util::sync::CancellationToken>,
        on_progress: &mut (dyn FnMut(usize, usize, Option<String>) + Send),
    ) -> AppResult<crate::maintenance::reproject::LegacyReprojectionReport> {
        ensure_conversation_sync_not_cancelled(cancellation)?;
        let origins = crate::maintenance::reproject::load_sessions_for_reprojection_sqlx(
            self.kernel.pool(),
            source_id,
            adapter_id,
            exclude_session_ids,
        )
        .await
        .map_err(conversation_storage_error)?;
        if origins.is_empty() {
            return Ok(crate::maintenance::reproject::LegacyReprojectionReport::default());
        }

        let mut total_report = crate::maintenance::reproject::LegacyReprojectionReport::default();
        const REPROJECT_BATCH_SIZE: usize = 64;
        let total_sessions = origins.len();

        for chunk in origins.chunks(REPROJECT_BATCH_SIZE) {
            ensure_conversation_sync_not_cancelled(cancellation)?;
            let batch_payloads: Vec<crate::maintenance::reproject::ReprojectStoredSessionPayload> =
                chunk.iter().map(|o| o.payload.clone()).collect();
            let cleaning_dir = self
                .kernel
                .config()
                .conversation_adapter_dir()
                .join(crate::adapters::runner::CLEANING_RUNTIME_DIR_NAME);
            crate::adapters::runner::embedded_js::cleaning_runtime::ensure_cleaning_runtime_scripts_at(
                &cleaning_dir,
            )
            .map_err(|err| AppError::External(err.to_string()))?;
            let reprojected = crate::adapters::runner::embedded_js::run_embedded_reproject_at(
                &batch_payloads,
                Some(cleaning_dir),
                cancellation,
            )
            .await
            .map_err(|err| AppError::External(err.to_string()))?;
            let report = crate::maintenance::reproject::apply_reprojected_sessions_sqlx(
                self.kernel.pool(),
                chunk,
                &reprojected,
            )
            .await
            .map_err(conversation_storage_error)?;
            total_report.scanned_sessions += report.scanned_sessions;
            total_report.updated_sessions += report.updated_sessions;
            total_report.skipped_unchanged_sessions += report.skipped_unchanged_sessions;
            total_report.failed_sessions += report.failed_sessions;
            on_progress(
                total_report.scanned_sessions,
                total_sessions,
                Some(format!(
                    "离线重投影 {}/{}（更新 {} / 跳过 {} / 失败 {}）",
                    total_report.scanned_sessions,
                    total_sessions,
                    total_report.updated_sessions,
                    total_report.skipped_unchanged_sessions,
                    total_report.failed_sessions
                )),
            );
        }

        Ok(total_report)
    }
}

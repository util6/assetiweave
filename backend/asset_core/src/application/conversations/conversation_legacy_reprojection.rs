//! 本地存量会话的 legacy 重投影（#204 收尾半步）。
//!
//! 从 `conversation_sync_pipeline.rs` 拆出（#422 触达该文件时已贴近 1000 行硬上限）：
//! 全量同步收尾会把本租户的存量会话按当前解析契约重新投影，失败只会累积进报告，
//! 不影响主同步结果；取消检查点在每批（64 条）之间。

use super::conversation_adapters::conversation_storage_error;
use super::conversation_sync_support::ensure_conversation_sync_not_cancelled;
use crate::backend::application::prelude::*;
use crate::backend::application::{AppError, AppResult};

impl AppService {
    pub(crate) async fn reproject_legacy_stored_sessions(
        &self,
        source_id: Option<&str>,
        adapter_id: Option<&str>,
        exclude_session_ids: &std::collections::BTreeSet<String>,
        cancellation: Option<&tokio_util::sync::CancellationToken>,
    ) -> AppResult<crate::backend::store::LegacyReprojectionReport> {
        ensure_conversation_sync_not_cancelled(cancellation)?;
        let origins = crate::backend::store::load_sessions_for_reprojection_sqlx(
            self.db.pool(),
            self.tenant_id(),
            source_id,
            adapter_id,
            exclude_session_ids,
        )
        .await
        .map_err(conversation_storage_error)?;
        if origins.is_empty() {
            return Ok(crate::backend::store::LegacyReprojectionReport::default());
        }

        let runner_path =
            crate::backend::infrastructure::conversations::ensure_reproject_runner_scripts()
                .map_err(|error| AppError::External(error.to_string()))?;
        let settings = self.app_settings_value();
        let node_program =
            crate::backend::infrastructure::conversations::runtime_requirements::configured_runtime_program(
                &crate::backend::infrastructure::conversations::ConversationAdapterRuntimeKind::Node,
                &settings,
            );

        #[derive(serde::Serialize)]
        struct BatchInput<'a> {
            sessions: Vec<&'a crate::backend::store::ReprojectStoredSessionPayload>,
        }
        #[derive(serde::Deserialize)]
        struct BatchOutput {
            sessions: Vec<crate::backend::store::ReprojectStoredSessionPayload>,
        }

        let mut total_report = crate::backend::store::LegacyReprojectionReport::default();
        const REPROJECT_BATCH_SIZE: usize = 64;

        for chunk in origins.chunks(REPROJECT_BATCH_SIZE) {
            ensure_conversation_sync_not_cancelled(cancellation)?;
            let batch_input = BatchInput {
                sessions: chunk.iter().map(|o| &o.payload).collect(),
            };
            let input_bytes = serde_json::to_vec(&batch_input)
                .map_err(|err| AppError::External(err.to_string()))?;
            let output_bytes = crate::backend::infrastructure::conversations::run_reproject_runner(
                &runner_path,
                &node_program,
                &input_bytes,
            )
            .await
            .map_err(|err| AppError::External(err.to_string()))?;
            let parsed: BatchOutput = serde_json::from_slice(&output_bytes).map_err(|err| {
                AppError::External(format!("invalid reproject runner output: {err}"))
            })?;
            let report = crate::backend::store::apply_reprojected_sessions_sqlx(
                self.db.pool(),
                self.tenant_id(),
                chunk,
                &parsed.sessions,
            )
            .await
            .map_err(conversation_storage_error)?;
            total_report.scanned_sessions += report.scanned_sessions;
            total_report.updated_sessions += report.updated_sessions;
            total_report.skipped_unchanged_sessions += report.skipped_unchanged_sessions;
            total_report.failed_sessions += report.failed_sessions;
        }

        Ok(total_report)
    }
}

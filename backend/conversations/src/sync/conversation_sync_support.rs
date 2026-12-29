use crate::model::ConversationStream;
use crate::params::ConversationSyncParams;

use crate::adapters::conversation_adapters::{
    conversation_external_error, conversation_storage_error,
};
use crate::service::ConversationsService;
use asset_core::contracts::{AppError, AppResult};
use serde_json::Value;

/// 记录类别归一 / 适配器筛选 / web 作用域判定等纯函数的原路径保持不变：
/// 它们已搬进 [`crate::sync::conversation_sync_contract`]，这里只做再导出，避免
/// `pipeline` / `accounts` / 测试的既有导入路径被迫改写（#422 review）。
pub use crate::sync::conversation_sync_contract::*;

pub const CONVERSATION_SYNC_PERSISTING_PHASE: &str = "写入会话";

impl ConversationsService {
    pub async fn sync_conversations(&self, params: ConversationSyncParams) -> AppResult<Value> {
        self.sync_conversations_with_progress(params, |_, _, _, _| {})
            .await
    }

    pub async fn sync_conversations_with_progress<F>(
        &self,
        params: ConversationSyncParams,
        mut on_progress: F,
    ) -> AppResult<Value>
    where
        F: FnMut(usize, usize, Option<String>, &[String]) + Send,
    {
        self.sync_conversations_with_progress_and_cancellation(params, None, &mut on_progress)
            .await
    }

    pub async fn sync_conversations_with_progress_and_cancellation<F>(
        &self,
        params: ConversationSyncParams,
        cancellation: Option<&tokio_util::sync::CancellationToken>,
        on_progress: &mut F,
    ) -> AppResult<Value>
    where
        F: FnMut(usize, usize, Option<String>, &[String]) + Send,
    {
        self.sync_conversations_with_control(params, cancellation, None, on_progress)
            .await
    }

    /// CLI `aiwc conversation list` 的前置轻量增量同步编排（#422）。
    ///
    /// 与显式 `aiwc conversation sync` **同源**（同一套编排流水线），唯一差异是跳过
    /// 收尾的 8 秒按需联网查价，并透传 `CancellationToken` 让调用方可施加超时。
    /// 不写 Task Center（`task_id = None`），参数结构与显式同步完全一致。
    ///
    /// 可见性是 `pub(crate)`：对外的**唯一**前置同步入口是
    /// [`Self::sync_conversations_for_presync_with_budget`]（#422 review 收敛双入口）。
    /// 这里保留不带预算的形态只因为 `with_budget` 需要复用同一段编排。
    pub async fn sync_conversations_for_presync(
        &self,
        params: ConversationSyncParams,
        cancellation: Option<&tokio_util::sync::CancellationToken>,
    ) -> AppResult<Value> {
        self.sync_conversations_with_control_and_options(
            params,
            cancellation,
            None,
            &mut |_, _, _, _| {},
            crate::sync::conversation_sync_pipeline::ConversationSyncOptions {
                skip_price_lookup: true,
                skip_legacy_reprojection: false,
            },
        )
        .await
    }

    /// 带预算的前置轻量同步：CLI 不持有 `tokio-util` 依赖也能拿到超时保护。
    ///
    /// 预算是**硬上限**，分两层：
    /// 1. 给同步透传 `CancellationToken`——协作取消，只在流水线的检查点生效，
    ///    SQLite 等锁、子进程读写这类阻塞点无法中断；
    /// 2. 外层再套一层 [`tokio::time::timeout`]——到点直接放弃等待并 drop 掉 future，
    ///    因此**墙钟耗时不会超过 `budget`**（原先只有定时 `cancel()` 时，锁等待可以
    ///    让一次 10 秒预算跑到几十秒）。
    ///
    /// 超时语义是**可判定的错误**：预算耗尽统一归一为
    /// `AppError::Timeout("conversation presync exceeded <budget> budget: cancelled ...")`
    /// （消息里同时保留 `budget` 与 `cancel` 措辞），绝不返回半完成的 `Ok`，
    /// 让 CLI 既能按错误变体、也能按文本降级成 `failed` 告警。
    ///
    /// `budget` 为零时在进入同步前就 `cancel()`，因此零预算必定是确定性取消。
    pub async fn sync_conversations_for_presync_with_budget(
        &self,
        params: ConversationSyncParams,
        budget: std::time::Duration,
    ) -> AppResult<Value> {
        let cancellation = tokio_util::sync::CancellationToken::new();
        if budget.is_zero() {
            cancellation.cancel();
            return self
                .sync_conversations_for_presync(params, Some(&cancellation))
                .await
                .map_err(|error| presync_budget_exhausted(budget, error));
        }
        match tokio::time::timeout(
            budget,
            self.sync_conversations_for_presync(params, Some(&cancellation)),
        )
        .await
        {
            Ok(Ok(value)) => Ok(value),
            // 协作取消先于硬上限命中（例如预算到点后流水线恰好自己检查了 token）：
            // 同样是「预算耗尽」口径，不能让调用方看到裸的 `Cancelled`。
            Ok(Err(error)) => Err(presync_budget_exhausted(budget, error)),
            Err(_elapsed) => {
                // 硬上限命中：先广播取消，让已经派生的子进程/写事务在逃逸路径上收敛。
                cancellation.cancel();
                Err(AppError::Timeout(format!(
                    "conversation presync exceeded {budget:?} budget: cancelled at the hard deadline"
                )))
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn sync_single_conversation_source(
        &self,
        source: &ConversationStream,
        params: &ConversationSyncParams,
        record_kind: Option<crate::model::ConversationRecordKind>,
        settings: &Value,
        cancellation: Option<&tokio_util::sync::CancellationToken>,
        progress_listener: Option<crate::adapters::runner::ExternalAdapterProgressListener>,
        on_progress_detail: &mut (dyn FnMut(String) + Send),
    ) -> AppResult<Option<Value>> {
        ensure_conversation_sync_not_cancelled(cancellation)?;
        let mut adapter =
            crate::sync::conversation_storage::load_adapter(self.kernel.pool(), &source.adapter_id)
                .await
                .map_err(conversation_storage_error)?;
        if !sync_source_matches_record_kind(adapter.as_ref(), &source.adapter_id, record_kind) {
            return Ok(None);
        }
        let ready_check = match adapter.as_ref() {
            Some(current_adapter) => self
                .ensure_conversation_adapter_package_runtime_ready(current_adapter)
                .await
                .map_err(|error| AppError::External(error.to_string())),
            None => Ok(()),
        };
        if ready_check.is_ok() && adapter.is_some() {
            if let Ok(Some(refreshed)) = crate::sync::conversation_storage::load_adapter(
                self.kernel.pool(),
                &source.adapter_id,
            )
            .await
            {
                adapter = Some(refreshed);
            }
        }
        let web_record_source = is_web_record_adapter(adapter.as_ref(), &source.adapter_id);
        let source_record_kind = if web_record_source {
            crate::model::ConversationRecordKind::Web
        } else {
            crate::model::ConversationRecordKind::Session
        };
        // #204：水位身份令牌是「综合内容 Hash」——清单 + 主脚本 + 包内冻结的
        // 公共脚本副本，或缺失时 `common/` 下的实时脚本内容。任一变化都会改变
        // 令牌，从而在不改任何编译期常量的前提下驱动存量会话重解析。
        let adapter_content_hash = adapter
            .as_ref()
            .map(crate::adapters::runner::adapter_runtime_content_hash)
            .transpose()
            .map_err(conversation_external_error)?
            .flatten();

        let card_contract_version = adapter
            .as_ref()
            .and_then(|adapter| adapter.card_contract_version);
        let projection_version = adapter
            .as_ref()
            .and_then(|adapter| adapter.projection_version);
        let payload_policy_version = crate::adapters::runner::CONVERSATION_PAYLOAD_POLICY_VERSION;
        let known_versions = if params.mode.uses_known_versions() {
            crate::storage::load_conversation_session_versions_sqlx(
                self.kernel.pool(),
                &source.id,
                source_record_kind,
                adapter_content_hash.as_deref(),
                card_contract_version,
                payload_policy_version,
                projection_version,
            )
            .await
            .map_err(conversation_storage_error)?
        } else {
            std::collections::BTreeMap::new()
        };
        if !params.dry_run && web_record_source {
            on_progress_detail(format!("{} · 读取网页快照", source.name));
        }
        let mut on_read_progress = |done: usize, total: usize| {
            on_progress_detail(format!("{} · 读取会话 {done}/{total}", source.name));
        };
        let contract_stamp = SourceContractStamp {
            adapter_content_hash: adapter_content_hash.as_deref(),
            card_contract_version,
            payload_policy_version,
            projection_version,
        };
        if web_record_source {
            let read_result = match ready_check {
                Ok(()) => crate::adapters::runner::read_source_sessions_with_progress_listener(
                    adapter.as_ref(),
                    source,
                    &known_versions,
                    settings,
                    cancellation,
                    &mut on_read_progress,
                    progress_listener,
                )
                .await
                .map_err(conversation_external_error),
                Err(error) => Err(error),
            };
            ensure_conversation_sync_not_cancelled(cancellation)?;
            let _import_guard = if !params.dry_run {
                Some(self.conversations.import_gate().lock().await)
            } else {
                None
            };
            let read = read_result?;
            let pool = self.kernel.pool();
            let result = crate::storage::import_web_record_sessions_sqlx(
                pool,
                source,
                &read.sessions,
                params.dry_run,
            )
            .await
            .map_err(conversation_storage_error)?;
            let retained_session_count = stamp_source_contract_after_sync(
                pool,
                &source.id,
                &source.adapter_id,
                source_record_kind,
                &read,
                params.dry_run,
                &contract_stamp,
            )
            .await
            .map_err(conversation_storage_error)?;
            return Ok(Some(conversation_sync_result_value(
                result,
                &read,
                retained_session_count,
                params.mode,
            )));
        }

        ready_check?;
        let read_pool = self.kernel.read_pool();
        let write_pool = self
            .kernel
            .write_pool()
            .map_err(conversation_storage_error)?;
        let importer_cell =
            tokio::sync::Mutex::new(crate::storage::ConversationStreamImporter::new(
                read_pool,
                write_pool,
                source,
                adapter_content_hash.as_deref(),
                card_contract_version,
                payload_policy_version,
                projection_version,
                params.mode,
                params.dry_run,
            ));
        let import_gate = self.conversations.import_gate();
        let dry_run = params.dry_run;
        let source_name_for_import = source.name.clone();
        let managed_root = self.kernel.config().conversation_adapter_dir();
        let summary = crate::adapters::runner::read_source_sessions_streaming_with_shared_root(
            adapter.as_ref(),
            source,
            &known_versions,
            settings,
            cancellation,
            &mut on_read_progress,
            progress_listener,
            Some(&managed_root),
            |batch| {
                let importer_cell = &importer_cell;
                let source_name = &source_name_for_import;
                async move {
                    // Acquire `import_gate` only during the micro-batch DB write so up to 4
                    // concurrent adapters keep parsing in parallel without blocking each other.
                    let _import_guard = if !dry_run {
                        Some(import_gate.lock().await)
                    } else {
                        None
                    };
                    let mut importer = importer_cell.lock().await;
                    let mut noop_progress = |_done: usize, _total: usize| {};
                    importer
                        .import_batch(&batch, cancellation, &mut noop_progress)
                        .await
                        .map_err(|err| {
                            tracing::warn!(source_name = %source_name, error = %err, "stream import batch failed");
                            asset_core::contracts::InfraError::external(err.to_string())
                        })
                }
            },
        )
        .await
        .map_err(conversation_external_error)?;
        ensure_conversation_sync_not_cancelled(cancellation)?;

        let _import_guard = if !params.dry_run {
            Some(self.conversations.import_gate().lock().await)
        } else {
            None
        };
        let mut importer = importer_cell.into_inner();
        importer.push_failures(summary.session_failures.clone());
        importer.push_warnings(summary.session_warnings.clone());
        let discovered_external_ids = summary.incremental.then(|| {
            summary
                .session_descriptors
                .iter()
                .map(|descriptor| descriptor.external_id.clone())
                .collect::<std::collections::BTreeSet<_>>()
        });
        let total_streamed = summary.active_session_count;
        on_progress_detail(format!(
            "{} · {} {total_streamed}/{total_streamed}",
            source.name, CONVERSATION_SYNC_PERSISTING_PHASE
        ));
        let result = importer
            .finalize(discovered_external_ids.as_ref(), cancellation)
            .await
            .map_err(conversation_storage_error)?;
        let compat_read = crate::adapters::runner::ConversationSourceReadResult {
            sessions: Vec::new(),
            session_descriptors: summary.session_descriptors,
            discovered_session_count: summary.discovered_session_count,
            active_session_count: summary.active_session_count,
            skipped_session_count: summary.skipped_session_count,
            legacy_cards_upgraded: summary.legacy_cards_upgraded,
            incremental: summary.incremental,
            session_failures: summary.session_failures,
            session_warnings: summary.session_warnings,
        };
        let retained_session_count = stamp_source_contract_after_sync(
            write_pool,
            &source.id,
            &source.adapter_id,
            source_record_kind,
            &compat_read,
            params.dry_run,
            &contract_stamp,
        )
        .await
        .map_err(conversation_storage_error)?;
        Ok(Some(conversation_sync_result_value(
            result,
            &compat_read,
            retained_session_count,
            params.mode,
        )))
    }
}

pub fn ensure_conversation_sync_not_cancelled(
    cancellation: Option<&tokio_util::sync::CancellationToken>,
) -> AppResult<()> {
    if cancellation.is_some_and(tokio_util::sync::CancellationToken::is_cancelled) {
        return Err(AppError::Cancelled(
            "conversation sync cancelled".to_string(),
        ));
    }
    Ok(())
}

struct SourceContractStamp<'a> {
    adapter_content_hash: Option<&'a str>,
    card_contract_version: Option<u32>,
    payload_policy_version: u32,
    projection_version: Option<u32>,
}

/// 同步收尾：标记失败会话，并回签数据源级同步契约。
///
/// 会话级版本指纹已随会话记录一同落库，这里不再逐条写水位行；
/// 源级契约只占一行，记录本轮同步所依据的适配器契约版本。
#[allow(clippy::too_many_arguments)]
async fn stamp_source_contract_after_sync(
    pool: &sqlx::SqlitePool,
    source_id: &str,
    adapter_id: &str,
    record_kind: crate::model::ConversationRecordKind,
    read: &crate::adapters::runner::ConversationSourceReadResult,
    dry_run: bool,
    stamp: &SourceContractStamp<'_>,
) -> AppResult<usize> {
    let adapter_content_hash = stamp.adapter_content_hash;
    let card_contract_version = stamp.card_contract_version;
    let payload_policy_version = stamp.payload_policy_version;
    let projection_version = stamp.projection_version;
    if dry_run || !read.incremental {
        return Ok(0);
    }

    let kind_str = match record_kind {
        crate::model::ConversationRecordKind::Session => "session",
        crate::model::ConversationRecordKind::Web => "web",
    };
    for failure in &read.session_failures {
        // 失败会话清空版本指纹，下一轮差集必然重新纳入。
        let _ = crate::storage::record_conversation_session_failure_sqlx(
            pool,
            source_id,
            kind_str,
            &failure.session_external_id,
        )
        .await;
    }

    crate::storage::stamp_conversation_sync_contract_sqlx(
        pool,
        crate::storage::ConversationStreamRef::new(source_id, adapter_id),
        crate::storage::ConversationSyncContract {
            adapter_content_hash,
            card_contract_version,
            payload_policy_version,
            projection_version,
        },
    )
    .await
    .map_err(conversation_storage_error)?;

    // 本轮结束后，除失败会话外，所有被发现到的会话都已持有可用的版本指纹。
    Ok(read
        .discovered_session_count
        .saturating_sub(read.session_failures.len()))
}

/// 把「协作取消」归一成可判定的 [`AppError::Timeout`]（预算耗尽的统一口径）。
///
/// 消息里同时保留 `budget`（墙钟上界）与 `cancel`（根因是取消，不是适配器坏了）：
/// 人类模式会把它折叠进 `Warning:` 单行告警，程序侧也能按错误变体判定。
/// 非取消类错误原样透传——它们不是超时，不能贴超时标签。
fn presync_budget_exhausted(budget: std::time::Duration, cause: AppError) -> AppError {
    match cause {
        AppError::Cancelled(message) => AppError::Timeout(format!(
            "conversation presync exceeded {budget:?} budget: cancelled ({message})"
        )),
        other => other,
    }
}

#[cfg(test)]
#[path = "conversation_sync_support_tests.rs"]
mod tests;

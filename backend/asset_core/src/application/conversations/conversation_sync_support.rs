use super::conversation_adapters::{conversation_external_error, conversation_storage_error};
use crate::backend::application::prelude::*;
use crate::backend::application::{AppError, AppResult};
use serde_json::Value;

/// 记录类别归一 / 适配器筛选 / web 作用域判定等纯函数的原路径保持不变：
/// 它们已搬进 [`super::conversation_sync_contract`]，这里只做再导出，避免
/// `pipeline` / `accounts` / 测试的既有导入路径被迫改写（#422 review）。
pub use super::conversation_sync_contract::*;

pub const CONVERSATION_SYNC_PERSISTING_PHASE: &str = "写入会话";

impl AppService {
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
    pub(crate) async fn sync_conversations_for_presync(
        &self,
        params: ConversationSyncParams,
        cancellation: Option<&tokio_util::sync::CancellationToken>,
    ) -> AppResult<Value> {
        self.sync_conversations_with_control_and_options(
            params,
            cancellation,
            None,
            &mut |_, _, _, _| {},
            super::conversation_sync_pipeline::ConversationSyncOptions {
                skip_price_lookup: true,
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
        record_kind: Option<crate::backend::domain::conversations::ConversationRecordKind>,
        settings: &Value,
        cancellation: Option<&tokio_util::sync::CancellationToken>,
        progress_listener: Option<
            crate::backend::infrastructure::conversations::ExternalAdapterProgressListener,
        >,
        on_progress_detail: &mut (dyn FnMut(String) + Send),
    ) -> AppResult<Option<Value>> {
        ensure_conversation_sync_not_cancelled(cancellation)?;
        let mut adapter = super::conversation_storage::load_adapter(
            self.db.pool(),
            self.tenant_id(),
            &source.adapter_id,
        )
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
            if let Ok(Some(refreshed)) = super::conversation_storage::load_adapter(
                self.db.pool(),
                self.tenant_id(),
                &source.adapter_id,
            )
            .await
            {
                adapter = Some(refreshed);
            }
        }
        let web_record_source = is_web_record_adapter(adapter.as_ref(), &source.adapter_id);
        let source_record_kind = if web_record_source {
            crate::backend::domain::conversations::ConversationRecordKind::Web
        } else {
            crate::backend::domain::conversations::ConversationRecordKind::Session
        };
        // #204：水位身份令牌是「综合内容 Hash」——清单 + 主脚本 + 包内冻结的
        // 公共脚本副本，或缺失时 `common/` 下的实时脚本内容。任一变化都会改变
        // 令牌，从而在不改任何编译期常量的前提下驱动存量会话重解析。
        let adapter_content_hash = adapter
            .as_ref()
            .map(|adapter| {
                crate::backend::infrastructure::conversations::adapter_runtime_content_hash(adapter)
            })
            .transpose()
            .map_err(conversation_external_error)?
            .flatten();

        let card_contract_version = adapter
            .as_ref()
            .and_then(|adapter| adapter.card_contract_version);
        let projection_version = adapter
            .as_ref()
            .and_then(|adapter| adapter.projection_version);
        let payload_policy_version =
            crate::backend::infrastructure::conversations::CONVERSATION_PAYLOAD_POLICY_VERSION;
        let known_versions = if params.mode.uses_known_versions() {
            crate::backend::store::load_conversation_session_versions_sqlx(
                self.db.pool(),
                self.tenant_id(),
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
            on_progress_detail(format!("{} · 采集网页记录", source.name));
        }
        let mut on_read_progress = |done: usize, total: usize| {
            on_progress_detail(format!("{} · 读取会话 {done}/{total}", source.name));
        };
        let read_result = match ready_check {
            Ok(()) => {
                if web_record_source {
                    if let Some(v2_value) = self
                        .try_sync_web_account_via_v2_source(
                            source,
                            params.mode,
                            params.dry_run,
                            cancellation,
                        )
                        .await?
                    {
                        return Ok(Some(v2_value));
                    }
                }
                if !params.dry_run && web_record_source {
                    crate::backend::infrastructure::conversations::run_conversation_harvester_with_control(
                        adapter.as_ref(),
                        source,
                        matches!(params.mode, ConversationSyncMode::Full),
                        settings,
                        cancellation,
                    )
                    .await
                    .map_err(conversation_external_error)?;
                }
                crate::backend::infrastructure::conversations::read_source_sessions_with_progress_listener(
                    adapter.as_ref(),
                    source,
                    &known_versions,
                    settings,
                    cancellation,
                    &mut on_read_progress,
                    progress_listener,
                )
                .await
                .map_err(conversation_external_error)
            }
            Err(error) => Err(error),
        };
        ensure_conversation_sync_not_cancelled(cancellation)?;
        // 当多数据源并发读取完成后，落库入库环节通过门禁排队进入，杜绝多个长写事务并发争抢 SQLite 写锁导致锁冲突与降级雪崩
        let _import_guard = if !params.dry_run {
            Some(self.runtime.conversation_import_gate().lock().await)
        } else {
            None
        };
        let sync_result = match read_result {
            Ok(read) if web_record_source => {
                let pool = self.db.pool();
                let tenant_id = self.tenant_id();
                let result = crate::backend::store::import_web_record_sessions_sqlx(
                    pool,
                    tenant_id,
                    source,
                    &read.sessions,
                    params.dry_run,
                )
                .await
                .map_err(conversation_storage_error)?;
                let contract_stamp = SourceContractStamp {
                    adapter_content_hash: adapter_content_hash.as_deref(),
                    card_contract_version,
                    payload_policy_version,
                    projection_version,
                };
                let retained_session_count = stamp_source_contract_after_sync(
                    pool,
                    tenant_id,
                    &source.id,
                    &source.adapter_id,
                    source_record_kind,
                    &read,
                    params.dry_run,
                    &contract_stamp,
                )
                .await
                .map_err(conversation_storage_error)?;
                Ok(conversation_sync_result_value(
                    result,
                    &read,
                    retained_session_count,
                    params.mode,
                ))
            }
            Ok(read) => {
                let pool = self.db.pool();
                let tenant_id = self.tenant_id();
                let discovered_external_ids = read.incremental.then(|| {
                    read.session_descriptors
                        .iter()
                        .map(|descriptor| descriptor.external_id.clone())
                        .collect::<std::collections::BTreeSet<_>>()
                });
                let mut on_import_progress = |done: usize, total: usize| {
                    on_progress_detail(format!(
                        "{} · {} {done}/{total}",
                        source.name, CONVERSATION_SYNC_PERSISTING_PHASE
                    ));
                };
                let result = crate::backend::store::import_conversation_sessions_advanced_sqlx(
                    pool,
                    tenant_id,
                    source,
                    &read.sessions,
                    discovered_external_ids.as_ref(),
                    read.session_failures.clone(),
                    read.session_warnings.clone(),
                    adapter_content_hash.as_deref(),
                    card_contract_version,
                    payload_policy_version,
                    projection_version,
                    params.mode,
                    params.dry_run,
                    cancellation,
                    &mut on_import_progress,
                )
                .await
                .map_err(conversation_storage_error)?;
                let contract_stamp = SourceContractStamp {
                    adapter_content_hash: adapter_content_hash.as_deref(),
                    card_contract_version,
                    payload_policy_version,
                    projection_version,
                };
                let retained_session_count = stamp_source_contract_after_sync(
                    pool,
                    tenant_id,
                    &source.id,
                    &source.adapter_id,
                    source_record_kind,
                    &read,
                    params.dry_run,
                    &contract_stamp,
                )
                .await
                .map_err(conversation_storage_error)?;
                Ok(conversation_sync_result_value(
                    result,
                    &read,
                    retained_session_count,
                    params.mode,
                ))
            }
            Err(error) => Err(error),
        };
        sync_result.map(Some)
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
    tenant_id: &str,
    source_id: &str,
    adapter_id: &str,
    record_kind: crate::backend::domain::conversations::ConversationRecordKind,
    read: &crate::backend::infrastructure::conversations::ConversationSourceReadResult,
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
        crate::backend::domain::conversations::ConversationRecordKind::Session => "session",
        crate::backend::domain::conversations::ConversationRecordKind::Web => "web",
    };
    for failure in &read.session_failures {
        // 失败会话清空版本指纹，下一轮差集必然重新纳入。
        let _ = crate::backend::store::record_conversation_session_failure_sqlx(
            pool,
            tenant_id,
            source_id,
            kind_str,
            &failure.session_external_id,
        )
        .await;
    }

    crate::backend::store::stamp_conversation_sync_contract_sqlx(
        pool,
        crate::backend::store::ConversationStreamRef::new(tenant_id, source_id, adapter_id),
        crate::backend::store::ConversationSyncContract {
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

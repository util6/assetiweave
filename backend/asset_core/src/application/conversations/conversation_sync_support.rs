use super::conversation_adapters::{conversation_external_error, conversation_storage_error};
use crate::backend::application::prelude::*;
use crate::backend::application::{AppError, AppResult};
use serde_json::{json, Value};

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

    /// 当前作用域内最近一次**成功**同步完成时间（`RFC3339` 文本；无记录为 `None`）。
    ///
    /// 作用域口径（ADR-0025 / #422）：
    /// - 只认 `plugin_enablements` 声明为启用的适配器（经 `list_conversation_adapters`
    ///   水合后的 `enabled` 字段），不读 `conversation_streams` 的启停；
    /// - 只认本地 `session` 适配器，`web_records` capability 或 `<id>-web` 后缀一律排除；
    /// - 传入 `adapter_id` 时收敛到该适配器；无可用适配器直接返回 `None`；
    /// - 只聚合 `completed` / `partial_success` 游标（`failed` / `cancelled` / `running`
    ///   不算成功），取 `julianday` 最大者。
    ///
    /// 纯读，零数据库迁移，绝不触发同步。
    pub async fn conversation_last_sync_at(
        &self,
        adapter_id: Option<&str>,
    ) -> AppResult<Option<String>> {
        let adapters = self.list_conversation_adapters().await?;
        let eligible: Vec<String> = adapters
            .into_iter()
            .filter(|adapter| adapter.enabled)
            .filter(|adapter| !is_web_record_adapter(Some(adapter), &adapter.id))
            .filter(|adapter| adapter_id.is_none_or(|id| id == adapter.id))
            .map(|adapter| adapter.id)
            .collect();
        if eligible.is_empty() {
            return Ok(None);
        }
        crate::backend::store::latest_successful_conversation_sync_at_sqlx(
            self.db.pool(),
            self.tenant_id(),
            &eligible,
        )
        .await
        .map_err(AppError::Store)
    }

    /// [`AppService::conversation_last_sync_at`] 的等价别名。
    ///
    /// 跨工单接线期双名并存：任一对接方都不会因命名分歧编译失败。
    pub async fn latest_conversation_sync_at(
        &self,
        adapter_id: Option<&str>,
    ) -> AppResult<Option<String>> {
        self.conversation_last_sync_at(adapter_id).await
    }

    /// CLI `aiwc conversation list` 的前置轻量增量同步入口（#422）。
    ///
    /// 与显式 `aiwc conversation sync` **同源**（同一套编排流水线），唯一差异是跳过
    /// 收尾的 8 秒按需联网查价，并透传 `CancellationToken` 让调用方可施加超时。
    /// 不写 Task Center（`task_id = None`），参数结构与显式同步完全一致。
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
            super::conversation_sync_pipeline::ConversationSyncOptions {
                skip_price_lookup: true,
            },
        )
        .await
    }

    /// 带预算的前置轻量同步：CLI 不持有 `tokio-util` 依赖也能拿到超时保护。
    ///
    /// 内部建 `CancellationToken` 并用一个定时任务在 `budget` 到点后 `cancel()`，
    /// 同步在最近的安全检查点退出；`await` 结束立即 `abort()` 定时器，绝不留悬挂任务。
    ///
    /// 超时语义是**可判定的错误**：预算耗尽后若同步以错误结束，统一归一为
    /// `AppError::Timeout("conversation presync exceeded <budget> budget: <cause>")`
    /// （消息里保留 `cancelled` 措辞），绝不返回半完成的 `Ok`，让 CLI 能沿用
    /// `format!("{err:#}")` 字符串匹配区分「超时降级」与「正常完成」。
    ///
    /// `budget` 为零时在进入同步前就 `cancel()`，因此零预算必定是确定性取消。
    pub async fn sync_conversations_for_presync_with_budget(
        &self,
        params: ConversationSyncParams,
        budget: std::time::Duration,
    ) -> AppResult<Value> {
        let cancellation = tokio_util::sync::CancellationToken::new();
        let budget_reached = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let timer = if budget.is_zero() {
            budget_reached.store(true, std::sync::atomic::Ordering::SeqCst);
            cancellation.cancel();
            None
        } else {
            let timer_token = cancellation.clone();
            let timer_flag = std::sync::Arc::clone(&budget_reached);
            Some(tokio::spawn(async move {
                tokio::time::sleep(budget).await;
                timer_flag.store(true, std::sync::atomic::Ordering::SeqCst);
                timer_token.cancel();
            }))
        };
        let result = self
            .sync_conversations_for_presync(params, Some(&cancellation))
            .await;
        if let Some(timer) = timer {
            timer.abort();
        }
        match result {
            Err(error) if budget_reached.load(std::sync::atomic::Ordering::SeqCst) => {
                Err(AppError::Timeout(format!(
                    "conversation presync exceeded {budget:?} budget: {error}"
                )))
            }
            other => other,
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

pub fn conversation_sync_result_value(
    result: crate::backend::store::ConversationImportResult,
    read: &crate::backend::infrastructure::conversations::ConversationSourceReadResult,
    retained_session_count: usize,
    mode: ConversationSyncMode,
) -> Value {
    let mut value = json!(result);
    let Some(object) = value.as_object_mut() else {
        return value;
    };
    let store_skipped = object
        .get("skipped_session_count")
        .and_then(Value::as_u64)
        .unwrap_or(0) as usize;
    object.insert(
        "session_count".to_string(),
        json!(read.discovered_session_count),
    );
    object.insert(
        "active_session_count".to_string(),
        json!(read.active_session_count),
    );
    object.insert(
        "skipped_session_count".to_string(),
        json!(read.skipped_session_count + store_skipped),
    );
    object.insert("incremental".to_string(), json!(read.incremental));
    object.insert("mode".to_string(), json!(mode));
    object.insert(
        "legacy_cards_upgraded".to_string(),
        json!(read.legacy_cards_upgraded),
    );
    object.insert(
        "retained_session_count".to_string(),
        json!(retained_session_count),
    );
    value
}

pub fn normalize_sync_record_kind(
    record_kind: Option<&str>,
) -> AppResult<Option<crate::backend::domain::conversations::ConversationRecordKind>> {
    let Some(record_kind) = record_kind.and_then(clean_non_empty_string) else {
        return Ok(None);
    };
    match record_kind.as_str() {
        "session" | "sessions" | "conversation" | "conversations" => Ok(Some(
            crate::backend::domain::conversations::ConversationRecordKind::Session,
        )),
        "web" | "web-record" | "web_record" | "web-records" | "web_records" => Ok(Some(
            crate::backend::domain::conversations::ConversationRecordKind::Web,
        )),
        _ => Err(AppError::Validation(format!(
            "unsupported conversation record kind: {record_kind}"
        ))),
    }
}

pub fn clean_non_empty_string(value: &str) -> Option<String> {
    let value = value.trim();
    (!value.is_empty()).then(|| value.to_ascii_lowercase())
}

pub fn sync_source_matches_record_kind(
    adapter: Option<&ConversationAdapter>,
    adapter_id: &str,
    record_kind: Option<crate::backend::domain::conversations::ConversationRecordKind>,
) -> bool {
    match record_kind {
        Some(crate::backend::domain::conversations::ConversationRecordKind::Session) => {
            !is_web_record_adapter(adapter, adapter_id)
        }
        Some(crate::backend::domain::conversations::ConversationRecordKind::Web) => {
            is_web_record_adapter(adapter, adapter_id)
        }
        None => true,
    }
}

pub fn filter_target_adapters<'a>(
    adapters: impl IntoIterator<Item = &'a ConversationAdapter>,
    adapter_id: Option<&'a str>,
    record_kind: Option<crate::backend::domain::conversations::ConversationRecordKind>,
) -> Vec<&'a ConversationAdapter> {
    adapters
        .into_iter()
        .filter(|adapter| adapter_id.is_none_or(|id| id == adapter.id))
        .filter(|adapter| sync_source_matches_record_kind(Some(adapter), &adapter.id, record_kind))
        .collect()
}

pub fn is_web_record_adapter(adapter: Option<&ConversationAdapter>, adapter_id: &str) -> bool {
    adapter.is_some_and(|adapter| {
        adapter
            .capabilities
            .iter()
            .any(|capability| capability == "web_records")
    }) || adapter_id.ends_with("-web")
}

#[cfg(test)]
#[path = "conversation_sync_support_tests.rs"]
mod tests;

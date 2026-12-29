use crate::adapters::runner::external::read_external_adapter_sessions;
use crate::adapters::runner::types::ConversationSessionDescriptor;
use crate::model::{ConversationAdapter, ConversationStream, NormalizedConversationSession};
use asset_core::contracts::{InfraError, InfraResult};
use serde::Serialize;
use serde_json::Value;

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::future::Future;

const STREAM_FLUSH_MAX_SESSIONS: usize = 20;
const STREAM_FLUSH_MAX_TURNS: usize = 100;

#[derive(Debug, Clone, Serialize)]
pub struct ConversationSourceReadSummary {
    pub session_descriptors: Vec<ConversationSessionDescriptor>,
    pub discovered_session_count: usize,
    pub active_session_count: usize,
    pub skipped_session_count: usize,
    pub legacy_cards_upgraded: usize,
    pub incremental: bool,
    pub session_failures: Vec<SessionSyncFailure>,
    pub session_warnings: Vec<SessionSyncWarning>,
}

use crate::model::{
    sanitize_sync_error_message, SessionSyncFailure, SessionSyncWarning, SUBAGENT_EXECUTION_ORIGIN,
};

#[derive(Debug, Clone, Serialize)]
pub struct ConversationSourceReadResult {
    pub sessions: Vec<NormalizedConversationSession>,
    pub session_descriptors: Vec<ConversationSessionDescriptor>,
    pub discovered_session_count: usize,
    pub active_session_count: usize,
    pub skipped_session_count: usize,
    pub legacy_cards_upgraded: usize,
    pub incremental: bool,
    pub session_failures: Vec<SessionSyncFailure>,
    pub session_warnings: Vec<SessionSyncWarning>,
}

#[cfg_attr(not(test), allow(dead_code))]
pub async fn read_source_sessions_with_adapter_with_settings(
    adapter: Option<&ConversationAdapter>,
    source: &ConversationStream,
    settings: &Value,
) -> InfraResult<Vec<NormalizedConversationSession>> {
    let adapter = adapter.ok_or_else(|| {
        InfraError::external(format!(
            "conversation adapter not found: {}",
            source.adapter_id
        ))
    })?;
    super::embedded_js::wrapper_orchestrator::ensure_not_wrapper_stream_id(&adapter.id, None)?;
    super::embedded_js::wrapper_orchestrator::ensure_not_wrapper_stream_id(
        &source.adapter_id,
        None,
    )?;
    read_external_adapter_sessions(adapter, source, settings)
        .await
        .map(|result| result.sessions)
}

#[allow(dead_code)]
pub async fn read_source_sessions_incrementally_with_adapter_with_settings(
    adapter: Option<&ConversationAdapter>,
    source: &ConversationStream,
    known_versions: &BTreeMap<String, String>,
    settings: &Value,
) -> InfraResult<ConversationSourceReadResult> {
    read_source_sessions_with_control(
        adapter,
        source,
        known_versions,
        settings,
        None,
        &mut |_, _| {},
    )
    .await
}

#[allow(dead_code)]
pub async fn read_source_sessions_with_control(
    adapter: Option<&ConversationAdapter>,
    source: &ConversationStream,
    known_versions: &BTreeMap<String, String>,
    settings: &Value,
    cancellation: Option<&tokio_util::sync::CancellationToken>,
    on_progress: &mut (dyn FnMut(usize, usize) + Send),
) -> InfraResult<ConversationSourceReadResult> {
    read_source_sessions_with_progress_listener(
        adapter,
        source,
        known_versions,
        settings,
        cancellation,
        on_progress,
        None,
    )
    .await
}

pub async fn read_source_sessions_with_progress_listener(
    adapter: Option<&ConversationAdapter>,
    source: &ConversationStream,
    known_versions: &BTreeMap<String, String>,
    settings: &Value,
    cancellation: Option<&tokio_util::sync::CancellationToken>,
    on_progress: &mut (dyn FnMut(usize, usize) + Send),
    progress_listener: Option<super::external::ExternalAdapterProgressListener>,
) -> InfraResult<ConversationSourceReadResult> {
    let mut collected_sessions = Vec::new();
    let summary = read_source_sessions_streaming(
        adapter,
        source,
        known_versions,
        settings,
        cancellation,
        on_progress,
        progress_listener,
        |batch| {
            collected_sessions.extend(batch);
            async { Ok::<(), InfraError>(()) }
        },
    )
    .await?;
    Ok(ConversationSourceReadResult {
        sessions: collected_sessions,
        session_descriptors: summary.session_descriptors,
        discovered_session_count: summary.discovered_session_count,
        active_session_count: summary.active_session_count,
        skipped_session_count: summary.skipped_session_count,
        legacy_cards_upgraded: summary.legacy_cards_upgraded,
        incremental: summary.incremental,
        session_failures: summary.session_failures,
        session_warnings: summary.session_warnings,
    })
}

#[allow(clippy::too_many_arguments)]
pub async fn read_source_sessions_streaming<F, Fut>(
    adapter: Option<&ConversationAdapter>,
    source: &ConversationStream,
    known_versions: &BTreeMap<String, String>,
    settings: &Value,
    cancellation: Option<&tokio_util::sync::CancellationToken>,
    on_progress: &mut (dyn FnMut(usize, usize) + Send),
    progress_listener: Option<super::external::ExternalAdapterProgressListener>,
    on_batch: F,
) -> InfraResult<ConversationSourceReadSummary>
where
    F: FnMut(Vec<NormalizedConversationSession>) -> Fut + Send,
    Fut: Future<Output = InfraResult<()>> + Send,
{
    read_source_sessions_streaming_with_shared_root(
        adapter,
        source,
        known_versions,
        settings,
        cancellation,
        on_progress,
        progress_listener,
        None,
        on_batch,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
pub async fn read_source_sessions_streaming_with_shared_root<F, Fut>(
    adapter: Option<&ConversationAdapter>,
    source: &ConversationStream,
    known_versions: &BTreeMap<String, String>,
    settings: &Value,
    cancellation: Option<&tokio_util::sync::CancellationToken>,
    on_progress: &mut (dyn FnMut(usize, usize) + Send),
    progress_listener: Option<super::external::ExternalAdapterProgressListener>,
    shared_runtime_root: Option<&std::path::Path>,
    mut on_batch: F,
) -> InfraResult<ConversationSourceReadSummary>
where
    F: FnMut(Vec<NormalizedConversationSession>) -> Fut + Send,
    Fut: Future<Output = InfraResult<()>> + Send,
{
    let adapter = adapter.ok_or_else(|| {
        InfraError::external(format!(
            "conversation adapter not found: {}",
            source.adapter_id
        ))
    })?;
    super::embedded_js::wrapper_orchestrator::ensure_not_wrapper_stream_id(&adapter.id, None)?;
    super::embedded_js::wrapper_orchestrator::ensure_not_wrapper_stream_id(
        &source.adapter_id,
        None,
    )?;
    let reader =
        super::external::ExternalAdapterSourceReader::new(adapter, source, settings, cancellation)
            .await?
            .with_progress_listener(progress_listener)
            .with_shared_runtime_root(shared_runtime_root.map(std::path::Path::to_path_buf));
    let Some(discovery) = reader.discover().await? else {
        on_progress(0, 0);
        let result = reader.read(None).await?;
        let sessions = result.sessions;
        let session_count = sessions.len();
        on_progress(session_count, session_count);
        super::external::ensure_read_not_cancelled(cancellation)?;
        let warnings = result
            .warnings
            .into_iter()
            .map(|w| SessionSyncWarning {
                session_external_id: None,
                code: "adapter_warning".to_string(),
                message: sanitize_with_system_home(&w),
            })
            .collect();
        if !sessions.is_empty() {
            on_batch(sessions).await?;
        }
        return Ok(ConversationSourceReadSummary {
            session_descriptors: Vec::new(),
            discovered_session_count: session_count,
            active_session_count: session_count,
            skipped_session_count: 0,
            legacy_cards_upgraded: result.legacy_cards_upgraded,
            incremental: false,
            session_failures: Vec::new(),
            session_warnings: warnings,
        });
    };
    let descriptors = deduplicate_session_descriptors(&discovery.session_descriptors)?;
    let mut active = select_active_session_descriptors(&descriptors, known_versions)?;
    // Q6: schedule root sessions before subagent descriptors so inline-bundled children
    // are read once with their root and skipped when later reached in the loop.
    active.sort_by_key(|desc| {
        u8::from(desc.is_subagent == Some(true) || desc.external_id.contains(":subagent:"))
    });
    on_progress(0, active.len());
    super::external::ensure_read_not_cancelled(cancellation)?;
    if active.is_empty() {
        let discovered_session_count = descriptors.len();
        return Ok(ConversationSourceReadSummary {
            session_descriptors: descriptors,
            discovered_session_count,
            active_session_count: 0,
            skipped_session_count: discovered_session_count,
            legacy_cards_upgraded: 0,
            incremental: true,
            session_failures: Vec::new(),
            session_warnings: Vec::new(),
        });
    }

    let mut batch: Vec<NormalizedConversationSession> =
        Vec::with_capacity(STREAM_FLUSH_MAX_SESSIONS);
    let mut batch_turns = 0usize;
    let mut already_read_ids: HashSet<String> = HashSet::new();
    let mut session_failures = Vec::new();
    let mut session_warnings = Vec::new();
    let mut empty_session_count = 0usize;
    let mut legacy_cards_upgraded = 0usize;
    for (index, descriptor) in active.iter().enumerate() {
        super::external::ensure_read_not_cancelled(cancellation)?;
        if already_read_ids.contains(&descriptor.external_id) {
            on_progress(index + 1, active.len());
            continue;
        }
        let read_result = reader
            .read_session(
                Some(&descriptor.external_id),
                descriptor.source_locator.as_deref(),
            )
            .await;
        on_progress(index + 1, active.len());
        super::external::ensure_read_not_cancelled(cancellation)?;
        match read_result {
            Ok(result) => {
                legacy_cards_upgraded += result.legacy_cards_upgraded;
                for w in result.warnings {
                    session_warnings.push(SessionSyncWarning {
                        session_external_id: Some(descriptor.external_id.clone()),
                        code: "adapter_warning".to_string(),
                        message: sanitize_with_system_home(&w),
                    });
                }
                let skipped_reason = result
                    .skipped_sessions
                    .iter()
                    .find(|skip| skip.external_id == descriptor.external_id)
                    .map(|skip| skip.reason.clone());
                let read = result.sessions;
                if read.is_empty() {
                    empty_session_count += 1;
                    if let Some(reason) = skipped_reason {
                        if reason != "no_turns" {
                            session_warnings.push(SessionSyncWarning {
                                session_external_id: Some(descriptor.external_id.clone()),
                                code: "adapter_skipped_session".to_string(),
                                message: format!("adapter skipped session: {reason}"),
                            });
                        }
                    }
                    continue;
                }
                let read = match resolve_read_result(&adapter.id, descriptor, read) {
                    Ok(resolved) => resolved,
                    Err(failure) => {
                        empty_session_count += 1;
                        session_failures.push(failure);
                        continue;
                    }
                };
                for session in &read {
                    already_read_ids.insert(session.external_id.clone());
                    batch_turns += session.turns.len();
                }
                batch.extend(read);
                if batch.len() >= STREAM_FLUSH_MAX_SESSIONS || batch_turns >= STREAM_FLUSH_MAX_TURNS
                {
                    let flushed = std::mem::replace(
                        &mut batch,
                        Vec::with_capacity(STREAM_FLUSH_MAX_SESSIONS),
                    );
                    batch_turns = 0;
                    on_batch(flushed).await?;
                }
            }
            Err(InfraError::Cancelled(msg)) => {
                return Err(InfraError::Cancelled(msg));
            }
            Err(err) => {
                let err_str = err.to_string();
                let lower = err_str.to_ascii_lowercase();
                let (code, stage) = if lower.contains("timed out") || lower.contains("timeout") {
                    ("adapter_timeout", "read")
                } else if lower.contains("exit") || lower.contains("process") {
                    ("adapter_process_error", "adapter")
                } else {
                    ("adapter_error", "read")
                };
                session_failures.push(SessionSyncFailure {
                    session_external_id: descriptor.external_id.clone(),
                    stage: stage.to_string(),
                    error_code: code.to_string(),
                    error_message: sanitize_with_system_home(&err_str),
                    retryable: true,
                });
            }
        }
    }

    if !batch.is_empty() {
        on_batch(batch).await?;
    }

    let discovered_session_count = descriptors.len();
    let effective_active = active.len().saturating_sub(empty_session_count);
    Ok(ConversationSourceReadSummary {
        session_descriptors: descriptors,
        discovered_session_count,
        active_session_count: effective_active,
        skipped_session_count: discovered_session_count.saturating_sub(effective_active),
        legacy_cards_upgraded,
        incremental: true,
        session_failures,
        session_warnings,
    })
}

#[cfg(any(test, feature = "test-support"))]
pub async fn read_source_sessions_with_adapter(
    adapter: Option<&ConversationAdapter>,
    source: &ConversationStream,
) -> InfraResult<Vec<NormalizedConversationSession>> {
    read_source_sessions_with_adapter_with_settings(adapter, source, &serde_json::json!({})).await
}

#[cfg(any(test, feature = "test-support"))]
pub async fn read_source_sessions_incrementally_with_adapter(
    adapter: Option<&ConversationAdapter>,
    source: &ConversationStream,
    known_versions: &BTreeMap<String, String>,
) -> InfraResult<ConversationSourceReadResult> {
    read_source_sessions_incrementally_with_adapter_with_settings(
        adapter,
        source,
        known_versions,
        &serde_json::json!({}),
    )
    .await
}

/// 把一次定向读取的结果收口成"唯一根会话 + 它声明的内联子会话"。
///
/// 契约（ADR-0023）：
/// - 必须有且只有一个根会话，且根会话的版本令牌与发现阶段一致（读取期间被改写即失败重试）；
/// - 除根以外的条目必须是子代理会话；无关会话一律拒绝，不做"顺手入库"；
/// - 内联子会话没有独立业务指纹时，用 `父水线:subagent:<子身份>` 派生一个确定性令牌——
///   父文件没动则子会话绝不可能动，因此这个派生值天然可作为下一轮增量比较的凭据。
fn resolve_read_result(
    adapter_id: &str,
    descriptor: &ConversationSessionDescriptor,
    sessions: Vec<NormalizedConversationSession>,
) -> Result<Vec<NormalizedConversationSession>, SessionSyncFailure> {
    let mut seen = BTreeSet::new();
    let mut root_index = Vec::new();
    for (index, session) in sessions.iter().enumerate() {
        if !seen.insert(session.external_id.clone()) {
            return Err(validation_failure(
                descriptor,
                "session_duplicate",
                format!(
                    "conversation adapter {adapter_id} returned duplicate session {}",
                    session.external_id
                ),
            ));
        }
        if session.external_id == descriptor.external_id {
            root_index.push(index);
        }
    }
    let [root_index] = root_index.as_slice() else {
        return Err(validation_failure(
            descriptor,
            "session_mismatch",
            format!(
                "conversation adapter {adapter_id} returned {} root sessions for {}",
                root_index.len(),
                descriptor.external_id
            ),
        ));
    };

    let mut resolved = sessions;
    let derived_prefix = format!("{}:subagent:", descriptor.version_token);
    for (index, session) in resolved.iter_mut().enumerate() {
        if index == *root_index {
            if session.source_fingerprint.as_deref() != Some(&descriptor.version_token) {
                let actual = session.source_fingerprint.as_deref().unwrap_or("<none>");
                return Err(validation_failure(
                    descriptor,
                    "session_version_drift",
                    format!(
                        "session content no longer matches the discovered version (expected {}, got {})",
                        descriptor.version_token, actual
                    ),
                ));
            }
            continue;
        }
        if session.execution_origin.as_deref() != Some(SUBAGENT_EXECUTION_ORIGIN) {
            return Err(validation_failure(
                descriptor,
                "session_unrelated",
                format!(
                    "conversation adapter {adapter_id} returned unrelated session {} for {}",
                    session.external_id, descriptor.external_id
                ),
            ));
        }
        let child_token = format!("{derived_prefix}{}", session.external_id);
        let has_native_version = session
            .source_fingerprint
            .as_deref()
            .map(str::trim)
            .is_some_and(|value| !value.is_empty());
        if !has_native_version {
            // 内联子会话没有独立指纹：确定性继承父水线，杜绝"每轮必重导"的僵尸变动。
            // 有独立业务版本（例如子代理自己有落盘文件）时一律采信适配器给的原生令牌：
            // 那是另一个物理来源的水线，不可能也不应该等于父文件令牌。
            session.source_fingerprint = Some(child_token);
        }
    }
    Ok(resolved)
}

fn validation_failure(
    descriptor: &ConversationSessionDescriptor,
    code: &str,
    message: String,
) -> SessionSyncFailure {
    SessionSyncFailure {
        session_external_id: descriptor.external_id.clone(),
        stage: "validate".to_string(),
        error_code: code.to_string(),
        error_message: sanitize_with_system_home(&message),
        retryable: true,
    }
}

fn deduplicate_session_descriptors(
    descriptors: &[ConversationSessionDescriptor],
) -> InfraResult<Vec<ConversationSessionDescriptor>> {
    let mut seen = BTreeMap::<String, ConversationSessionDescriptor>::new();
    for descriptor in descriptors {
        if let Some(existing) = seen.get(&descriptor.external_id) {
            if existing.version_token != descriptor.version_token
                || existing.source_locator != descriptor.source_locator
            {
                return Err(InfraError::external(format!(
                    "conversation adapter returned conflicting descriptors for session {}",
                    descriptor.external_id
                )));
            }
            continue;
        }
        seen.insert(descriptor.external_id.clone(), descriptor.clone());
    }
    Ok(seen.into_values().collect())
}

fn select_active_session_descriptors(
    descriptors: &[ConversationSessionDescriptor],
    known_versions: &BTreeMap<String, String>,
) -> InfraResult<Vec<ConversationSessionDescriptor>> {
    let descriptors = deduplicate_session_descriptors(descriptors)?;
    let mut active_ids = BTreeSet::new();
    Ok(descriptors
        .into_iter()
        .filter(|descriptor| {
            let changed = known_versions
                .get(&descriptor.external_id)
                .is_none_or(|known| known != &descriptor.version_token);
            changed && active_ids.insert(descriptor.external_id.clone())
        })
        .collect())
}

fn sanitize_with_system_home(message: &str) -> String {
    let home_paths = asset_core::host::host_home_env_paths();
    let home_refs: Vec<&str> = home_paths.iter().map(String::as_str).collect();
    sanitize_sync_error_message(message, &home_refs)
}

#[cfg(test)]
#[path = "readers_tests.rs"]
mod tests;

use asset_core::contracts::{InfraError, InfraResult};
use chrono::Utc;

use crate::adapters::runner::types::{
    ExternalAdapterProgress, ExternalAdapterRunResult, ExternalAdapterValidationResult,
    DEFAULT_LIST_TIMEOUT_MS, DEFAULT_READ_TIMEOUT_MS, EXTERNAL_ADAPTER_PROTOCOL_VERSION,
};
use crate::model::{ConversationAdapter, ConversationStream};
use serde_json::json;
use serde_json::Value;
use std::time::Duration;

use super::external::{resolve_source_location_for_adapter, run_external_adapter_read_session};
use super::external_manifest::{
    source_config_value, validate_external_adapter_for_method, validate_external_adapter_manifest,
    validate_external_adapter_manifest_for_method,
};

pub type ExternalAdapterProgressListener =
    std::sync::Arc<dyn Fn(&ExternalAdapterProgress) + Send + Sync + 'static>;

/// One source sync shares runtime discovery/probing, not mutable adapter output.
/// Revalidate package contents on each call so mid-sync edits still invalidate trust.
pub struct ExternalAdapterSourceReader<'a> {
    adapter: &'a ConversationAdapter,
    source: &'a ConversationStream,
    content_hash: String,
    cached_validation: ExternalAdapterValidationResult,
    manifest_mtime: Option<std::time::SystemTime>,
    manifest_len: u64,
    executable_mtime: Option<std::time::SystemTime>,
    executable_len: Option<u64>,
    source_value: Value,
    cancellation: Option<&'a tokio_util::sync::CancellationToken>,
    progress_listener: Option<ExternalAdapterProgressListener>,
    shared_runtime_root: Option<std::path::PathBuf>,
    warm_session:
        tokio::sync::Mutex<Option<super::embedded_js::sync_session::EmbeddedJsSyncSession>>,
}

impl<'a> ExternalAdapterSourceReader<'a> {
    pub async fn new(
        adapter: &'a ConversationAdapter,
        source: &'a ConversationStream,
        settings: &Value,
        cancellation: Option<&'a tokio_util::sync::CancellationToken>,
    ) -> InfraResult<Self> {
        Self::new_for_method(adapter, source, "read_session", settings, cancellation).await
    }

    pub async fn new_for_method(
        adapter: &'a ConversationAdapter,
        source: &'a ConversationStream,
        method: &str,
        _settings: &Value,
        cancellation: Option<&'a tokio_util::sync::CancellationToken>,
    ) -> InfraResult<Self> {
        ensure_read_not_cancelled(cancellation)?;
        validate_external_adapter_for_method(adapter, source, method)?;
        let manifest_path = adapter
            .manifest_path
            .as_deref()
            .ok_or_else(|| InfraError::external("conversation adapter has no manifest"))?;
        let validation = validate_external_adapter_manifest(manifest_path)?;
        validate_external_adapter_manifest_for_method(adapter, &validation, method)?;
        let source_value = json!({
            "location": resolve_source_location_for_adapter(source)?,
            "config": source_config_value(source)?,
        });
        let (manifest_mtime, manifest_len) = std::fs::metadata(&validation.manifest_path)
            .ok()
            .map(|m| (m.modified().ok(), m.len()))
            .unwrap_or((None, 0));
        let (executable_mtime, executable_len) = std::fs::metadata(&validation.executable_path)
            .ok()
            .map(|m| (m.modified().ok(), Some(m.len())))
            .unwrap_or((None, None));
        Ok(Self {
            adapter,
            source,
            content_hash: validation.content_hash.clone(),
            cached_validation: validation,
            manifest_mtime,
            manifest_len,
            executable_mtime,
            executable_len,
            source_value,
            cancellation,
            progress_listener: None,
            shared_runtime_root: None,
            warm_session: tokio::sync::Mutex::new(None),
        })
    }

    pub(super) fn with_progress_listener(
        mut self,
        progress_listener: Option<ExternalAdapterProgressListener>,
    ) -> Self {
        self.progress_listener = progress_listener;
        self
    }

    pub(super) fn with_shared_runtime_root(
        mut self,
        shared_runtime_root: Option<std::path::PathBuf>,
    ) -> Self {
        self.shared_runtime_root = shared_runtime_root;
        self
    }

    pub(super) async fn discover(&self) -> InfraResult<Option<ExternalAdapterRunResult>> {
        if !self
            .adapter
            .capabilities
            .iter()
            .any(|cap| cap == "list_sessions")
        {
            return Ok(None);
        }
        let result = self
            .run(
                "list_sessions",
                json!({"cursor": null}),
                DEFAULT_LIST_TIMEOUT_MS,
            )
            .await?;
        Ok(result.snapshot_complete.then_some(result))
    }

    pub(super) async fn read(
        &self,
        session_id: Option<&str>,
    ) -> InfraResult<ExternalAdapterRunResult> {
        self.read_session(session_id, None).await
    }

    pub(super) async fn read_session(
        &self,
        session_id: Option<&str>,
        source_locator: Option<&str>,
    ) -> InfraResult<ExternalAdapterRunResult> {
        let mut params = json!({"session_id": session_id});
        if let Some(locator) = source_locator {
            params["source_locator"] = json!(locator);
        }
        self.run("read_session", params, DEFAULT_READ_TIMEOUT_MS)
            .await
    }

    pub async fn run(
        &self,
        method: &str,
        params: Value,
        timeout_ms: u64,
    ) -> InfraResult<ExternalAdapterRunResult> {
        ensure_read_not_cancelled(self.cancellation)?;
        validate_external_adapter_for_method(self.adapter, self.source, method)?;
        let is_modified = {
            let curr_manifest = std::fs::metadata(&self.cached_validation.manifest_path).ok();
            let curr_manifest_mtime = curr_manifest.as_ref().and_then(|m| m.modified().ok());
            let curr_manifest_len = curr_manifest.as_ref().map(|m| m.len()).unwrap_or(0);

            let curr_exec = std::fs::metadata(&self.cached_validation.executable_path).ok();
            let curr_exec_mtime = curr_exec.as_ref().and_then(|m| m.modified().ok());
            let curr_exec_len = curr_exec.as_ref().map(|m| m.len());

            curr_manifest_mtime != self.manifest_mtime
                || curr_manifest_len != self.manifest_len
                || curr_exec_mtime != self.executable_mtime
                || curr_exec_len != self.executable_len
        };
        let validation = if is_modified {
            let revalidated =
                validate_external_adapter_manifest(self.adapter.manifest_path.as_deref().unwrap())?;
            validate_external_adapter_manifest_for_method(self.adapter, &revalidated, method)?;
            if revalidated.content_hash != self.content_hash {
                return Err(InfraError::Conflict(
                    "conversation adapter changed during sync".to_string(),
                ));
            }
            revalidated
        } else {
            self.cached_validation.clone()
        };
        if method == "list_sessions" || method == "read_session" {
            let mut guard = self.warm_session.lock().await;
            if guard.is_none() {
                let manifest_dir = std::path::Path::new(&validation.manifest_path)
                    .parent()
                    .ok_or_else(|| {
                        InfraError::external("adapter manifest path has no parent directory")
                    })?
                    .to_path_buf();
                let entry = validation
                    .manifest
                    .runtime
                    .as_ref()
                    .map(|rt| rt.entry.clone())
                    .ok_or_else(|| {
                        InfraError::external("embedded_js manifest missing runtime entry")
                    })?;
                let (cleaning_dir, wrappers_dir) = match self.shared_runtime_root.as_deref() {
                    Some(root) => {
                        let cleaning = root.join(super::embedded_js::CLEANING_RUNTIME_DIR_NAME);
                        super::embedded_js::cleaning_runtime::ensure_cleaning_runtime_scripts_at(
                            &cleaning,
                        )?;
                        let wrappers = root
                            .join(super::embedded_js::wrappers_runtime::WRAPPERS_RUNTIME_DIR_NAME);
                        (Some(cleaning), Some(wrappers))
                    }
                    None => (None, None),
                };
                let config = super::embedded_js::sync_session::SyncSessionConfig {
                    manifest_dir,
                    entry,
                    manifest: validation.manifest.clone(),
                    source: self.source_value.clone(),
                    cleaning_dir,
                    wrappers_dir,
                    continuation_rules_override: None,
                    memory_limit_bytes: super::embedded_js::DEFAULT_MEMORY_LIMIT_BYTES,
                    max_stack_size_bytes: super::embedded_js::DEFAULT_MAX_STACK_SIZE_BYTES,
                    cancellation: self.cancellation.cloned(),
                    progress: self.progress_listener.clone(),
                };
                *guard =
                    Some(super::embedded_js::sync_session::EmbeddedJsSyncSession::spawn(config)?);
            }
            return guard
                .as_ref()
                .expect("warm session initialized")
                .call(
                    method.to_string(),
                    params,
                    Duration::from_millis(timeout_ms),
                )
                .await;
        }
        let request = json!({
            "protocol_version": EXTERNAL_ADAPTER_PROTOCOL_VERSION,
            "request_id": format!("sync-{}-{}", self.source.id, Utc::now().timestamp_millis()),
            "method": method,
            "source": self.source_value,
            "params": params,
        });
        super::external_manifest::run_embedded_js_from_validation_with_shared_root(
            &validation,
            method,
            request,
            Duration::from_millis(timeout_ms),
            self.cancellation,
            self.progress_listener.clone(),
            self.shared_runtime_root.as_deref(),
        )
        .await
    }
}

pub(super) fn ensure_read_not_cancelled(
    cancellation: Option<&tokio_util::sync::CancellationToken>,
) -> InfraResult<()> {
    if cancellation.is_some_and(tokio_util::sync::CancellationToken::is_cancelled) {
        return Err(InfraError::Cancelled(
            "conversation sync cancelled".to_string(),
        ));
    }
    Ok(())
}

pub(super) async fn read_external_adapter_sessions(
    adapter: &ConversationAdapter,
    source: &ConversationStream,
    settings: &Value,
) -> InfraResult<ExternalAdapterRunResult> {
    run_external_adapter_read_session(adapter, source, None, settings).await
}

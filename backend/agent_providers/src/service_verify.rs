//! Explicit, manual one-shot verification of a specific `(instance_id, model)` pair (#427).
//!
//! Runs exclusively when triggered by the user (never automatically during startup, status refresh,
//! or probing) and delegates the actual isolated `OneShot` turn to [`AssetCoreExecutionBridge`] so
//! instance leases, strict no-tool locking, approval refusal, session teardown, and scratch
//! cleanup all reuse the production execution seam.

use std::{
    sync::{Arc, Mutex},
    time::Instant,
};

use agent_contracts::{
    AgentExecutionCleanup, AgentExecutionLimits, AgentExecutionMode, AgentExecutionObserver,
    AgentExecutionPortError, AgentExecutionPurpose, AgentExecutionRequest, AgentExecutionTarget,
    DriverKind, ExecutionCancellation, ProviderInstanceId,
};
use serde::{Deserialize, Serialize};

use crate::{domain::ProviderInstanceRecord, error::ProviderServiceError};

use super::ProviderService;

const VERIFY_PROMPT: &str = "Reply with exactly OK.";
const VERIFY_TIMEOUT_MS: u64 = 45_000;
const VERIFY_MAX_TEXT_BYTES: usize = 8_192;
const VERIFY_PREVIEW_MAX_CHARS: usize = 160;

/// Lightweight summary returned by manual model verification and stored on ADR-0017 task results.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelVerificationResult {
    pub verified: bool,
    pub instance_id: String,
    pub requested_model: String,
    pub elapsed_ms: u64,
    pub response_preview: Option<String>,
    pub session_deleted: Option<bool>,
    pub error_code: Option<String>,
    pub diagnostic: Option<String>,
}

/// Validated pre-flight context produced by Stage 1 (`PROVIDER_MODEL_VERIFY_PREPARE`).
#[derive(Debug, Clone)]
pub struct PreparedModelVerification {
    pub instance_id: ProviderInstanceId,
    pub driver: DriverKind,
    pub requested_model: String,
    pub supports_ephemeral_session: bool,
    pub supports_native_session_delete: bool,
    record: ProviderInstanceRecord,
}

#[derive(Default)]
struct CleanupCaptureObserver {
    cleanup: Mutex<Option<AgentExecutionCleanup>>,
}

impl CleanupCaptureObserver {
    fn captured_session_deleted(&self) -> Option<bool> {
        self.cleanup
            .lock()
            .ok()
            .and_then(|guard| guard.as_ref().and_then(|cleanup| cleanup.session_deleted))
    }
}

impl AgentExecutionObserver for CleanupCaptureObserver {
    fn on_cleanup(&self, cleanup: AgentExecutionCleanup) {
        if let Ok(mut guard) = self.cleanup.lock() {
            *guard = Some(cleanup);
        }
    }
}

fn truncate_preview(raw: &str, max_chars: usize) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let mut chars = trimmed.chars();
    let preview: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        Some(format!("{preview}..."))
    } else {
        Some(preview)
    }
}

impl ProviderService {
    /// Stage 1: validates the enabled instance, registered adapter, requested model slug, and
    /// driver cleanup capabilities before opening an isolated session.
    ///
    /// A blank `requested_model` means「follow the instance default model」: the instance's
    /// configured default wins, then the default the last probe observed, then the first
    /// observed model. The resolved slug is echoed back verbatim on
    /// [`ModelVerificationResult::requested_model`].
    pub async fn prepare_model_verification(
        &self,
        instance_id: &ProviderInstanceId,
        requested_model: &str,
    ) -> Result<PreparedModelVerification, ProviderServiceError> {
        let record = self.get_instance(instance_id).await?;
        if !record.config.enabled {
            return Err(ProviderServiceError::invalid(format!(
                "disabled instance '{}' cannot be verified",
                instance_id
            )));
        }

        let model = match requested_model.trim() {
            "" => self
                .resolve_default_model_for_verification(&record)
                .await
                .ok_or_else(|| {
                    ProviderServiceError::invalid(format!(
                        "instance '{}' has no default model to verify; pass an explicit model slug",
                        instance_id
                    ))
                })?,
            explicit => explicit.to_string(),
        };

        let adapter = self.registry.get(&record.config.driver).ok_or_else(|| {
            ProviderServiceError::Invalid {
                message: format!(
                    "adapter for driver '{}' is unavailable",
                    record.config.driver
                ),
            }
        })?;
        let effective = self.effective_instance_config(&record).await?;
        let caps = adapter.capabilities(&effective).await.unwrap_or_default();

        Ok(PreparedModelVerification {
            instance_id: record.config.instance_id.clone(),
            driver: record.config.driver.clone(),
            requested_model: model,
            supports_ephemeral_session: caps.supports_ephemeral_session,
            supports_native_session_delete: caps.supports_native_session_delete,
            record,
        })
    }

    /// Resolves the model a「跟随实例默认模型」verification must use.
    ///
    /// Pure control-plane read: the persisted default first, then the default the last probe
    /// observed, then the first observed model. Returns `None` when nothing is known.
    async fn resolve_default_model_for_verification(
        &self,
        record: &ProviderInstanceRecord,
    ) -> Option<String> {
        if let Some(configured) = record
            .config
            .default_model
            .as_deref()
            .map(str::trim)
            .filter(|model| !model.is_empty())
        {
            return Some(configured.to_string());
        }
        let snapshot = self
            .status_snapshot(&record.config.instance_id)
            .await
            .ok()?;
        snapshot
            .models
            .iter()
            .find(|model| model.is_default)
            .or_else(|| snapshot.models.first())
            .map(|model| model.slug.clone())
            .filter(|slug| !slug.trim().is_empty())
    }

    /// Stage 2: runs one isolated `OneShot` verification turn with strict no-tool safety locking
    /// and deterministic teardown.
    pub async fn execute_model_verification(
        self: &Arc<Self>,
        prepared: PreparedModelVerification,
    ) -> ModelVerificationResult {
        self.execute_model_verification_with_cancellation(
            prepared,
            ExecutionCancellation::default(),
        )
        .await
    }

    /// Stage 2 with caller cancellation token so task cancellation aborts an in-flight turn.
    pub async fn execute_model_verification_with_cancellation(
        self: &Arc<Self>,
        prepared: PreparedModelVerification,
        cancellation: ExecutionCancellation,
    ) -> ModelVerificationResult {
        let started = Instant::now();
        let observer = Arc::new(CleanupCaptureObserver::default());
        let observer_dyn: Arc<dyn AgentExecutionObserver> = observer.clone();

        let request = AgentExecutionRequest {
            execution_id: format!("verify-{}", uuid::Uuid::new_v4()),
            target: AgentExecutionTarget::for_instance(prepared.instance_id.clone())
                .with_model(Some(prepared.requested_model.clone())),
            purpose: AgentExecutionPurpose::ConnectionTest,
            mode: AgentExecutionMode::OneShot,
            prompt: VERIFY_PROMPT.to_string(),
            tenant_id: None,
            limits: AgentExecutionLimits {
                total_timeout_ms: VERIFY_TIMEOUT_MS,
                text_bytes: VERIFY_MAX_TEXT_BYTES,
            },
            recall_tools: None,
            cancellation,
            observer: Some(observer_dyn),
        };

        let bridge = self.execution_bridge();
        let outcome = bridge
            .execute_one_shot_for_verification(prepared.record, request)
            .await;
        let fallback_elapsed = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
        let session_deleted = observer.captured_session_deleted();

        match outcome {
            Ok(response) => ModelVerificationResult {
                verified: true,
                instance_id: prepared.instance_id.to_string(),
                requested_model: prepared.requested_model,
                elapsed_ms: response.elapsed_ms,
                response_preview: truncate_preview(&response.text, VERIFY_PREVIEW_MAX_CHARS),
                session_deleted,
                error_code: None,
                diagnostic: None,
            },
            Err(error) => {
                let error_code = match &error {
                    AgentExecutionPortError::Timeout { .. } => "verification_timeout".to_string(),
                    other => other.code().to_string(),
                };
                ModelVerificationResult {
                    verified: false,
                    instance_id: prepared.instance_id.to_string(),
                    requested_model: prepared.requested_model,
                    elapsed_ms: fallback_elapsed,
                    response_preview: None,
                    session_deleted,
                    error_code: Some(error_code),
                    diagnostic: Some(error.to_string()),
                }
            }
        }
    }
}

#[cfg(test)]
#[path = "service_verify_tests.rs"]
mod tests;

//! [`ProviderAdapter`] implementation for [`DirectHttpDriver`].

use std::collections::BTreeSet;

use agent_contracts::{
    CapabilityProbe, CapabilityProbeState, DriverKind, InferenceEvent, InferenceEventStream,
    InferenceRequest, InferenceResponse, InferenceWireApi, ModelDescriptor, ProbeMode,
    ProviderAdapter, ProviderAuthStatus, ProviderCapabilities, ProviderError, ProviderHealthState,
    ProviderInstanceConfig, ProviderStatusSnapshot,
};
use async_trait::async_trait;
use chrono::Utc;
use futures::StreamExt;

use super::{
    config::DirectHttpConfig,
    http_errors::{map_http_status_error, map_reqwest_error},
    openai_chat::run_chat_stream,
    openai_responses::run_responses_stream,
};

const MODELS_PROBE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(20);

/// First-class stateless OpenAI-family Direct HTTP API driver.
#[derive(Clone, Debug)]
pub struct DirectHttpDriver {
    client: reqwest::Client,
}

impl Default for DirectHttpDriver {
    fn default() -> Self {
        Self::new()
    }
}

impl DirectHttpDriver {
    /// Creates a new [`DirectHttpDriver`] with a shared HTTP client pool.
    pub fn new() -> Self {
        let client = reqwest::Client::builder()
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        Self { client }
    }

    /// Honest declarative capabilities for a stateless Direct HTTP API endpoint.
    ///
    /// Agent session, resume, MCP, and interactive approval capabilities stay strictly `false`.
    pub fn declared_capabilities(probe_state: CapabilityProbeState) -> ProviderCapabilities {
        ProviderCapabilities {
            supports_text_generation: true,
            supports_stateless_inference: true,
            supports_native_system_instruction: true,
            // Conservative default: third-party OpenAI-compatible gateways often reject
            // strict `json_schema` with HTTP 400 until confirmed per-instance/per-model.
            supports_native_structured_output: false,
            supports_ephemeral_session: true,
            supports_streaming: true,
            supports_turn_token_usage: true,
            supports_agent_session: false,
            probe_state,
            ..ProviderCapabilities::default()
        }
    }

    async fn fetch_models(
        &self,
        config: &DirectHttpConfig,
    ) -> Result<Vec<ModelDescriptor>, ProviderError> {
        let url = config.endpoint("/models");
        let mut builder = self.client.get(&url).timeout(MODELS_PROBE_TIMEOUT);
        if let Some(key) = config.api_key.as_deref() {
            builder = builder.bearer_auth(key);
        }
        let response = builder
            .send()
            .await
            .map_err(|e| map_reqwest_error("list_models", e))?;
        let status = response.status();
        let headers = response.headers().clone();
        if !status.is_success() {
            let body = response.text().await.unwrap_or_default();
            return Err(map_http_status_error(
                "list_models",
                status,
                &headers,
                &body,
            ));
        }
        let payload: serde_json::Value =
            response.json().await.map_err(|e| ProviderError::Protocol {
                operation: "list_models".to_string(),
                message: format!("invalid /models JSON payload: {e}"),
                retryable: false,
            })?;
        let mut seen = BTreeSet::new();
        let items = payload
            .get("data")
            .and_then(|v| v.as_array())
            .ok_or_else(|| ProviderError::Protocol {
                operation: "list_models".to_string(),
                message: "GET /models response missing 'data' array".to_string(),
                retryable: false,
            })?;
        for entry in items {
            if let Some(id) = entry.get("id").and_then(|v| v.as_str()) {
                let trimmed = id.trim();
                if !trimmed.is_empty() {
                    seen.insert(trimmed.to_string());
                }
            }
        }
        if seen.is_empty() {
            return Err(ProviderError::Protocol {
                operation: "list_models".to_string(),
                message: "GET /models returned zero models".to_string(),
                retryable: false,
            });
        }
        Ok(seen
            .into_iter()
            .map(|id| ModelDescriptor::simple(id.clone(), id))
            .collect())
    }
}

fn error_snapshot_from(
    config: &ProviderInstanceConfig,
    error: &ProviderError,
) -> ProviderStatusSnapshot {
    let is_auth = matches!(error, ProviderError::AuthRequired { .. });
    let cooldown_until = error.resets_at();
    ProviderStatusSnapshot {
        instance_id: config.instance_id.clone(),
        driver: DriverKind::DirectHttp,
        display_name: config.display_name.clone(),
        enabled: config.enabled,
        installed: true,
        available: false,
        state: ProviderHealthState::Error,
        auth_status: if is_auth {
            ProviderAuthStatus::Unauthenticated
        } else {
            ProviderAuthStatus::Unknown
        },
        account_identifier: config.account_identifier.clone(),
        version: None,
        probed_version: None,
        probed_config_fingerprint: None,
        capabilities: DirectHttpDriver::declared_capabilities(CapabilityProbeState::Unprobed),
        models: Vec::new(),
        models_retained: false,
        usage_limits: None,
        checked_at: Utc::now(),
        error_code: Some(error.error_code().to_string()),
        message: Some(error.to_string()),
        retryable: Some(error.is_retryable()),
        cooldown_until,
        model_verifications: Default::default(),
        last_probe_session: None,
    }
}

#[async_trait]
impl ProviderAdapter for DirectHttpDriver {
    fn driver_kind(&self) -> DriverKind {
        DriverKind::DirectHttp
    }

    async fn capabilities(
        &self,
        _config: &ProviderInstanceConfig,
    ) -> Result<ProviderCapabilities, ProviderError> {
        Ok(Self::declared_capabilities(CapabilityProbeState::Unprobed))
    }

    async fn probe_capabilities(
        &self,
        config: &ProviderInstanceConfig,
    ) -> Result<CapabilityProbe, ProviderError> {
        let parsed = DirectHttpConfig::from_instance_config(config)?;
        let _ = self.fetch_models(&parsed).await?;
        Ok(CapabilityProbe {
            capabilities: Self::declared_capabilities(CapabilityProbeState::Confirmed),
            probed_version: Some(parsed.wire_api.as_str().to_string()),
            auth_method: Some(if parsed.api_key.is_some() {
                "api_key".to_string()
            } else {
                "none".to_string()
            }),
        })
    }

    async fn probe_status(
        &self,
        config: &ProviderInstanceConfig,
        mode: ProbeMode,
    ) -> Result<ProviderStatusSnapshot, ProviderError> {
        if !config.enabled {
            return Ok(ProviderStatusSnapshot {
                instance_id: config.instance_id.clone(),
                driver: DriverKind::DirectHttp,
                display_name: config.display_name.clone(),
                enabled: false,
                installed: true,
                available: false,
                state: ProviderHealthState::Disabled,
                auth_status: ProviderAuthStatus::Unknown,
                account_identifier: config.account_identifier.clone(),
                version: None,
                probed_version: None,
                probed_config_fingerprint: None,
                capabilities: Self::declared_capabilities(CapabilityProbeState::Unprobed),
                models: Vec::new(),
                models_retained: false,
                usage_limits: None,
                checked_at: Utc::now(),
                error_code: None,
                message: None,
                retryable: None,
                cooldown_until: None,
                model_verifications: Default::default(),
                last_probe_session: None,
            });
        }
        let parsed = match DirectHttpConfig::from_instance_config(config) {
            Ok(parsed) => parsed,
            Err(error) => return Ok(error_snapshot_from(config, &error)),
        };

        if mode == ProbeMode::Passive {
            return Ok(ProviderStatusSnapshot {
                instance_id: config.instance_id.clone(),
                driver: DriverKind::DirectHttp,
                display_name: config.display_name.clone(),
                enabled: true,
                installed: true,
                available: true,
                state: ProviderHealthState::Warning,
                auth_status: ProviderAuthStatus::Unknown,
                account_identifier: config.account_identifier.clone(),
                version: Some(parsed.wire_api.as_str().to_string()),
                probed_version: None,
                probed_config_fingerprint: None,
                capabilities: Self::declared_capabilities(CapabilityProbeState::Unprobed),
                models: Vec::new(),
                models_retained: false,
                usage_limits: None,
                checked_at: Utc::now(),
                error_code: None,
                message: None,
                retryable: None,
                cooldown_until: None,
                model_verifications: Default::default(),
                last_probe_session: None,
            });
        }

        match self.fetch_models(&parsed).await {
            Ok(models) => Ok(ProviderStatusSnapshot {
                instance_id: config.instance_id.clone(),
                driver: DriverKind::DirectHttp,
                display_name: config.display_name.clone(),
                enabled: true,
                installed: true,
                available: true,
                state: ProviderHealthState::Ready,
                auth_status: ProviderAuthStatus::Authenticated,
                account_identifier: config.account_identifier.clone(),
                version: Some(parsed.wire_api.as_str().to_string()),
                probed_version: Some(parsed.wire_api.as_str().to_string()),
                probed_config_fingerprint: None,
                capabilities: Self::declared_capabilities(CapabilityProbeState::Confirmed),
                models,
                models_retained: false,
                usage_limits: None,
                checked_at: Utc::now(),
                error_code: None,
                message: None,
                retryable: None,
                cooldown_until: None,
                model_verifications: Default::default(),
                last_probe_session: None,
            }),
            Err(error) => Ok(error_snapshot_from(config, &error)),
        }
    }

    async fn discover_models(
        &self,
        config: &ProviderInstanceConfig,
    ) -> Result<Vec<ModelDescriptor>, ProviderError> {
        let parsed = DirectHttpConfig::from_instance_config(config)?;
        self.fetch_models(&parsed).await
    }

    async fn run_inference(
        &self,
        input: InferenceRequest,
    ) -> Result<InferenceResponse, ProviderError> {
        let mut stream = self.run_inference_stream(input).await?;
        let mut text = String::new();
        let mut reasoning = String::new();
        while let Some(item) = stream.next().await {
            match item? {
                InferenceEvent::TextDelta { text: delta } => text.push_str(&delta),
                InferenceEvent::ReasoningDelta { text: delta } => reasoning.push_str(&delta),
                InferenceEvent::Completed(mut resp) => {
                    if resp.text.is_empty() {
                        resp.text = text;
                    }
                    if resp.reasoning.is_none() && !reasoning.is_empty() {
                        resp.reasoning = Some(reasoning);
                    }
                    return Ok(resp);
                }
            }
        }
        Err(ProviderError::Protocol {
            operation: "direct_http_inference".to_string(),
            message: "stream ended without completion".to_string(),
            retryable: true,
        })
    }

    async fn run_inference_stream(
        &self,
        input: InferenceRequest,
    ) -> Result<InferenceEventStream, ProviderError> {
        let parsed = DirectHttpConfig::from_instance_config(&input.instance_config)?;
        match parsed.wire_api {
            InferenceWireApi::OpenAiChatCompletions => {
                run_chat_stream(&self.client, &parsed, input).await
            }
            InferenceWireApi::OpenAiResponses => {
                run_responses_stream(&self.client, &parsed, input).await
            }
        }
    }
}

#[cfg(test)]
#[path = "driver_tests.rs"]
mod tests;

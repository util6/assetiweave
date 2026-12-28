//! Stateless inference dispatch path for [`crate::execution_bridge`].
//!
//! Selected purely from the adapter's capability contract
//! (`capabilities.supports_stateless_inference`), never by branching on `DriverKind`.
//! Zero scratch workspace and zero subprocess are created on this path.

use std::time::Instant;

use agent_contracts::{
    is_default_model_sentinel, AgentExecutionObserver, AgentExecutionPhase,
    AgentExecutionPortError, AgentExecutionRequest, AgentExecutionResponse, AgentExecutionTarget,
    DriverKind, ExecutionRouteTarget, InferenceEvent, InferenceInput, InferenceMessage,
    InferenceRequest, InferenceResponseFormat, InferenceStopReason, ModelSelection,
    ProviderAdapter, ProviderCapabilities, ProviderError, ProviderEvent, ProviderInstanceId,
    StructuredOutputMode, TurnId,
};
use futures_util::StreamExt;

use crate::{
    domain::ProviderInstanceRecord,
    execution_bridge_support::{elapsed_ms, notify_phase, port_contract_error, port_error},
};

use super::AssetCoreExecutionBridge;

impl AssetCoreExecutionBridge {
    pub(super) async fn resolve_target(
        &self,
        target: &AgentExecutionTarget,
    ) -> Result<ProviderInstanceRecord, AgentExecutionPortError> {
        if let Some(route) = target.route_target.as_ref() {
            match route {
                ExecutionRouteTarget::SingleInstance(instance_id) => {
                    if let Some(record) = self.fetch_instance(instance_id).await? {
                        if record.config.enabled {
                            return Ok(record);
                        }
                    }
                    // `for_legacy_agent("codex")` populates both `route_target` and
                    // `legacy_agent_id`; only explicit instance/route targets fail immediately.
                    if target.legacy_agent_id.is_none() {
                        return Err(AgentExecutionPortError::AgentNotFound {
                            target: instance_id.to_string(),
                        });
                    }
                }
                ExecutionRouteTarget::FailoverPool(_pool_id) => {
                    return Err(AgentExecutionPortError::UnsupportedCapability {
                        purpose: "failover_pool".to_string(),
                        missing: vec!["failover_pool_routing".to_string()],
                        unconfirmed: false,
                    });
                }
            }
        }
        if let Some(instance_id) = target.provider_instance_id.as_ref() {
            if let Some(record) = self.fetch_instance(instance_id).await? {
                if record.config.enabled {
                    return Ok(record);
                }
            }
        }

        if let Some(legacy) = target.legacy_agent_id.as_deref() {
            if let Ok(instance_id) = ProviderInstanceId::parse(legacy) {
                if let Some(record) = self.fetch_instance(&instance_id).await? {
                    if record.config.enabled {
                        return Ok(record);
                    }
                }
            }
            if let Ok(driver) = DriverKind::parse(legacy) {
                if let Ok(Some(default_id)) = self
                    .service
                    .resolve_driver_default_instance_id(&driver)
                    .await
                {
                    if let Some(record) = self.fetch_instance(&default_id).await? {
                        if record.config.enabled {
                            return Ok(record);
                        }
                    }
                }
                let instances = self.service.list_instances().await.map_err(port_error)?;
                let mut first_enabled = None;
                for record in instances
                    .into_iter()
                    .filter(|record| record.config.driver == driver && record.config.enabled)
                {
                    if first_enabled.is_none() {
                        first_enabled = Some(record.clone());
                    }
                    let cached = self
                        .service
                        .cached_status(&record.config.instance_id)
                        .await
                        .map_err(port_error)?;
                    if cached.is_some_and(|snapshot| snapshot.available) {
                        return Ok(record);
                    }
                }
                if let Some(record) = first_enabled {
                    return Ok(record);
                }
            }
        }

        Err(AgentExecutionPortError::AgentNotFound {
            target: target
                .preferred_target_id()
                .unwrap_or("unknown")
                .to_string(),
        })
    }

    /// Resolves a concrete model slug for stateless inference (never sends `"Default"`).
    pub(super) async fn resolve_concrete_inference_model(
        &self,
        record: &ProviderInstanceRecord,
        selection: &ModelSelection,
    ) -> Result<String, AgentExecutionPortError> {
        let candidate = selection.model.trim();
        if !candidate.is_empty() && !is_default_model_sentinel(candidate) {
            return Ok(candidate.to_string());
        }
        if let Ok(Some(snapshot)) = self.service.cached_status(&record.config.instance_id).await {
            let prefs = self
                .service
                .model_preferences(&record.config.instance_id)
                .await
                .unwrap_or_default();
            let first = snapshot
                .models
                .into_iter()
                .find(|m| !prefs.models.iter().any(|p| p.slug == m.slug && p.hidden))
                .map(|m| m.slug);
            if let Some(slug) = first.filter(|s| !s.trim().is_empty()) {
                return Ok(slug);
            }
        }
        Err(AgentExecutionPortError::Provider(
            ProviderError::Validation {
                message: format!(
                    "instance '{}' requires a concrete model slug for stateless inference",
                    record.config.instance_id
                ),
            },
        ))
    }

    /// Executes one stateless inference request directly through `adapter.run_inference_stream`.
    #[allow(clippy::too_many_arguments)]
    pub(super) async fn run_stateless_inference(
        &self,
        adapter: &dyn ProviderAdapter,
        effective_config: agent_contracts::ProviderInstanceConfig,
        record: &ProviderInstanceRecord,
        declared: &ProviderCapabilities,
        request: &AgentExecutionRequest,
        selection: ModelSelection,
        thread_id: agent_contracts::ThreadId,
        observer: Option<&dyn AgentExecutionObserver>,
        started: Instant,
    ) -> Result<AgentExecutionResponse, AgentExecutionPortError> {
        let model = self
            .resolve_concrete_inference_model(record, &selection)
            .await?;
        let turn_id =
            TurnId::parse(format!("turn-{}", uuid::Uuid::new_v4())).map_err(port_contract_error)?;
        notify_phase(observer, AgentExecutionPhase::Prompting);

        let mut input = match request.structured_input.clone() {
            Some(mut structured) => {
                if structured.messages.is_empty() && !request.prompt.trim().is_empty() {
                    structured
                        .messages
                        .push(InferenceMessage::user_text(&request.prompt));
                }
                structured
            }
            None => InferenceInput::user_text(&request.prompt),
        };

        let cached_model = self
            .service
            .cached_status(&record.config.instance_id)
            .await
            .ok()
            .flatten()
            .and_then(|snapshot| {
                snapshot
                    .models
                    .into_iter()
                    .find(|entry| entry.slug == model)
            });
        let effective_native_json_schema = cached_model
            .as_ref()
            .and_then(|entry| entry.structured_json_schema)
            .unwrap_or(declared.supports_native_structured_output);
        if cached_model.as_ref().and_then(|entry| entry.temperature) == Some(false) {
            input.temperature = None;
        }

        let structured_output_mode = match input.response_format.as_ref() {
            None | Some(InferenceResponseFormat::Text) => StructuredOutputMode::PlainText,
            Some(InferenceResponseFormat::JsonObject) => {
                if declared.supports_native_structured_output {
                    StructuredOutputMode::NativeJsonObject
                } else {
                    input.response_format = None;
                    StructuredOutputMode::PromptJsonFallback
                }
            }
            Some(InferenceResponseFormat::JsonSchema { .. }) => {
                if effective_native_json_schema {
                    StructuredOutputMode::NativeJsonSchema
                } else {
                    input.response_format = None;
                    StructuredOutputMode::PromptJsonFallback
                }
            }
        };

        let inference_req = InferenceRequest {
            instance_config: effective_config,
            model: model.clone(),
            input,
            timeout_ms: request.limits.total_timeout_ms,
            cancellation: request.cancellation.clone(),
        };

        let mut stream = adapter
            .run_inference_stream(inference_req)
            .await
            .map_err(AgentExecutionPortError::Provider)?;
        let mut text = String::new();
        let mut usage = None;
        let mut resolved_model = Some(model);
        let mut stop_reason = InferenceStopReason::Stop;

        while let Some(item) = stream.next().await {
            if request.cancellation.is_cancelled() {
                return Err(AgentExecutionPortError::Cancelled {
                    message: "execution cancelled".to_string(),
                });
            }
            match item.map_err(AgentExecutionPortError::Provider)? {
                InferenceEvent::TextDelta { text: delta } => {
                    text.push_str(&delta);
                    if text.len() > request.limits.text_bytes {
                        return Err(AgentExecutionPortError::OutputLimit {
                            limit: request.limits.text_bytes,
                        });
                    }
                    if let Some(obs) = observer {
                        obs.on_event(&ProviderEvent::TextDelta {
                            thread_id: thread_id.clone(),
                            turn_id: turn_id.clone(),
                            item_id: None,
                            message_id: None,
                            delta,
                        });
                    }
                }
                InferenceEvent::ReasoningDelta { .. } => {}
                InferenceEvent::Completed(resp) => {
                    if !resp.text.is_empty() {
                        text = resp.text;
                    }
                    if text.len() > request.limits.text_bytes {
                        return Err(AgentExecutionPortError::OutputLimit {
                            limit: request.limits.text_bytes,
                        });
                    }
                    usage = resp.usage;
                    stop_reason = resp.stop_reason;
                    if resp.model.is_some() {
                        resolved_model = resp.model;
                    }
                }
            }
        }

        if text.trim().is_empty() {
            return Err(AgentExecutionPortError::EmptyOutput {
                message: "stateless inference returned empty output".to_string(),
            });
        }

        Ok(AgentExecutionResponse {
            text,
            resolved_instance_id: Some(record.config.instance_id.clone()),
            resolved_agent_id: record.config.instance_id.to_string(),
            protocol: record.config.driver.as_str().to_string(),
            requested_model: resolved_model,
            elapsed_ms: elapsed_ms(started),
            replay_text: None,
            usage,
            stop_reason: Some(stop_reason),
            structured_output_mode: Some(structured_output_mode),
        })
    }
}

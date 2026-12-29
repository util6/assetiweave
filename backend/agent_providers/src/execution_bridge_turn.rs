//! Drives a single provider turn: starts it, streams events and maps the
//! terminal status into a [`TurnOutcome`].
//!
//! Extracted into a child module of `execution_bridge` for file size so the
//! bridge module stays focused on target resolution, session lifecycle and the
//! `AgentExecutionPort` surface. It remains an inherent method on
//! [`AssetCoreExecutionBridge`] and can read its private shutdown flag.

use std::{sync::atomic::Ordering, time::Duration};

use agent_contracts::{
    provider::InteractionMode, AgentExecutionObserver, AgentExecutionPhase,
    AgentExecutionPortError, AgentExecutionRequest, ApprovalDecision, ApprovalHookAction,
    MessageId, ModelSelection, PromptPackInput, PromptPacker, ProviderEvent, ProviderSession,
    ProviderThreadBinding, ProviderTurnId, RuntimeRequestResponse, StandardPromptPacker,
    StartTurnRequest, ThreadId, TurnId, TurnMessageInput, TurnTerminalStatus, TurnUsage,
};
use futures_util::StreamExt;

use crate::execution_bridge_support::{interrupt_if_possible, notify_phase, port_contract_error};

use super::{AssetCoreExecutionBridge, TurnOutcome, TurnTracker, EXECUTION_PERMISSION_MODE};

impl AssetCoreExecutionBridge {
    /// Runs one turn and streams its events.
    ///
    /// `tracker` is written as soon as the provider reports a turn id and marked settled when a
    /// terminal event arrives, so the caller can decide whether teardown still has to cancel.
    /// `ephemeral` selects the no-tool lock: a stateless one-shot task must never run a tool.
    #[allow(clippy::too_many_arguments)]
    pub(super) async fn drive_turn(
        &self,
        request: &AgentExecutionRequest,
        session: &dyn ProviderSession,
        binding: &ProviderThreadBinding,
        thread_id: ThreadId,
        selection: &ModelSelection,
        ephemeral: bool,
        is_followup_turn: bool,
        tracker: &mut TurnTracker,
        observer: Option<&dyn AgentExecutionObserver>,
    ) -> Result<TurnOutcome, AgentExecutionPortError> {
        if self.cancelled.load(Ordering::Acquire) || request.cancellation.is_cancelled() {
            return Err(AgentExecutionPortError::Cancelled {
                message: "execution cancelled before start".to_string(),
            });
        }

        let turn_id =
            TurnId::parse(format!("turn-{}", uuid::Uuid::new_v4())).map_err(port_contract_error)?;
        let message_id = MessageId::parse(format!("msg-{}", uuid::Uuid::new_v4()))
            .map_err(port_contract_error)?;
        let raw_user_input = render_turn_prompt(request, is_followup_turn);
        let packed = StandardPromptPacker.pack(&PromptPackInput {
            raw_user_input,
            interaction_mode: InteractionMode::Default,
            handoff_context: None,
            app_context: Vec::new(),
        });
        notify_phase(observer, AgentExecutionPhase::Prompting);
        let mut stream = session.subscribe_events();
        session
            .start_turn(StartTurnRequest {
                thread_id: thread_id.clone(),
                turn_id: turn_id.clone(),
                binding: binding.clone(),
                message: TurnMessageInput {
                    message_id,
                    packed_prompt: packed,
                    attachments: Vec::new(),
                },
                model_selection: selection.clone(),
                permission_mode: EXECUTION_PERMISSION_MODE,
                interaction_mode: InteractionMode::Default,
                resume: false,
                continuation: false,
            })
            .await
            .map_err(AgentExecutionPortError::Provider)?;
        let mut text = String::new();
        let mut usage: Option<TurnUsage> = None;
        let mut provider_turn_id: Option<ProviderTurnId> = None;
        let mut terminal: Option<(
            TurnTerminalStatus,
            Option<agent_contracts::ProviderError>,
            bool,
        )> = None;
        let mut interactive_failure: Option<String> = None;
        let no_tool_lock = ephemeral && request.approval_hook.is_none();
        let deadline = tokio::time::sleep(Duration::from_millis(
            request.limits.total_timeout_ms.max(1),
        ));
        tokio::pin!(deadline);

        while terminal.is_none() && interactive_failure.is_none() {
            if self.cancelled.load(Ordering::Acquire) {
                interrupt_if_possible(session, binding, provider_turn_id.as_ref()).await;
                return Err(AgentExecutionPortError::Cancelled {
                    message: "control plane shutting down".to_string(),
                });
            }
            tokio::select! {
                _ = request.cancellation.cancelled() => {
                    interrupt_if_possible(session, binding, provider_turn_id.as_ref()).await;
                    return Err(AgentExecutionPortError::Cancelled {
                        message: "execution cancelled".to_string(),
                    });
                }
                _ = &mut deadline => {
                    interrupt_if_possible(session, binding, provider_turn_id.as_ref()).await;
                    return Err(AgentExecutionPortError::Timeout {
                        message: format!("execution exceeded {} ms", request.limits.total_timeout_ms),
                    });
                }
                item = stream.next() => {
                    match item {
                        Some(Ok(event)) => {
                            if let Some(observer) = observer {
                                observer.on_event(&event);
                            }
                            match event {
                                ProviderEvent::TurnStarted { provider_turn_id: id, .. } => {
                                    provider_turn_id = id.clone();
                                    tracker.provider_turn_id = id;
                                }
                                ProviderEvent::TextDelta { delta, .. } => {
                                    text.push_str(&delta);
                                    if text.len() > request.limits.text_bytes {
                                        interrupt_if_possible(session, binding, provider_turn_id.as_ref()).await;
                                        return Err(AgentExecutionPortError::OutputLimit { limit: request.limits.text_bytes });
                                    }
                                }
                                ProviderEvent::TextCompleted { full_text, .. } => {
                                    text = full_text;
                                    if text.len() > request.limits.text_bytes {
                                        interrupt_if_possible(session, binding, provider_turn_id.as_ref()).await;
                                        return Err(AgentExecutionPortError::OutputLimit { limit: request.limits.text_bytes });
                                    }
                                }
                                ProviderEvent::TurnUsageReported { usage: reported, .. } => {
                                    usage = Some(reported);
                                }
                                ProviderEvent::TurnTerminal { status, error, thread_reusable, .. } => {
                                    terminal = Some((status, error, thread_reusable));
                                    tracker.settled = true;
                                }
                                // Safety lock ②: a stateless ephemeral task without an explicit
                                // approval hook must never produce a tool side effect.
                                ProviderEvent::ToolCallStarted { .. }
                                | ProviderEvent::ToolCallOutputDelta { .. }
                                | ProviderEvent::ToolCallCompleted { .. }
                                    if no_tool_lock =>
                                {
                                    interrupt_if_possible(session, binding, provider_turn_id.as_ref()).await;
                                    return Err(AgentExecutionPortError::ExecutionFailed {
                                        code: "tool_call_denied".to_string(),
                                        message: "the agent attempted a tool call during a stateless one-shot execution".to_string(),
                                        retryable: false,
                                    });
                                }
                                ref approval_event @ ProviderEvent::ApprovalRequested {
                                    ref request_id,
                                    kind,
                                    ref options,
                                    ..
                                } => {
                                    let mut failure_message = format!(
                                        "provider requested interactive approval: {kind:?}"
                                    );
                                    if let Some(hook) = request.approval_hook.as_ref().filter(|_| !no_tool_lock) {
                                        match hook.handle_approval(approval_event).await {
                                            Some(ApprovalHookAction::Accept(
                                                accepted @ (ApprovalDecision::Accept
                                                | ApprovalDecision::AcceptForSession
                                                | ApprovalDecision::AcceptAlways),
                                            )) => {
                                                let matched_option = if options.is_empty() {
                                                    Some(None)
                                                } else {
                                                    options
                                                        .iter()
                                                        .find(|opt| opt.decision == accepted)
                                                        .map(|opt| Some(opt.option_id.clone()))
                                                };
                                                if let Some(option_id) = matched_option {
                                                    let _ = session
                                                        .respond_runtime_request(
                                                            RuntimeRequestResponse {
                                                                request_id: request_id.clone(),
                                                                decision: Some(accepted),
                                                                option_id,
                                                                feedback: None,
                                                                answers: None,
                                                            },
                                                        )
                                                        .await;
                                                    continue;
                                                }
                                            }
                                            Some(ApprovalHookAction::SoftDecline { feedback }) => {
                                                let _ = session
                                                    .respond_runtime_request(
                                                        RuntimeRequestResponse {
                                                            request_id: request_id.clone(),
                                                            decision: Some(
                                                                ApprovalDecision::Decline,
                                                            ),
                                                            option_id: None,
                                                            feedback: Some(feedback),
                                                            answers: None,
                                                        },
                                                    )
                                                    .await;
                                                continue;
                                            }
                                            Some(ApprovalHookAction::Abort { reason }) => {
                                                failure_message = reason;
                                            }
                                            Some(ApprovalHookAction::Accept(_)) | None => {}
                                        }
                                    }
                                    let _ = session
                                        .respond_runtime_request(RuntimeRequestResponse {
                                            request_id: request_id.clone(),
                                            decision: Some(ApprovalDecision::Decline),
                                            option_id: None,
                                            feedback: Some(failure_message.clone()),
                                            answers: None,
                                        })
                                        .await;
                                    interactive_failure = Some(failure_message);
                                }
                                ProviderEvent::UserInputRequested { request_id, .. } => {
                                    let message =
                                        "provider requested interactive user input".to_string();
                                    let _ = session
                                        .respond_runtime_request(RuntimeRequestResponse {
                                            request_id,
                                            decision: Some(ApprovalDecision::Cancel),
                                            option_id: None,
                                            feedback: Some(message.clone()),
                                            answers: None,
                                        })
                                        .await;
                                    interactive_failure = Some(message);
                                }
                                _ => {}
                            }
                        }
                        Some(Err(error)) => {
                            return Err(AgentExecutionPortError::Provider(error));
                        }
                        None => break,
                    }
                }
            }
        }

        if let Some(message) = interactive_failure {
            interrupt_if_possible(session, binding, provider_turn_id.as_ref()).await;
            return Err(AgentExecutionPortError::ExecutionFailed {
                code: "interactive_request_unsupported".to_string(),
                message,
                retryable: false,
            });
        }

        let Some((status, error, _reusable)) = terminal else {
            return Err(AgentExecutionPortError::ExecutionFailed {
                code: "session_closed_without_terminal".to_string(),
                message: "provider session ended without a terminal turn event".to_string(),
                retryable: true,
            });
        };
        match status {
            TurnTerminalStatus::Completed => {}
            TurnTerminalStatus::Failed => {
                return Err(error.map_or_else(
                    || AgentExecutionPortError::ExecutionFailed {
                        code: "turn_failed".to_string(),
                        message: "provider turn failed".to_string(),
                        retryable: false,
                    },
                    AgentExecutionPortError::Provider,
                ));
            }
            TurnTerminalStatus::Interrupted => {
                return Err(AgentExecutionPortError::ExecutionFailed {
                    code: "turn_interrupted".to_string(),
                    message: "provider turn was interrupted".to_string(),
                    retryable: true,
                });
            }
            TurnTerminalStatus::Cancelled => {
                return Err(AgentExecutionPortError::Cancelled {
                    message: "provider turn was cancelled".to_string(),
                });
            }
        }

        let text = text.trim().to_string();
        if text.is_empty() {
            return Err(AgentExecutionPortError::EmptyOutput {
                message: "provider returned empty text".to_string(),
            });
        }
        Ok(TurnOutcome { text, usage })
    }
}

fn render_turn_prompt(request: &AgentExecutionRequest, is_followup_turn: bool) -> String {
    let Some(structured) = request.structured_input.as_ref() else {
        return request.prompt.clone();
    };
    let mut sections = Vec::new();
    if !is_followup_turn {
        if let Some(system) = structured
            .system_instruction
            .as_deref()
            .map(str::trim)
            .filter(|text| !text.is_empty())
        {
            sections.push(system.to_string());
        }
    }
    if !is_followup_turn && structured.messages.len() > 1 {
        for message in &structured.messages {
            let mut text = String::new();
            for part in &message.content {
                if let agent_contracts::InferenceContentPart::Text { text: chunk } = part {
                    text.push_str(chunk);
                }
            }
            if !text.trim().is_empty() {
                sections.push(format!("[{:?}] {text}", message.role).to_lowercase());
            }
        }
    } else {
        let prompt_trimmed = request.prompt.trim();
        if !prompt_trimmed.is_empty() {
            sections.push(prompt_trimmed.to_string());
        } else {
            for message in &structured.messages {
                let mut text = String::new();
                for part in &message.content {
                    if let agent_contracts::InferenceContentPart::Text { text: chunk } = part {
                        text.push_str(chunk);
                    }
                }
                if !text.trim().is_empty() {
                    sections.push(text);
                }
            }
        }
    }
    sections.join("\n\n")
}

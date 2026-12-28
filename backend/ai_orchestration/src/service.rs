//! Request-scoped application service for `ai_orchestration` (ADR-0031).
//!
//! Reads `kernel.agent_execution_port()` dynamically on each invocation so composition-root
//! port rebinding (`AppService::with_execution_port`) is always observed.

use std::sync::Arc;

use agent_contracts::{AiBusinessSlot, ExecutionCancellation};
use asset_core::contracts::{AppError, AppResult, InfraError};
use asset_core::runtime::app_settings::BackendSettings;
use asset_core::runtime::KernelRuntime;
use asset_core::tasks::task_view::TaskView;
use asset_core::tasks::{
    stages, PipelineDescriptor, TaskCapabilities, TaskKind, TaskOutput, TaskSpec,
};
use conversation_search::ConversationSearchService;
use conversations::{
    ActionAvailability, ConversationTranslationModelsResult, ConversationsService,
};
use memory::MemoryService;
use skills::SkillsService;

use crate::capabilities::{
    persist_translation, CardTranslationCapability, CardTranslationInput, CardTranslationOutput,
    ContextHandoffCapability, ContextHandoffInput, ContextHandoffOutput, MemoryCognitionCapability,
    MemoryCognitionInput, MemoryCognitionOutput, MemoryRecallCapability,
    PromptOptimizationCapability, PromptOptimizationInput, PromptOptimizationOutput,
    SessionTitleCapability, SessionTitleInput, SessionTitleOutput, TopicGroupingCapability,
    TopicGroupingInput, TopicGroupingOutput,
};
use crate::cli_policy::CliPolicyRegistry;
use crate::engine::{
    protect_markdown, resolve_slot_binding, CapabilityExecContext, CapabilityRegistry,
};
use crate::params::{CapabilityRunParams, CapabilitySchemaParams};
use crate::runs::{
    cancel_run as store_cancel_run, create_automation as store_create_automation,
    decide_gate as store_decide_gate, get_run_detail as store_get_run_detail,
    list_automations as store_list_automations, list_gates as store_list_gates,
    list_runs as store_list_runs, set_automation_enabled as store_set_automation_enabled,
    trigger_automation as store_trigger_automation, AutomationListParams, AutomationToggleParams,
    AutomationTriggerOutcome, AutomationTriggerParams, CapabilityAutomationRecord,
    CapabilityRunDetail, CapabilityRunGateRecord, CapabilityRunRecord, CreateAutomationParams,
    GateDecideParams, GateDecisionOutcome, GateListParams, RunIdParams, RunListParams,
};
use crate::runtime::AiOrchestrationRuntime;
use crate::types::{CapabilityId, CapabilitySchemaView, CapabilitySummaryView};

/// Orchestration service exposed at `AppService::ai_orchestration()`.
#[derive(Clone)]
pub struct AiOrchestrationService {
    kernel: Arc<KernelRuntime>,
    runtime: Arc<AiOrchestrationRuntime>,
    skills: SkillsService,
    conversations: ConversationsService,
    conversation_search: ConversationSearchService,
    memory: MemoryService,
}

impl AiOrchestrationService {
    pub fn new(
        kernel: Arc<KernelRuntime>,
        runtime: Arc<AiOrchestrationRuntime>,
        skills: SkillsService,
        conversations: ConversationsService,
        conversation_search: ConversationSearchService,
        memory: MemoryService,
    ) -> Self {
        Self {
            kernel,
            runtime,
            skills,
            conversations,
            conversation_search,
            memory,
        }
    }

    pub fn runtime(&self) -> &Arc<AiOrchestrationRuntime> {
        &self.runtime
    }

    pub fn registry(&self) -> &Arc<CapabilityRegistry> {
        self.runtime.registry()
    }

    pub fn cli_policy_registry(&self) -> &Arc<CliPolicyRegistry> {
        self.runtime.cli_policies()
    }

    /// Lists all registered capabilities in deterministic ID order.
    pub fn list_capabilities(&self) -> Vec<CapabilitySummaryView> {
        self.runtime.registry().list_summaries()
    }

    /// Returns the input/output JSON Schemas for one registered capability.
    pub fn get_capability_schema(
        &self,
        params: CapabilitySchemaParams,
    ) -> AppResult<CapabilitySchemaView> {
        let id = CapabilityId::parse(params.capability_id)?;
        self.runtime.registry().schema_view(&id)
    }

    /// Checks whether the instance bound to `slot` is usable (zero cross-instance fallback).
    pub async fn check_slot_availability(
        &self,
        slot: AiBusinessSlot,
    ) -> AppResult<ActionAvailability> {
        match resolve_slot_binding(&self.kernel, slot).await {
            Ok(binding) => Ok(ActionAvailability {
                available: true,
                agent_id: Some(binding.instance_id.to_string()),
                installed: true,
                version: None,
                error: None,
            }),
            Err(error) => Ok(ActionAvailability {
                available: false,
                agent_id: None,
                installed: false,
                version: None,
                error: Some(error.to_string()),
            }),
        }
    }

    /// Lists the models exposed by the instance bound to `slot`.
    pub async fn list_slot_models(
        &self,
        slot: AiBusinessSlot,
    ) -> AppResult<ConversationTranslationModelsResult> {
        let binding = resolve_slot_binding(&self.kernel, slot).await;
        let candidates = self
            .kernel
            .agent_execution_port()
            .list_binding_candidates()
            .await;
        let resolved = match binding {
            Ok(resolved) => resolved,
            Err(error) => {
                return Ok(ConversationTranslationModelsResult {
                    models: Vec::new(),
                    error: Some(error.to_string()),
                });
            }
        };
        let Some(candidate) = candidates
            .iter()
            .find(|c| c.provider_instance_id.as_ref() == Some(&resolved.instance_id))
        else {
            return Ok(ConversationTranslationModelsResult {
                models: Vec::new(),
                error: Some("ai_binding_needs_repair: bound instance is gone".to_string()),
            });
        };
        Ok(ConversationTranslationModelsResult {
            models: candidate.models.iter().map(|m| m.slug.clone()).collect(),
            error: None,
        })
    }

    /// Runs `prompt.optimization` with layered `customInstructions`
    /// and deterministic Markdown placeholder protection (ADR-0031 T04).
    pub async fn run_prompt_optimization(
        &self,
        input: PromptOptimizationInput,
    ) -> AppResult<PromptOptimizationOutput> {
        let ctx = self.build_exec_context(ExecutionCancellation::new());
        PromptOptimizationCapability::new().run(&ctx, input).await
    }

    /// Runs `session.title` to generate a concise single-line title (ADR-0031 T06).
    pub async fn run_session_title(
        &self,
        input: SessionTitleInput,
    ) -> AppResult<SessionTitleOutput> {
        let ctx = self.build_exec_context(ExecutionCancellation::new());
        SessionTitleCapability::new().run(&ctx, input).await
    }

    /// Runs `context.handoff` to produce a structured handoff summary (ADR-0031 T06).
    pub async fn run_context_handoff(
        &self,
        input: ContextHandoffInput,
    ) -> AppResult<ContextHandoffOutput> {
        let ctx = self.build_exec_context(ExecutionCancellation::new());
        ContextHandoffCapability::new().run(&ctx, input).await
    }

    /// Runs `memory.cognition` through the bounded dual-channel exploration engine (ADR-0031 T09).
    pub async fn run_memory_cognition(
        &self,
        input: MemoryCognitionInput,
    ) -> AppResult<MemoryCognitionOutput> {
        let ctx = self.build_exec_context(ExecutionCancellation::new());
        MemoryCognitionCapability::new().run(&ctx, input).await
    }

    /// Schedules a 3-stage ADR-0017 `TaskPipeline` for `memory.cognition`.
    pub fn start_memory_cognition_task(&self, input: MemoryCognitionInput) -> AppResult<TaskView> {
        let pipeline = PipelineDescriptor::builder()
            .stage(stages::MEMORY_COGNITION_PREPARE, "扫描未处理会话")
            .stage(stages::MEMORY_COGNITION_EXPLORE, "探索并验证记忆演进")
            .stage(stages::MEMORY_COGNITION_COMMIT, "提交主题树与水位")
            .build();
        let mut spec = TaskSpec::new(TaskKind::Memory, None)
            .with_title("更新项目记忆树")
            .with_category("memory/cognition")
            .with_pipeline(pipeline);
        spec.capabilities = Some(TaskCapabilities {
            cancellable: true,
            retryable: false,
            clearable: true,
        });

        let service = self.clone();
        let handle = self
            .kernel
            .spawn_pipeline_task(spec, move |cx| async move {
                let execution_cancel = ExecutionCancellation::new();
                let cancel_token = cx.cancellation().clone();
                let exec_cancel_for_watch = execution_cancel.clone();
                let watcher = tokio::spawn(async move {
                    cancel_token.cancelled().await;
                    exec_cancel_for_watch.cancel();
                });
                let ctx = service.build_exec_context(execution_cancel);
                let outcome = async {
                    let capability = MemoryCognitionCapability::new();
                    let batches = {
                        let _stage = cx.enter_stage(stages::MEMORY_COGNITION_PREPARE);
                        if cx.is_cancelled() {
                            return Err(InfraError::external("cancelled".to_string()));
                        }
                        capability
                            .plan_batches_for_pipeline(&ctx, &input)
                            .await
                            .map_err(|err| InfraError::external(err.to_string()))?
                    };
                    let result = {
                        let _stage = cx.enter_stage(stages::MEMORY_COGNITION_EXPLORE);
                        if cx.is_cancelled() {
                            return Err(InfraError::external("cancelled".to_string()));
                        }
                        capability
                            .run_with_batches(&ctx, input, batches)
                            .await
                            .map_err(|err| InfraError::external(err.to_string()))?
                    };
                    {
                        let _stage = cx.enter_stage(stages::MEMORY_COGNITION_COMMIT);
                        if result.batches_failed > 0 {
                            return Err(InfraError::external(format!(
                                "memory.cognition failed for {} of {} batch(es)",
                                result.batches_failed, result.batches_planned
                            )));
                        }
                    }
                    Ok(TaskOutput::new(result))
                }
                .await;
                watcher.abort();
                outcome
            })?;

        let snapshot = self
            .kernel
            .task_runtime()
            .get(&handle.task_id)
            .ok_or_else(|| {
                AppError::External("spawned memory cognition task missing from runtime".to_string())
            })?;
        Ok(TaskView::from_snapshot(&snapshot))
    }

    /// Rebuilds memory scope via pure re-projection (`ProjectionRepair`) or `memory.cognition`.
    pub async fn rebuild_memory_scope(
        &self,
        params: memory::MemoryScopeRebuildParams,
    ) -> AppResult<memory::MemoryRebuildResult> {
        let settings = BackendSettings::from_value(&self.kernel.app_settings_value())?;
        if !settings.is_memory_generation_enabled() {
            return Ok(memory::MemoryRebuildResult {
                accepted: false,
                scheduled_task_ids: Vec::new(),
                target_watermark: None,
                reused: false,
            });
        }
        let narrow_scope = params.scope.app_id.is_some()
            || params.scope.source_id.is_some()
            || params.scope.session_id.is_some();
        if narrow_scope {
            return Err(AppError::Validation(
                "Memory rebuild does not support app/source/session scopes".to_string(),
            ));
        }

        if matches!(
            params.reason,
            Some(memory::MemoryRebuildReason::ProjectionRepair)
        ) {
            let storage = self.memory.memory_storage();
            let _ = self.memory.reproject_memory_views(&storage).await?;
            return Ok(memory::MemoryRebuildResult {
                accepted: true,
                scheduled_task_ids: Vec::new(),
                target_watermark: None,
                reused: false,
            });
        }

        let project_slug = params
            .project_path
            .or(params.scope.project_path)
            .map(|p| memory::project_path_to_slug(&p));
        let task = self.start_memory_cognition_task(MemoryCognitionInput {
            project_slug,
            max_sessions_per_batch: None,
            dry_run: false,
            trigger_kind: Some(crate::runs::RunTriggerKind::Manual),
        })?;
        Ok(memory::MemoryRebuildResult {
            accepted: true,
            scheduled_task_ids: vec![task.id],
            target_watermark: None,
            reused: false,
        })
    }

    /// Runs `translation.card` directly (optionally committing to `*_translations`).
    pub async fn run_card_translation(
        &self,
        input: CardTranslationInput,
    ) -> AppResult<CardTranslationOutput> {
        let ctx = self.build_exec_context(ExecutionCancellation::new());
        CardTranslationCapability::new().run(&ctx, input).await
    }

    /// Starts a silent (`user_visible: false`) 3-stage ADR-0017 `TaskPipeline` for
    /// `translation.card` so switching pages never drops the persisted translation.
    pub fn start_card_translation_task(&self, input: CardTranslationInput) -> AppResult<TaskView> {
        let settings = BackendSettings::from_value(&self.kernel.app_settings_value())?;
        let validated = CardTranslationCapability::validate_input(&settings, &input)?;

        let pipeline = PipelineDescriptor::builder()
            .stage_with_visibility(stages::TRANSLATION_PREPARE, "准备翻译片段", false)
            .stage_with_visibility(stages::TRANSLATION_DISPATCH, "执行翻译", false)
            .stage_with_visibility(stages::TRANSLATION_COMMIT, "写入译文", false)
            .build();

        let mut spec = TaskSpec::new(TaskKind::AiExecution, None)
            .with_title("翻译对话卡片")
            .with_category("ai/translation")
            .with_pipeline(pipeline);
        spec.user_visible = Some(false);
        spec.capabilities = Some(TaskCapabilities {
            cancellable: true,
            retryable: false,
            clearable: true,
        });

        let service = self.clone();
        let handle = self
            .kernel
            .spawn_pipeline_task(spec, move |cx| async move {
                let execution_cancel = ExecutionCancellation::new();
                let cancel_token = cx.cancellation().clone();
                let exec_cancel_for_watch = execution_cancel.clone();
                let watcher = tokio::spawn(async move {
                    cancel_token.cancelled().await;
                    exec_cancel_for_watch.cancel();
                });

                let ctx = service.build_exec_context(execution_cancel);
                let outcome = async {
                    let protected = {
                        let _stage = cx.enter_stage(stages::TRANSLATION_PREPARE);
                        if cx.is_cancelled() {
                            return Err(InfraError::external("cancelled".to_string()));
                        }
                        protect_markdown(&validated.text)
                    };

                    let translated_text = {
                        let _stage = cx.enter_stage(stages::TRANSLATION_DISPATCH);
                        if cx.is_cancelled() {
                            return Err(InfraError::external("cancelled".to_string()));
                        }
                        CardTranslationCapability::new()
                            .dispatch_prepared(
                                &ctx,
                                protected,
                                validated.target_language,
                                validated.custom_instructions,
                            )
                            .await
                            .map_err(|err| InfraError::external(err.to_string()))?
                    };

                    let mut persisted = false;
                    {
                        let _stage = cx.enter_stage(stages::TRANSLATION_COMMIT);
                        if cx.is_cancelled() {
                            return Err(InfraError::external("cancelled".to_string()));
                        }
                        if let Some((part_id, record_kind)) = validated.persist_target {
                            persist_translation(&ctx, part_id, record_kind, &translated_text)
                                .await
                                .map_err(|err| InfraError::external(err.to_string()))?;
                            persisted = true;
                        }
                    }

                    // Keep `snapshot.result` well under ADR-0017's 64 KiB cap once persisted to SQLite.
                    let inline_text = if persisted && translated_text.len() > 32 * 1024 {
                        String::new()
                    } else {
                        translated_text
                    };
                    Ok(TaskOutput::new(CardTranslationOutput {
                        translated_text: inline_text,
                        persisted,
                    }))
                }
                .await;

                watcher.abort();
                outcome
            })?;

        let snapshot = self
            .kernel
            .task_runtime()
            .get(&handle.task_id)
            .ok_or_else(|| {
                AppError::External("spawned translation task missing from runtime".to_string())
            })?;
        Ok(TaskView::from_snapshot(&snapshot))
    }

    fn build_exec_context(&self, cancellation: ExecutionCancellation) -> CapabilityExecContext {
        CapabilityExecContext::new(
            Arc::clone(&self.kernel),
            self.skills.clone(),
            self.conversations.clone(),
            self.conversation_search.clone(),
            self.memory.clone(),
            Arc::clone(self.runtime.cli_policies()),
            cancellation,
        )
    }

    /// Runs a registered capability with JSON input using the live execution port from `kernel`.
    pub async fn run_capability(
        &self,
        params: CapabilityRunParams,
    ) -> AppResult<serde_json::Value> {
        let id = CapabilityId::parse(params.capability_id)?;
        let capability = self.runtime.registry().get(&id).ok_or_else(|| {
            AppError::NotFound(format!("unknown AI capability '{}'", id.as_str()))
        })?;
        let ctx = self.build_exec_context(ExecutionCancellation::new());
        capability.run_json(&ctx, params.input).await
    }

    /// Lists recorded orchestration runs in newest-first order.
    pub async fn list_runs(&self, params: RunListParams) -> AppResult<Vec<CapabilityRunRecord>> {
        store_list_runs(self.kernel.read_pool(), &params).await
    }

    /// Reads one orchestration run together with its tasks, attempts, and gates.
    pub async fn get_run(&self, params: RunIdParams) -> AppResult<CapabilityRunDetail> {
        store_get_run_detail(self.kernel.read_pool(), &params.run_id).await
    }

    /// Cancels an active orchestration run (idempotent on already-cancelled runs).
    pub async fn cancel_run(&self, params: RunIdParams) -> AppResult<CapabilityRunRecord> {
        store_cancel_run(self.kernel.pool(), &params.run_id).await
    }

    /// Lists orchestration approval gates.
    pub async fn list_gates(
        &self,
        params: GateListParams,
    ) -> AppResult<Vec<CapabilityRunGateRecord>> {
        store_list_gates(self.kernel.read_pool(), &params).await
    }

    /// Approves or rejects a pending orchestration gate idempotently.
    pub async fn decide_gate(&self, params: GateDecideParams) -> AppResult<GateDecisionOutcome> {
        store_decide_gate(self.kernel.pool(), &params).await
    }

    /// Runs `conversation.topic_grouping` and records a pending proposal gate (ADR-0031 T11).
    pub async fn run_topic_grouping(
        &self,
        input: TopicGroupingInput,
    ) -> AppResult<TopicGroupingOutput> {
        let ctx = self.build_exec_context(ExecutionCancellation::new());
        TopicGroupingCapability::new().run(&ctx, input).await
    }

    /// Lists configured capability automations.
    pub async fn list_automations(
        &self,
        params: AutomationListParams,
    ) -> AppResult<Vec<CapabilityAutomationRecord>> {
        store_list_automations(self.kernel.read_pool(), &params).await
    }

    /// Creates a durable capability automation row.
    pub async fn create_automation(
        &self,
        params: CreateAutomationParams,
    ) -> AppResult<CapabilityAutomationRecord> {
        store_create_automation(self.kernel.pool(), &params).await
    }

    /// Enables or disables a capability automation.
    pub async fn set_automation_enabled(
        &self,
        params: AutomationToggleParams,
    ) -> AppResult<CapabilityAutomationRecord> {
        store_set_automation_enabled(self.kernel.pool(), &params.automation_id, params.enabled)
            .await
    }

    /// Runs deterministic zero-AI `precheck` and triggers the automation only if new data exists (or `force=true`).
    pub async fn trigger_automation(
        &self,
        params: AutomationTriggerParams,
    ) -> AppResult<AutomationTriggerOutcome> {
        let ctx = self.build_exec_context(ExecutionCancellation::new());
        store_trigger_automation(&ctx, &params).await
    }

    // ---- Deep Memory Recall (ADR-0031 T10: zero MCP, dual-channel aiwc CLI) ----

    pub async fn search_memory_recall(
        &self,
        params: memory::MemoryRecallSearchParams,
    ) -> AppResult<memory::MemoryRecallSearchResult> {
        self.memory.search_memory_recall(params).await
    }

    pub async fn create_memory_recall_session(
        &self,
        params: memory::MemoryRecallSessionCreateParams,
    ) -> AppResult<memory::MemoryRecallSession> {
        self.memory.create_memory_recall_session(params).await
    }

    pub async fn get_memory_recall_session(
        &self,
        params: memory::MemoryRecallSessionGetParams,
    ) -> AppResult<memory::MemoryRecallSession> {
        self.memory.get_memory_recall_session(params).await
    }

    pub async fn send_memory_recall_turn(
        &self,
        params: memory::MemoryRecallTurnSendParams,
    ) -> AppResult<memory::MemoryRecallSession> {
        let (_session, turn) = self.memory.prepare_memory_recall_turn(params).await?;
        self.schedule_memory_recall_turn(&turn.id).await?;
        self.memory
            .get_memory_recall_session(memory::MemoryRecallSessionGetParams {
                session_id: turn.session_id,
            })
            .await
    }

    pub async fn cancel_memory_recall_turn(
        &self,
        params: memory::MemoryRecallTurnCancelParams,
    ) -> AppResult<memory::MemoryRecallSession> {
        self.memory.cancel_memory_recall_turn(params).await
    }

    pub async fn retry_memory_task(
        &self,
        params: memory::MemoryTaskRetryParams,
    ) -> AppResult<memory::MemoryTaskView> {
        let snapshot = self
            .kernel
            .task_runtime()
            .get(&params.task_id)
            .ok_or_else(|| {
                AppError::NotFound(format!("Memory task not found: {}", params.task_id))
            })?;
        if snapshot.state.is_active() {
            return Err(AppError::Conflict(
                "Memory task is still active".to_string(),
            ));
        }
        let domain = snapshot
            .detail
            .get("domain")
            .and_then(serde_json::Value::as_str)
            .ok_or_else(|| {
                AppError::Validation("Memory task has no retryable domain".to_string())
            })?;
        if domain != "memory_recall" {
            return self.memory.retry_memory_task(params).await;
        }
        let job_id = snapshot
            .detail
            .get("job_id")
            .and_then(serde_json::Value::as_str)
            .ok_or_else(|| {
                AppError::Validation("Memory recall task has no durable job id".to_string())
            })?;
        let changed = self.memory.retry_memory_recall_turn_durable(job_id).await?;
        if !changed {
            return Err(AppError::Conflict(
                "Memory recall task is not in a retryable durable state".to_string(),
            ));
        }
        let _ = self.kernel.task_runtime().remove_terminal(&params.task_id);
        self.schedule_memory_recall_turn(job_id).await?;
        let new_snapshot = self
            .kernel
            .task_runtime()
            .get(&format!("memory-recall:{job_id}"))
            .ok_or_else(|| AppError::NotFound("Retried Memory task was pruned".to_string()))?;
        memory::memory_task_view(new_snapshot)
    }

    pub async fn schedule_memory_recall_turn(&self, turn_id: &str) -> AppResult<()> {
        let initial_turn = self
            .memory
            .load_memory_recall_turn(turn_id)
            .await?
            .ok_or_else(|| AppError::NotFound(format!("Recall turn not found: {turn_id}")))?;
        let service = self.clone();
        let turn_id_for_task = turn_id.to_string();
        let task_id = format!("memory-recall:{turn_id}");
        let mut spec = TaskSpec::new(TaskKind::Memory, Some(task_id))
            .with_conflict_key(format!("memory-recall-session:{}", initial_turn.session_id));
        spec.detail = serde_json::json!({
            "domain": "memory_recall",
            "job_id": turn_id,
        });
        let spawn = self
            .kernel
            .task_runtime()
            .spawn_async(spec, move |context| async move {
                let cancel_token = context.cancellation().clone();
                if cancel_token.is_cancelled() {
                    let _ = service
                        .memory
                        .fail_memory_recall_turn(
                            &turn_id_for_task,
                            memory::MemoryRecallTurnStatus::Cancelled,
                            "Recall task cancelled before execution",
                        )
                        .await;
                    return Err(AppError::Cancelled("Recall task cancelled".to_string()));
                }
                let Some(turn) = service
                    .memory
                    .load_memory_recall_turn(&turn_id_for_task)
                    .await?
                else {
                    return Err(AppError::NotFound(format!(
                        "Recall turn not found: {turn_id_for_task}"
                    )));
                };
                service
                    .memory
                    .mark_memory_recall_turn_running(&turn_id_for_task)
                    .await?;
                let session = service
                    .memory
                    .get_memory_recall_session(memory::MemoryRecallSessionGetParams {
                        session_id: turn.session_id.clone(),
                    })
                    .await?;

                let exec_cancel = ExecutionCancellation::new();
                let exec_cancel_watch = exec_cancel.clone();
                let watcher = tokio::spawn(async move {
                    cancel_token.cancelled().await;
                    exec_cancel_watch.cancel();
                });
                let ctx = service.build_exec_context(exec_cancel);
                let result = MemoryRecallCapability::new()
                    .run_session_turn(&ctx, &session, &turn)
                    .await;
                watcher.abort();

                match result {
                    Ok(output) => {
                        if context.cancellation().is_cancelled() {
                            let _ = service
                                .memory
                                .fail_memory_recall_turn(
                                    &turn_id_for_task,
                                    memory::MemoryRecallTurnStatus::Cancelled,
                                    "Recall task cancelled during execution",
                                )
                                .await;
                            return Err(AppError::Cancelled("Recall task cancelled".to_string()));
                        }
                        let current_status = service
                            .memory
                            .load_memory_recall_turn(&turn_id_for_task)
                            .await?
                            .map(|t| t.status);
                        if current_status != Some(memory::MemoryRecallTurnStatus::Running) {
                            return Err(AppError::Cancelled(
                                "Recall turn is no longer active".to_string(),
                            ));
                        }
                        service
                            .memory
                            .complete_memory_recall_turn(&session.id, &turn_id_for_task, &output)
                            .await?;
                        Ok(serde_json::json!({
                            "turnId": turn_id_for_task,
                            "status": "completed",
                        }))
                    }
                    Err(err) => {
                        let status = if err.code() == "cancelled" || err.code() == "canceled" {
                            memory::MemoryRecallTurnStatus::Cancelled
                        } else if err.code() == "resume_unavailable" {
                            memory::MemoryRecallTurnStatus::ResumeUnavailable
                        } else {
                            memory::MemoryRecallTurnStatus::Failed
                        };
                        let _ = service
                            .memory
                            .fail_memory_recall_turn(&turn_id_for_task, status, &err.to_string())
                            .await;
                        Err(err)
                    }
                }
            });
        match spawn {
            Ok(asset_core::tasks::SpawnOutcome::Started)
            | Ok(asset_core::tasks::SpawnOutcome::Existing) => Ok(()),
            Err(error) => {
                let _ = self
                    .memory
                    .fail_memory_recall_turn(
                        turn_id,
                        memory::MemoryRecallTurnStatus::Failed,
                        &error.to_string(),
                    )
                    .await;
                Err(error.into())
            }
        }
    }
}

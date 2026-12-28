//! Request-scoped application service for `ai_orchestration` (ADR-0031).
//!
//! Reads `kernel.agent_execution_port()` dynamically on each invocation so composition-root
//! port rebinding (`AppService::with_execution_port`) is always observed.

use std::sync::Arc;

use agent_contracts::ExecutionCancellation;
use asset_core::contracts::{AppError, AppResult};
use asset_core::runtime::KernelRuntime;
use conversation_search::ConversationSearchService;
use conversations::ConversationsService;
use memory::MemoryService;
use skills::SkillsService;

use crate::capabilities::{
    PromptOptimizationCapability, PromptOptimizationInput, PromptOptimizationOutput,
};
use crate::cli_policy::CliPolicyRegistry;
use crate::engine::{CapabilityExecContext, CapabilityRegistry};
use crate::params::{CapabilityRunParams, CapabilitySchemaParams};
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

    /// Runs the `prompt.optimization` capability with layered `customInstructions`
    /// and deterministic Markdown placeholder protection (ADR-0031 T04).
    pub async fn run_prompt_optimization(
        &self,
        input: PromptOptimizationInput,
    ) -> AppResult<PromptOptimizationOutput> {
        let ctx = self.build_exec_context(ExecutionCancellation::new());
        PromptOptimizationCapability::new().run(&ctx, input).await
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
    pub async fn run_capability(&self, params: CapabilityRunParams) -> AppResult<serde_json::Value> {
        let id = CapabilityId::parse(params.capability_id)?;
        let capability = self.runtime.registry().get(&id).ok_or_else(|| {
            AppError::NotFound(format!("unknown AI capability '{}'", id.as_str()))
        })?;
        let ctx = self.build_exec_context(ExecutionCancellation::new());
        capability.run_json(&ctx, params.input).await
    }
}

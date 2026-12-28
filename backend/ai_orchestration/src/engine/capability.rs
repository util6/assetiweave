//! Traits implemented by registered internal AI capabilities.

use std::collections::BTreeMap;
use std::sync::Arc;

use agent_contracts::{ExecutionCancellation, InferenceResponseFormat};
use asset_core::contracts::AppResult;
use asset_core::runtime::KernelRuntime;
use async_trait::async_trait;
use conversation_search::ConversationSearchService;
use conversations::ConversationsService;
use memory::MemoryService;
use skills::SkillsService;

use crate::cli_policy::CliPolicyRegistry;
use crate::engine::contract::CapabilityContract;
use crate::types::OrchestrationExecutionMeta;

/// Runtime context supplied to capabilities during `prepare`, `verify`, and `commit`.
///
/// Deliberately reads `kernel.agent_execution_port()` dynamically on every dispatch rather
/// than storing a stale port reference.
#[derive(Clone)]
pub struct CapabilityExecContext {
    kernel: Arc<KernelRuntime>,
    skills: SkillsService,
    conversations: ConversationsService,
    conversation_search: ConversationSearchService,
    memory: MemoryService,
    cli_policies: Arc<CliPolicyRegistry>,
    cancellation: ExecutionCancellation,
}

impl CapabilityExecContext {
    pub fn new(
        kernel: Arc<KernelRuntime>,
        skills: SkillsService,
        conversations: ConversationsService,
        conversation_search: ConversationSearchService,
        memory: MemoryService,
        cli_policies: Arc<CliPolicyRegistry>,
        cancellation: ExecutionCancellation,
    ) -> Self {
        Self {
            kernel,
            skills,
            conversations,
            conversation_search,
            memory,
            cli_policies,
            cancellation,
        }
    }

    pub fn kernel(&self) -> &Arc<KernelRuntime> {
        &self.kernel
    }

    pub fn skills(&self) -> &SkillsService {
        &self.skills
    }

    pub fn conversations(&self) -> &ConversationsService {
        &self.conversations
    }

    pub fn conversation_search(&self) -> &ConversationSearchService {
        &self.conversation_search
    }

    pub fn memory(&self) -> &MemoryService {
        &self.memory
    }

    pub fn cli_policies(&self) -> &Arc<CliPolicyRegistry> {
        &self.cli_policies
    }

    pub fn cancellation(&self) -> &ExecutionCancellation {
        &self.cancellation
    }
}

/// Prepared deterministic prompt & wire hints produced by a capability's `prepare` hook.
#[derive(Clone)]
pub struct PreparedDispatch {
    pub system_instruction: Option<String>,
    pub user_prompt: String,
    pub response_format: Option<InferenceResponseFormat>,
    pub max_output_tokens: Option<u32>,
    /// Memory-only runtime environment variables (never persisted or printed in `Debug`).
    pub extra_env: BTreeMap<String, String>,
}

impl std::fmt::Debug for PreparedDispatch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let extra_env_keys: Vec<&str> = self.extra_env.keys().map(String::as_str).collect();
        f.debug_struct("PreparedDispatch")
            .field("has_system_instruction", &self.system_instruction.is_some())
            .field("user_prompt_len", &self.user_prompt.len())
            .field("response_format", &self.response_format)
            .field("max_output_tokens", &self.max_output_tokens)
            .field("extra_env_keys", &extra_env_keys)
            .finish()
    }
}

impl PreparedDispatch {
    pub fn plain(system_instruction: Option<String>, user_prompt: impl Into<String>) -> Self {
        Self {
            system_instruction,
            user_prompt: user_prompt.into(),
            response_format: None,
            max_output_tokens: None,
            extra_env: BTreeMap::new(),
        }
    }
}

/// Result of deterministic schema + domain-invariant verification on raw model output.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum VerificationOutcome<T> {
    Valid(T),
    NeedsRepair { diagnostics: Vec<String> },
}

/// Type-erased capability interface stored inside [`super::CapabilityRegistry`].
#[async_trait]
pub trait RegisteredCapability: Send + Sync {
    fn contract(&self) -> &CapabilityContract;
    fn input_schema(&self) -> serde_json::Value;
    fn output_schema(&self) -> serde_json::Value;
    async fn run_json(
        &self,
        ctx: &CapabilityExecContext,
        input: serde_json::Value,
    ) -> AppResult<serde_json::Value>;
}

/// Strongly typed single-shot transform capability with bounded in-session repair.
#[async_trait]
pub trait SingleShotCapability: Send + Sync {
    type Input: Send + Sync;
    type Output: Send + Sync;

    fn contract(&self) -> &CapabilityContract;

    async fn prepare(
        &self,
        ctx: &CapabilityExecContext,
        input: &Self::Input,
    ) -> AppResult<PreparedDispatch>;

    fn verify(&self, input: &Self::Input, raw_text: &str) -> VerificationOutcome<Self::Output>;

    fn build_repair_prompt(&self, diagnostics: &[String]) -> String {
        let mut out = String::from(
            "Your previous output failed deterministic contract verification. Fix ONLY the issues below and return the complete corrected output:\n",
        );
        for item in diagnostics {
            out.push_str("- ");
            out.push_str(item);
            out.push('\n');
        }
        out
    }

    async fn commit(
        &self,
        _ctx: &CapabilityExecContext,
        _input: &Self::Input,
        output: Self::Output,
        _meta: &OrchestrationExecutionMeta,
    ) -> AppResult<Self::Output> {
        Ok(output)
    }
}

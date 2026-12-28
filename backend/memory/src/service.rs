use crate::model::slug::legacy_project_slug_prefix;
use crate::runtime::MemoryRuntime;
use crate::storage::storage::MemoryStorage;
use agent_contracts::{AgentExecutionPort, AiBusinessSlot};
use asset_core::contracts::agents::{resolve_binding, MemoryAgentSessionPort, ResolvedAiBinding};
use asset_core::contracts::generation_skill::GenerationSkillLibraryPort;
use asset_core::contracts::ports::{MemoryReferencePort, SourceRootLookupPort};
use asset_core::contracts::AppErrorView;
use asset_core::contracts::{AppError, AppResult};
use asset_core::runtime::KernelRuntime;
use conversations::{
    ConversationOutline, ConversationOutlineParams, ConversationSearchParams,
    ConversationSearchResult, ConversationSessionListItem, ConversationSessionListParams,
    ConversationsService,
};
use std::collections::HashSet;
use std::sync::Arc;

/// Read-only query port allowing `MemoryService` to read conversations without holding `AppService`.
#[async_trait::async_trait]
pub trait MemoryConversationQueryPort: Send + Sync {
    async fn list_conversation_sessions(
        &self,
        params: ConversationSessionListParams,
    ) -> AppResult<Vec<ConversationSessionListItem>>;

    async fn search_conversation_records(
        &self,
        params: ConversationSearchParams,
    ) -> AppResult<ConversationSearchResult>;

    async fn get_conversation_outline(
        &self,
        params: ConversationOutlineParams,
    ) -> AppResult<ConversationOutline>;
}

#[async_trait::async_trait]
impl MemoryConversationQueryPort for ConversationsService {
    async fn list_conversation_sessions(
        &self,
        params: ConversationSessionListParams,
    ) -> AppResult<Vec<ConversationSessionListItem>> {
        self.list_conversation_sessions(params).await
    }

    async fn search_conversation_records(
        &self,
        params: ConversationSearchParams,
    ) -> AppResult<ConversationSearchResult> {
        self.search_conversation_records(params).await
    }

    async fn get_conversation_outline(
        &self,
        params: ConversationOutlineParams,
    ) -> AppResult<ConversationOutline> {
        self.get_conversation_outline(params).await
    }
}

/// Acyclic read-only `MemoryReferencePort` backed only by `KernelRuntime` config,
/// breaking any `ConversationsService <-> MemoryService` construction cycle.
#[derive(Clone)]
pub struct MemoryReferenceStore {
    kernel: Arc<KernelRuntime>,
}

impl MemoryReferenceStore {
    pub fn new(kernel: Arc<KernelRuntime>) -> Self {
        Self { kernel }
    }

    fn storage(&self) -> MemoryStorage {
        MemoryStorage::new_with_root(self.kernel.config().memory_root.clone())
            .with_legacy_slug_prefix(legacy_project_slug_prefix())
    }
}

#[async_trait::async_trait]
impl MemoryReferencePort for MemoryReferenceStore {
    async fn referenced_session_ids(&self) -> Result<HashSet<String>, AppErrorView> {
        let storage = self.storage();
        crate::storage::state_service::load_referenced_session_ids_in(&storage)
            .map_err(|error| error.view())
    }
}

#[derive(Clone)]
pub struct MemoryService {
    pub(crate) kernel: Arc<KernelRuntime>,
    #[allow(dead_code)]
    pub(crate) memory: Arc<MemoryRuntime>,
    #[allow(dead_code)]
    pub(crate) agent_sessions: Arc<dyn MemoryAgentSessionPort>,
    pub(crate) source_roots: Arc<dyn SourceRootLookupPort>,
    pub(crate) generation_skills: Arc<dyn GenerationSkillLibraryPort>,
    pub(crate) conversations: Arc<dyn MemoryConversationQueryPort>,
}

impl MemoryService {
    pub fn new(
        kernel: Arc<KernelRuntime>,
        memory: Arc<MemoryRuntime>,
        agent_sessions: Arc<dyn MemoryAgentSessionPort>,
        source_roots: Arc<dyn SourceRootLookupPort>,
        generation_skills: Arc<dyn GenerationSkillLibraryPort>,
        conversations: Arc<dyn MemoryConversationQueryPort>,
    ) -> Self {
        Self {
            kernel,
            memory,
            agent_sessions,
            source_roots,
            generation_skills,
            conversations,
        }
    }

    /// 记忆存储的唯一构造入口（由绑定的 `KernelRuntime` 配置决定根目录）。
    pub fn memory_storage(&self) -> MemoryStorage {
        MemoryStorage::new_with_root(self.kernel.config().memory_root.clone())
            .with_legacy_slug_prefix(legacy_project_slug_prefix())
    }

    pub(crate) fn backend_settings(
        &self,
    ) -> AppResult<asset_core::runtime::app_settings::BackendSettings> {
        self.kernel.backend_settings().map_err(AppError::from)
    }

    pub(crate) async fn resolve_ai_binding(
        &self,
        slot: AiBusinessSlot,
    ) -> AppResult<ResolvedAiBinding> {
        let port = self.kernel.agent_execution_port();
        self.resolve_ai_binding_with_port(slot, port.as_ref()).await
    }

    pub(crate) async fn resolve_ai_binding_with_port(
        &self,
        slot: AiBusinessSlot,
        port: &dyn AgentExecutionPort,
    ) -> AppResult<ResolvedAiBinding> {
        let settings = self.backend_settings()?;
        let candidates = port.list_binding_candidates().await;
        resolve_binding(&settings, slot, &candidates)
    }

    /// 验证 Memory 设置完整性，包括 schedule 与 generation skill (M35-SKILL-06, M35-UI-07)
    pub async fn validate_memory_settings(
        &self,
        settings_val: &serde_json::Value,
    ) -> AppResult<()> {
        let Some(memory_val) = settings_val.get("memory") else {
            return Ok(());
        };

        if let Ok(memory_settings) = serde_json::from_value::<
            asset_core::runtime::app_settings::MemorySettings,
        >(memory_val.clone())
        {
            memory_settings.validate_schedule()?;

            if let Some(ref asset_id) = memory_settings.generation_skill_asset_id {
                let trimmed = asset_id.trim();
                if !trimmed.is_empty()
                    && trimmed
                        != asset_core::contracts::generation_skill::MEMORY_GENERATION_SKILL_ID
                {
                    self.generation_skills
                        .validate_generation_skill_asset_id(trimmed)
                        .await?;
                }
            }
        }
        Ok(())
    }
}

pub(super) async fn hydrate_recall_turn_prompt(
    pool: &sqlx::SqlitePool,
    turn: &mut crate::model::MemoryRecallTurn,
) {
    turn.user_text =
        conversations::resolve_turn_prompt_sqlx(pool, &turn.conversation_turn_id).await;
}

pub(super) async fn hydrate_recall_session_prompts(
    pool: &sqlx::SqlitePool,
    session: &mut crate::model::MemoryRecallSession,
) {
    for turn in &mut session.turns {
        hydrate_recall_turn_prompt(pool, turn).await;
    }
}

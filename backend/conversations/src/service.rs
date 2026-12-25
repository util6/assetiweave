use crate::model::{ConversationSourceKind, ConversationStream};
use crate::runtime::ConversationsRuntime;
use asset_core::contracts::account_ports::{
    AccountConversationBindingPort, AccountConversationStreamSpec, ResolvedWebBindingContext,
};
use asset_core::contracts::conversation_search_port::ConversationSearchPort;
use asset_core::contracts::ports::{MemoryReferencePort, SourceRootLookupPort};
use asset_core::contracts::skill_invocation_ports::TrackedSkillCatalogPort;
use asset_core::contracts::{AppError, AppResult};
use asset_core::runtime::KernelRuntime;
use sqlx::SqliteConnection;
use std::collections::HashMap;
use std::sync::Arc;

#[derive(Clone)]
pub struct ConversationsService {
    pub(crate) kernel: Arc<KernelRuntime>,
    pub(crate) conversations: Arc<ConversationsRuntime>,
    pub(crate) memory_references: Arc<dyn MemoryReferencePort>,
    pub(crate) source_roots: Arc<dyn SourceRootLookupPort>,
    pub(crate) search: Arc<dyn ConversationSearchPort>,
    pub(crate) tracked_skills: Arc<dyn TrackedSkillCatalogPort>,
}

impl ConversationsService {
    pub fn new(
        kernel: Arc<KernelRuntime>,
        conversations: Arc<ConversationsRuntime>,
        memory_references: Arc<dyn MemoryReferencePort>,
        source_roots: Arc<dyn SourceRootLookupPort>,
        search: Arc<dyn ConversationSearchPort>,
        tracked_skills: Arc<dyn TrackedSkillCatalogPort>,
    ) -> Self {
        Self {
            kernel,
            conversations,
            memory_references,
            source_roots,
            search,
            tracked_skills,
        }
    }

    /// Serializes conversation imports; exposed so the web-bridge orchestration
    /// layer in `asset_service` can hold the same gate as native imports.
    pub fn import_gate(&self) -> &tokio::sync::Mutex<()> {
        self.conversations.import_gate()
    }

    /// Transactional stream upsert used by account binding and companion ingest.
    pub async fn upsert_account_stream_tx(
        &self,
        conn: &mut SqliteConnection,
        spec: &AccountConversationStreamSpec,
    ) -> AppResult<()> {
        let stream = ConversationStream {
            id: spec.id.clone(),
            adapter_id: spec.adapter_id.clone(),
            name: spec.name.clone(),
            kind: ConversationSourceKind::Directory,
            location: spec.location.clone(),
            config_json: None,
            created_at: spec.created_at.clone(),
            updated_at: spec.updated_at.clone(),
        };
        let usernames = crate::storage::host_os_usernames();
        let username_refs: Vec<&str> = usernames.iter().map(String::as_str).collect();
        crate::storage::upsert_conversation_stream_tx(conn, &stream, &username_refs)
            .await
            .map_err(AppError::Store)
    }
}

#[async_trait::async_trait]
impl AccountConversationBindingPort for ConversationsService {
    async fn count_web_sessions_by_source(&self) -> AppResult<HashMap<String, u64>> {
        crate::storage::count_web_record_sessions_by_source_sqlx(self.kernel.pool())
            .await
            .map_err(AppError::Store)
    }

    async fn resolve_web_binding_context(
        &self,
        site_id: &str,
        existing_source_id: Option<&str>,
    ) -> AppResult<ResolvedWebBindingContext> {
        let pool = self.kernel.pool();
        let adapter_exists = crate::sync::conversation_storage::load_adapter(pool, site_id)
            .await?
            .is_some();
        let existing_stream_adapter_id = match existing_source_id {
            Some(source_id) => crate::sync::conversation_streams::load_source(pool, source_id)
                .await?
                .map(|stream| stream.adapter_id),
            None => None,
        };
        Ok(ResolvedWebBindingContext {
            adapter_exists,
            existing_stream_adapter_id,
        })
    }

    async fn upsert_stream_tx(
        &self,
        conn: &mut SqliteConnection,
        stream: &AccountConversationStreamSpec,
    ) -> AppResult<()> {
        self.upsert_account_stream_tx(conn, stream).await
    }

    async fn purge_stream_history_tx(
        &self,
        conn: &mut SqliteConnection,
        source_id: &str,
    ) -> AppResult<()> {
        crate::storage::purge_web_records_for_source_tx(conn, source_id)
            .await
            .map_err(AppError::Store)?;
        crate::storage::clear_legacy_conversation_records_for_source_tx(conn, source_id)
            .await
            .map_err(AppError::Store)?;
        crate::storage::delete_conversation_stream_tx(conn, source_id)
            .await
            .map_err(AppError::Store)?;
        Ok(())
    }
}

impl ConversationsService {
    /// Lists persisted deterministic Prompt skill invocations for a canonical session ID.
    pub async fn list_session_skill_invocations(
        &self,
        session_id: &str,
    ) -> AppResult<Vec<crate::storage::skill_invocations::ConversationSkillInvocation>> {
        crate::storage::skill_invocations::list_session_skill_invocations_sqlx(
            self.kernel.read_pool(),
            session_id,
        )
        .await
        .map_err(AppError::Store)
    }
}

#[cfg(test)]
#[path = "service_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "conversation_state_revision_tests.rs"]
mod state_revision_tests;

//! Main-database adapter behind [`ManagedConversationStreamPort`].
//!
//! An [`StorageLayout::IsolatedData`](agent_contracts::StorageLayout) provider instance owns a
//! managed data root that is *not* the vendor's native home. The control plane therefore has to
//! tell the main database where that root is, so a later conversation sync can address it.
//! `agent_providers` cannot call into `asset_core` (it links neither `asset_core` nor
//! `agent_engine` in production), so the call arrives through the port declared in
//! `agent_contracts` and injected at the host composition root.
//!
//! # What a managed stream is and is not
//!
//! A managed stream is an **internal data-flow identity**: one `conversation_streams` row that
//! pins an instance id to a portable-path anchor. It has no user surface, carries no enablement
//! decision (ADR-0025), and deliberately names an `adapter_id` that no installed conversation
//! adapter answers to, so the sync pipeline's `adapter_map` lookup filters it out instead of
//! trying to import a directory nobody declared.
//!
//! # Transactional contract (ADR-0025)
//!
//! Both operations run inside one `BEGIN IMMEDIATE` transaction that also advances the
//! `conversations` state-domain revision. A reader can therefore never observe a stream row the
//! revision does not describe, and a rollback leaves the revision untouched.
//!
//! Both operations are idempotent: re-registering the same instance rewrites the same single row
//! (the upsert preserves `created_at`), and unregistering an absent stream is a successful no-op.

use agent_contracts::{
    ManagedConversationStream, ManagedConversationStreamPort, ManagedConversationStreamPortError,
    ProviderInstanceId,
};
use async_trait::async_trait;
use chrono::Utc;
use sqlx::SqlitePool;

use crate::backend::{
    domain::{ConversationSourceKind, ConversationStream, StateDomain},
    store::{
        begin_immediate, bump_state_revision_all_tenants_sqlx, delete_conversation_stream_sqlx_tx,
        upsert_conversation_stream_sqlx_tx,
    },
};

/// `adapter_id` written on every managed stream.
///
/// Intentionally not a real conversation adapter id: sync resolves adapters through its own map
/// and skips sources it cannot resolve, so a managed anchor never enters an import run.
pub const MANAGED_STREAM_ADAPTER_ID: &str = "provider-account";

/// Prefix of the deterministic `conversation_streams.id` for a managed instance.
pub const MANAGED_STREAM_ID_PREFIX: &str = "provider-account:";

/// Deterministic stream id for one provider instance.
pub fn managed_stream_id(instance_id: &ProviderInstanceId) -> String {
    format!("{MANAGED_STREAM_ID_PREFIX}{}", instance_id.as_str())
}

/// [`ManagedConversationStreamPort`] backed by the main AssetIWeave database.
#[derive(Clone, Debug)]
pub struct MainDbManagedStreamPort {
    pool: SqlitePool,
    tenant_id: String,
}

impl MainDbManagedStreamPort {
    /// Builds a port over `pool`, writing stream rows for `tenant_id`.
    ///
    /// The `conversations` revision is advanced for **every** tenant regardless of `tenant_id`,
    /// because a managed provider instance is a machine-level fact that any resident window may
    /// be rendering.
    pub fn new(pool: SqlitePool, tenant_id: impl Into<String>) -> Self {
        Self {
            pool,
            tenant_id: tenant_id.into(),
        }
    }

    /// Builds a port bound to an [`AppService`](crate::backend::application::AppService)'s main
    /// database and active tenant.
    ///
    /// This is the constructor a host composition root uses: it keeps `sqlx` out of the host
    /// crate's dependency list while still wiring the real main-database pool.
    pub fn from_app_service(service: &crate::backend::application::AppService) -> Self {
        Self::new(service.pool().clone(), service.tenant_id().to_string())
    }

    fn stream_row(
        &self,
        stream: &ManagedConversationStream,
        created_at: String,
    ) -> ConversationStream {
        let now = Utc::now().to_rfc3339();
        ConversationStream {
            id: managed_stream_id(&stream.instance_id),
            adapter_id: MANAGED_STREAM_ADAPTER_ID.to_string(),
            name: stream
                .display_name
                .clone()
                .unwrap_or_else(|| stream.instance_id.as_str().to_string()),
            kind: ConversationSourceKind::Directory,
            location: stream.location.clone(),
            config_json: Some(
                serde_json::json!({
                    "managed": true,
                    "driver": stream.driver,
                    "instanceId": stream.instance_id.as_str(),
                })
                .to_string(),
            ),
            created_at,
            updated_at: now,
        }
    }

    async fn existing_created_at(&self, id: &str) -> Result<Option<String>, sqlx::Error> {
        sqlx::query_scalar::<_, String>(
            "SELECT created_at FROM conversation_streams WHERE tenant_id = ?1 AND id = ?2",
        )
        .bind(&self.tenant_id)
        .bind(id)
        .fetch_optional(&self.pool)
        .await
    }
}

fn port_error(error: impl std::fmt::Display) -> ManagedConversationStreamPortError {
    ManagedConversationStreamPortError::failed(error.to_string())
}

#[async_trait]
impl ManagedConversationStreamPort for MainDbManagedStreamPort {
    async fn register_managed_stream(
        &self,
        stream: ManagedConversationStream,
    ) -> Result<(), ManagedConversationStreamPortError> {
        let id = managed_stream_id(&stream.instance_id);
        // Preserve the original creation stamp so a refresh is not observable as a new row.
        let created_at = self
            .existing_created_at(&id)
            .await
            .map_err(port_error)?
            .unwrap_or_else(|| Utc::now().to_rfc3339());
        let row = self.stream_row(&stream, created_at);

        let mut tx = begin_immediate(&self.pool).await.map_err(port_error)?;
        upsert_conversation_stream_sqlx_tx(&mut tx, &self.tenant_id, &row)
            .await
            .map_err(port_error)?;
        bump_state_revision_all_tenants_sqlx(&mut tx, StateDomain::Conversations)
            .await
            .map_err(port_error)?;
        tx.commit().await.map_err(port_error)?;
        Ok(())
    }

    async fn unregister_managed_stream(
        &self,
        instance_id: &ProviderInstanceId,
    ) -> Result<(), ManagedConversationStreamPortError> {
        let id = managed_stream_id(instance_id);
        let mut tx = begin_immediate(&self.pool).await.map_err(port_error)?;
        // Deleting an absent row is a successful no-op, so a retried delete stays idempotent.
        delete_conversation_stream_sqlx_tx(&mut tx, &self.tenant_id, &id)
            .await
            .map_err(port_error)?;
        bump_state_revision_all_tenants_sqlx(&mut tx, StateDomain::Conversations)
            .await
            .map_err(port_error)?;
        tx.commit().await.map_err(port_error)?;
        Ok(())
    }
}

#[cfg(test)]
#[path = "managed_stream_port_tests.rs"]
mod tests;

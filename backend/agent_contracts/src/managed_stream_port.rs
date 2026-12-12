//! Narrow port through which the provider control plane synchronises managed data roots
//! with the main database's internal conversation-stream registry.
//!
//! # Why this lives in `agent_contracts`
//!
//! `agent_providers` owns `control_plane.sqlite` and must never link `asset_core` or
//! `agent_engine` in production. The reverse direction — `asset_core` writing one row into
//! its own main database — therefore cannot be a direct call. It is a port declared here and
//! injected at the host composition root, exactly like
//! [`AgentExecutionPort`](crate::execution_port::AgentExecutionPort) but in the opposite
//! direction.
//!
//! # What the port is allowed to do
//!
//! Exactly two things, both idempotent:
//!
//! 1. register (upsert) one `conversation_streams` row pointing at a managed instance's
//!    database portable-path anchor;
//! 2. remove that row when the instance is physically deleted.
//!
//! The implementation must advance the `conversations` state-domain revision **in the same
//! main-database transaction** as the stream write (ADR-0025), so a reader can never observe
//! a stream row the revision does not describe.

use async_trait::async_trait;
use thiserror::Error;

use crate::ids::ProviderInstanceId;

/// One managed instance's internal conversation stream, described neutrally.
///
/// The control plane knows the instance and where its data lives; it knows nothing about the
/// main database's tenant model, stream kinds or revision table. Those belong to the
/// implementation behind the port.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ManagedConversationStream {
    /// The provider instance that owns this stream.
    pub instance_id: ProviderInstanceId,
    /// Engine whose sessions the stream collects.
    pub driver: String,
    /// ADR-0020 portable-path anchor of the instance's managed data root.
    pub location: String,
    /// Human-readable label for diagnostics.
    pub display_name: Option<String>,
}

/// Failure reported by a [`ManagedConversationStreamPort`] implementation.
#[derive(Clone, Debug, Eq, PartialEq, Error)]
pub enum ManagedConversationStreamPortError {
    #[error("managed conversation stream sync failed: {message}")]
    Failed { message: String },
}

impl ManagedConversationStreamPortError {
    /// Wraps any implementation-side failure.
    pub fn failed(message: impl Into<String>) -> Self {
        Self::Failed {
            message: message.into(),
        }
    }
}

/// Idempotent registration / removal of a managed instance's internal conversation stream.
#[async_trait]
pub trait ManagedConversationStreamPort: Send + Sync {
    /// Registers or refreshes the stream for `stream.instance_id`.
    ///
    /// Idempotent: calling it twice with the same stream must leave the same single row and
    /// must not fail.
    async fn register_managed_stream(
        &self,
        stream: ManagedConversationStream,
    ) -> Result<(), ManagedConversationStreamPortError>;

    /// Removes the stream for `instance_id`.
    ///
    /// Idempotent: removing an absent stream is a successful no-op.
    async fn unregister_managed_stream(
        &self,
        instance_id: &ProviderInstanceId,
    ) -> Result<(), ManagedConversationStreamPortError>;
}

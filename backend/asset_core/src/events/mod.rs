//! 领域事件 outbox、dispatcher、consumer offset 与投递调度内核（ADR-0029）。

use crate::contracts::InfraError;
use std::path::PathBuf;

pub mod consumer_offset_repo;
pub mod dispatcher;
pub mod handle;
pub mod outbox_repo;
pub mod types;

pub use consumer_offset_repo::*;
pub use dispatcher::{EventDispatcher, EventDispatcherShutdownReport};
pub use handle::EventDispatcherHandle;
pub use outbox_repo::*;
pub use types::*;

pub type ConsumerFuture<'a> =
    std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), InfraError>> + Send + 'a>>;

#[derive(Clone)]
pub struct ConsumerCx {
    pub pool: sqlx::SqlitePool,
    pub db_path: PathBuf,
    pub consumer_id: String,
    pub batch_last_seq: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InitialPosition {
    GenesisZero,
    #[allow(dead_code)]
    BackfillThenCutoff,
}

pub trait DomainEventConsumer: Send + Sync {
    fn id(&self) -> &'static str;
    fn initial_position(&self) -> InitialPosition;
    fn backfill<'a>(&'a self, _cx: &'a ConsumerCx) -> ConsumerFuture<'a> {
        Box::pin(async move {
            Err(InfraError::Conflict(format!(
                "consumer {} requires a backfill-and-cutoff registration",
                self.id()
            )))
        })
    }
    fn interested(&self, event: &OutboxRecord) -> bool;
    fn handle<'a>(&'a self, batch: &'a [OutboxRecord], cx: &'a ConsumerCx) -> ConsumerFuture<'a>;
}

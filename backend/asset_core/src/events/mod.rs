//! 领域事件 outbox、dispatcher、consumer offset 与投递调度内核（ADR-0029）。

pub mod consumer;
pub mod consumer_offset_repo;
pub mod dispatcher;
pub mod handle;
pub mod outbox_repo;
pub mod types;

pub use consumer::{ConsumerCx, ConsumerFuture, DomainEventConsumer, InitialPosition};
pub use consumer_offset_repo::*;
pub use dispatcher::{EventDispatcher, EventDispatcherShutdownReport};
pub use handle::EventDispatcherHandle;
pub use outbox_repo::*;
pub use types::*;

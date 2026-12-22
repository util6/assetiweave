use crate::backend::domain::system::OutboxRecord;
use crate::backend::infrastructure::events::{
    ConsumerCx, ConsumerFuture, DomainEventConsumer, InitialPosition,
};

pub struct SessionMemoryConsumer;
impl DomainEventConsumer for SessionMemoryConsumer {
    fn id(&self) -> &'static str {
        "memory.session_enqueue"
    }

    fn initial_position(&self) -> InitialPosition {
        InitialPosition::BackfillThenCutoff
    }

    fn backfill<'a>(&'a self, _cx: &'a ConsumerCx) -> ConsumerFuture<'a> {
        Box::pin(async move { Ok(()) })
    }

    fn interested(&self, event: &OutboxRecord) -> bool {
        event.event_type == "conversation_source_committed"
    }

    fn handle<'a>(
        &'a self,
        _batch: &'a [OutboxRecord],
        _cx: &'a ConsumerCx,
    ) -> ConsumerFuture<'a> {
        Box::pin(async move { Ok(()) })
    }
}

#[cfg(test)]
#[path = "event_handlers_tests.rs"]
mod tests;

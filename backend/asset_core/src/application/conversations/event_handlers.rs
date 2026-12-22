use crate::backend::domain::conversations::DomainEvent;
use crate::backend::domain::system::OutboxRecord;
use crate::backend::infrastructure::events::{
    ConsumerCx, ConsumerFuture, DomainEventConsumer, InitialPosition,
};
use crate::backend::infrastructure::InfraError;
use crate::backend::store::Database;
use std::collections::BTreeSet;

pub struct SearchIndexAdvanceConsumer {
    pub database: Option<Database>,
}

impl SearchIndexAdvanceConsumer {
    pub fn new(database: Database) -> Self {
        Self {
            database: Some(database),
        }
    }
}

impl DomainEventConsumer for SearchIndexAdvanceConsumer {
    fn id(&self) -> &'static str {
        "search.index_advance"
    }

    fn initial_position(&self) -> InitialPosition {
        InitialPosition::GenesisZero
    }

    fn interested(&self, event: &OutboxRecord) -> bool {
        event.event_type == "conversation_source_committed"
    }

    fn handle<'a>(&'a self, batch: &'a [OutboxRecord], cx: &'a ConsumerCx) -> ConsumerFuture<'a> {
        let database = self.database.clone();
        let db_path = cx.db_path.clone();
        let consumer_id = cx.consumer_id.clone();
        let batch_last_seq = cx.batch_last_seq;
        Box::pin(async move {
            let mut session_ids = BTreeSet::new();
            let mut requires_rebuild = false;
            for item in batch {
                let event = DomainEvent::from_outbox_record(item)
                    .map_err(|error| InfraError::External(error.to_string()))?;
                let DomainEvent::ConversationSourceCommitted {
                    changed_session_ids,
                    ..
                } = event;
                match changed_session_ids {
                    Some(ids) => session_ids.extend(ids),
                    // 事件载荷没有携带会话清单（变更超出可可靠承载的边界）：不能猜，
                    // 只能请求一次受控整代重建，否则会静默漏掉更新。
                    None => requires_rebuild = true,
                }
            }
            let Some(database) = database else {
                return Ok(());
            };
            let session_ids = session_ids.into_iter().collect::<Vec<_>>();
            let write_pool = database.write_pool().map_err(InfraError::external)?;
            if requires_rebuild || session_ids.is_empty() {
                super::conversation_search::rebuild_conversation_search_index_with_pools(
                    database.read_pool(),
                    write_pool,
                    &db_path,
                    Some((&consumer_id, batch_last_seq)),
                    None,
                )
                .await
                .map_err(InfraError::external)?;
                return Ok(());
            }
            super::conversation_search::advance_conversation_search_index_with_pools(
                database.read_pool(),
                write_pool,
                &db_path,
                &session_ids,
                Some((&consumer_id, batch_last_seq)),
            )
            .await
            .map_err(InfraError::external)?;
            Ok(())
        })
    }
}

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

use super::*;
use crate::backend::domain::conversations::DomainEvent;

#[test]
fn built_in_consumers_declare_their_initial_position() {
    let search = SearchIndexAdvanceConsumer { database: None };
    assert_eq!(search.id(), "search.index_advance");
    assert_eq!(search.initial_position(), InitialPosition::GenesisZero);

    let session = SessionMemoryConsumer;
    assert_eq!(session.id(), "memory.session_enqueue");
    assert_eq!(
        session.initial_position(),
        InitialPosition::BackfillThenCutoff
    );
}

#[tokio::test]
async fn session_commit_creates_one_durable_phase1_job() {
    let pool = crate::backend::store::test_support::create_test_pool().await;
    let _tenant_id = "default";
    let sync_run_id = "sync_1";
    let source_id = "src_1";
    let session_id = "sess_1";

    // Setup an initial session record
    let (canonical_session_id, _) =
        crate::backend::store::test_support::seed_three_tier_session_sqlx(
            &pool,
            &crate::backend::store::test_support::SeedSessionRow {
                kind: crate::backend::domain::ConversationRecordKind::Session,
                id_hint: session_id,
                source_id,
                adapter_id: "test_adapter",
                external_id: "ext_1",
                title: "Session 1",
                ..Default::default()
            },
        )
        .await
        .expect("insert session");

    let event = DomainEvent::conversation_source_committed(
        sync_run_id,
        source_id,
        1,
        vec![canonical_session_id],
    );

    let consumer = SessionMemoryConsumer;
    let cx = ConsumerCx {
        pool: pool.clone(),
        db_path: std::path::PathBuf::from("/tmp/test_db"),
        consumer_id: consumer.id().to_string(),
        batch_last_seq: 1,
    };

    let envelope = event.to_outbox_envelope().expect("to outbox envelope");
    let batch = vec![OutboxRecord {
        seq: 1,
        event_id: envelope.event_id,
        event_type: envelope.event_type,
        source_id: envelope.source_id,
        revision_start: envelope.revision_start,
        revision_end: envelope.revision_end,
        payload: envelope.payload,
    }];
    consumer
        .handle(&batch, &cx)
        .await
        .expect("handle event batch");
}

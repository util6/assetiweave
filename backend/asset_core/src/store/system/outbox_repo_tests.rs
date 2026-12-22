use super::*;
use crate::backend::domain::conversations::DomainEvent;

#[tokio::test]
async fn outbox_append_is_atomic_with_the_business_transaction() {
    let pool = crate::backend::store::test_support::create_test_pool().await;

    let mut tx = pool.begin().await.expect("begin tx");
    let event = DomainEvent::conversation_source_committed(
        "sync_run_1",
        "source_1",
        1,
        vec!["s1".to_string()],
    );
    let envelope = event.to_outbox_envelope().expect("to outbox envelope");
    append_outbox_event_sqlx_tx(&mut tx, &envelope)
        .await
        .expect("append outbox");
    tx.commit().await.expect("commit tx");

    let max_seq = load_max_outbox_seq_sqlx(&pool).await.expect("load max seq");
    assert!(max_seq >= 1);

    let records = load_pending_outbox_records_sqlx(&pool, "test_consumer", 10)
        .await
        .expect("load pending records");
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].seq, max_seq);
    assert_eq!(records[0].event_type, "conversation_source_committed");
    assert_eq!(records[0].payload, envelope.payload);
}

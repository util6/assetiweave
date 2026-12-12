use agent_contracts::{
    ManagedConversationStream, ManagedConversationStreamPort, ProviderInstanceId,
};

use super::*;
use crate::backend::store::DEFAULT_TENANT_ID;

async fn pool() -> sqlx::SqlitePool {
    crate::backend::store::test_support::create_test_pool().await
}

fn instance(id: &str) -> ProviderInstanceId {
    ProviderInstanceId::parse(id).expect("valid instance id")
}

fn stream(id: &str, location: &str) -> ManagedConversationStream {
    ManagedConversationStream {
        instance_id: instance(id),
        driver: "opencode".to_string(),
        location: location.to_string(),
        display_name: Some("OpenCode Work".to_string()),
    }
}

async fn revision(pool: &sqlx::SqlitePool, domain: &str) -> i64 {
    // A domain that has never been written has no row at all; treat that as revision 0.
    sqlx::query_scalar::<_, i64>(
        "SELECT revision FROM state_revisions WHERE tenant_id = ?1 AND domain = ?2",
    )
    .bind(DEFAULT_TENANT_ID)
    .bind(domain)
    .fetch_optional(pool)
    .await
    .expect("revision query")
    .unwrap_or(0)
}

async fn stream_rows(pool: &sqlx::SqlitePool) -> Vec<(String, String, String, String)> {
    sqlx::query_as::<_, (String, String, String, String)>(
        "SELECT id, adapter_id, location, created_at FROM conversation_streams
         WHERE tenant_id = ?1 ORDER BY id",
    )
    .bind(DEFAULT_TENANT_ID)
    .fetch_all(pool)
    .await
    .expect("stream rows")
}

#[tokio::test]
async fn registering_twice_leaves_one_row_and_keeps_the_original_creation_stamp() {
    let pool = pool().await;
    let port = MainDbManagedStreamPort::new(pool.clone(), DEFAULT_TENANT_ID);

    port.register_managed_stream(stream("opencode-work", "@local-data/a"))
        .await
        .expect("first register");
    let first = stream_rows(&pool).await;
    assert_eq!(first.len(), 1);
    assert_eq!(first[0].0, "provider-account:opencode-work");
    assert_eq!(first[0].1, MANAGED_STREAM_ADAPTER_ID);
    assert_eq!(first[0].2, "@local-data/a");

    // A refresh moves the anchor but must not fork a second identity.
    port.register_managed_stream(stream("opencode-work", "@local-data/b"))
        .await
        .expect("second register");
    let second = stream_rows(&pool).await;
    assert_eq!(second.len(), 1, "registration must stay idempotent");
    assert_eq!(second[0].2, "@local-data/b");
    assert_eq!(
        second[0].3, first[0].3,
        "a refresh must not reset created_at"
    );
}

#[tokio::test]
async fn every_stream_write_advances_the_conversations_revision() {
    let pool = pool().await;
    let port = MainDbManagedStreamPort::new(pool.clone(), DEFAULT_TENANT_ID);
    let before = revision(&pool, "conversations").await;

    port.register_managed_stream(stream("opencode-work", "@local-data/a"))
        .await
        .expect("register");
    let after_register = revision(&pool, "conversations").await;
    assert!(
        after_register > before,
        "register must advance the conversations revision ({before} -> {after_register})"
    );

    port.unregister_managed_stream(&instance("opencode-work"))
        .await
        .expect("unregister");
    let after_unregister = revision(&pool, "conversations").await;
    assert!(
        after_unregister > after_register,
        "unregister must advance the conversations revision"
    );
    assert!(stream_rows(&pool).await.is_empty());
}

#[tokio::test]
async fn unregistering_an_absent_stream_is_a_successful_no_op() {
    let pool = pool().await;
    let port = MainDbManagedStreamPort::new(pool.clone(), DEFAULT_TENANT_ID);

    port.unregister_managed_stream(&instance("never-existed"))
        .await
        .expect("removing an absent stream must not fail");
    port.unregister_managed_stream(&instance("never-existed"))
        .await
        .expect("a retried remove must stay idempotent");
    assert!(stream_rows(&pool).await.is_empty());
}

#[tokio::test]
async fn a_managed_stream_never_names_a_real_conversation_adapter() {
    let pool = pool().await;
    let port = MainDbManagedStreamPort::new(pool.clone(), DEFAULT_TENANT_ID);
    port.register_managed_stream(stream("opencode-work", "@local-data/a"))
        .await
        .expect("register");

    let adapters: Vec<String> = sqlx::query_scalar(
        "SELECT extension_id FROM app_extensions WHERE capability_kind = 'conversation.adapter'",
    )
    .fetch_all(&pool)
    .await
    .expect("adapters");
    assert!(
        !adapters.iter().any(|id| id == MANAGED_STREAM_ADAPTER_ID),
        "the managed adapter id must not collide with an installed adapter: {adapters:?}"
    );
}

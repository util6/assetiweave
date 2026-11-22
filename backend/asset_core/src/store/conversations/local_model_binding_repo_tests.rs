use super::*;
use crate::backend::store::test_support::create_test_pool;

#[tokio::test(flavor = "multi_thread")]
async fn binding_upsert_normalizes_key_and_round_trips() {
    let pool = create_test_pool().await;
    let tenant = "t5";

    upsert_local_model_binding_sqlx(
        &pool,
        tenant,
        "  GPT-4o-Mini-2024-08-06 ",
        "openai",
        LocalBindingAction::Rebind,
        Some("gpt-4o-mini"),
    )
    .await
    .expect("insert rebind");

    upsert_local_model_binding_sqlx(
        &pool,
        tenant,
        "gpt-4o-mini-2024-08-06",
        "openai",
        LocalBindingAction::Rebind,
        Some("gpt-4o-mini"),
    )
    .await
    .expect("upsert same norm");

    let bindings = load_local_model_bindings_sqlx(&pool, tenant)
        .await
        .expect("load");
    assert_eq!(
        bindings.len(),
        1,
        "case/whitespace variants must share one key"
    );
    assert_eq!(bindings[0].raw_model_norm, "gpt-4o-mini-2024-08-06");
    assert_eq!(bindings[0].raw_model, "gpt-4o-mini-2024-08-06");
    assert_eq!(
        bindings[0].target_base_model_id.as_deref(),
        Some("gpt-4o-mini")
    );

    upsert_local_model_binding_sqlx(
        &pool,
        tenant,
        "GPT-4o-Mini-2024-08-06",
        "openai",
        LocalBindingAction::Ignore,
        Some("should-be-dropped"),
    )
    .await
    .expect("switch to ignore");

    let bindings = load_local_model_bindings_sqlx(&pool, tenant)
        .await
        .expect("load");
    assert_eq!(bindings.len(), 1);
    assert_eq!(bindings[0].action, LocalBindingAction::Ignore);
    assert_eq!(bindings[0].target_base_model_id, None);

    assert!(
        delete_local_model_binding_sqlx(&pool, tenant, " gpt-4O-mini-2024-08-06 ")
            .await
            .expect("delete")
    );
    assert!(load_local_model_bindings_sqlx(&pool, tenant)
        .await
        .expect("load")
        .is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn binding_rebind_requires_target_and_rejects_empty_raw_model() {
    let pool = create_test_pool().await;

    assert!(upsert_local_model_binding_sqlx(
        &pool,
        "t6",
        "raw",
        "openai",
        LocalBindingAction::Rebind,
        None,
    )
    .await
    .is_err());
    assert!(upsert_local_model_binding_sqlx(
        &pool,
        "t6",
        "   ",
        "openai",
        LocalBindingAction::Ignore,
        None,
    )
    .await
    .is_err());
}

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
async fn auto_binding_allows_null_target_and_round_trips() {
    let pool = create_test_pool().await;
    let tenant = "t7";

    upsert_local_model_binding_sqlx(
        &pool,
        tenant,
        " dirty-unmerged-model ",
        "openai",
        LocalBindingAction::Auto,
        None,
    )
    .await
    .expect("insert auto");
    upsert_local_model_binding_sqlx(
        &pool,
        tenant,
        "auto-with-target",
        "openai",
        LocalBindingAction::Auto,
        Some("  gpt-4o  "),
    )
    .await
    .expect("insert auto with target");

    let bindings = load_local_model_bindings_sqlx(&pool, tenant)
        .await
        .expect("load");
    let unmerged = bindings
        .iter()
        .find(|b| b.raw_model_norm == "dirty-unmerged-model")
        .expect("auto row without target");
    assert_eq!(unmerged.action, LocalBindingAction::Auto);
    assert_eq!(unmerged.target_base_model_id, None);
    assert_eq!(unmerged.raw_model, "dirty-unmerged-model");

    let with_target = bindings
        .iter()
        .find(|b| b.raw_model_norm == "auto-with-target")
        .expect("auto row with target");
    assert_eq!(with_target.action, LocalBindingAction::Auto);
    assert_eq!(with_target.target_base_model_id.as_deref(), Some("gpt-4o"));
}

#[tokio::test(flavor = "multi_thread")]
async fn insert_missing_only_never_overwrites_manual_rows() {
    let pool = create_test_pool().await;
    let tenant = "t8";

    upsert_local_model_binding_sqlx(
        &pool,
        tenant,
        "manual-rebind",
        "openai",
        LocalBindingAction::Rebind,
        Some("gpt-4o"),
    )
    .await
    .expect("seed rebind");
    upsert_local_model_binding_sqlx(
        &pool,
        tenant,
        "manual-ignore",
        "private",
        LocalBindingAction::Ignore,
        None,
    )
    .await
    .expect("seed ignore");

    let written = upsert_auto_bindings_sqlx(
        &pool,
        tenant,
        &[
            AutoBindingInput {
                raw_model: " MANUAL-REBIND ".to_string(),
                provider: "should-not-win".to_string(),
                target_base_model_id: Some("claude-3-7-sonnet".to_string()),
            },
            AutoBindingInput {
                raw_model: "manual-ignore".to_string(),
                provider: "should-not-win".to_string(),
                target_base_model_id: Some("gpt-4o".to_string()),
            },
            AutoBindingInput {
                raw_model: "fresh-auto".to_string(),
                provider: "openai".to_string(),
                target_base_model_id: Some("gpt-4o".to_string()),
            },
            AutoBindingInput {
                raw_model: "fresh-auto-null".to_string(),
                provider: String::new(),
                target_base_model_id: None,
            },
            AutoBindingInput {
                raw_model: "   ".to_string(),
                provider: "openai".to_string(),
                target_base_model_id: Some("gpt-4o".to_string()),
            },
        ],
        AutoBindingWriteMode::InsertMissingOnly,
    )
    .await
    .expect("batch insert missing");

    assert_eq!(written, 2, "only the two missing rows may be inserted");

    let bindings = load_local_model_bindings_sqlx(&pool, tenant)
        .await
        .expect("load");

    let rebind = bindings
        .iter()
        .find(|b| b.raw_model_norm == "manual-rebind")
        .expect("rebind kept");
    assert_eq!(rebind.action, LocalBindingAction::Rebind);
    assert_eq!(rebind.provider, "openai");
    assert_eq!(rebind.target_base_model_id.as_deref(), Some("gpt-4o"));
    assert_eq!(rebind.raw_model, "manual-rebind");

    let ignore = bindings
        .iter()
        .find(|b| b.raw_model_norm == "manual-ignore")
        .expect("ignore kept");
    assert_eq!(ignore.action, LocalBindingAction::Ignore);
    assert_eq!(ignore.provider, "private");
    assert_eq!(ignore.target_base_model_id, None);

    let fresh = bindings
        .iter()
        .find(|b| b.raw_model_norm == "fresh-auto")
        .expect("fresh auto inserted");
    assert_eq!(fresh.action, LocalBindingAction::Auto);
    assert_eq!(fresh.provider, "openai");
    assert_eq!(fresh.target_base_model_id.as_deref(), Some("gpt-4o"));

    let fresh_null = bindings
        .iter()
        .find(|b| b.raw_model_norm == "fresh-auto-null")
        .expect("fresh auto without target inserted");
    assert_eq!(fresh_null.action, LocalBindingAction::Auto);
    assert_eq!(fresh_null.target_base_model_id, None);
    assert_eq!(
        bindings.len(),
        4,
        "blank raw names must be skipped and conflicts must not duplicate"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn recompute_auto_only_updates_auto_rows_and_skips_manual() {
    let pool = create_test_pool().await;
    let tenant = "t9";

    upsert_local_model_binding_sqlx(
        &pool,
        tenant,
        "auto-raw",
        "openai",
        LocalBindingAction::Auto,
        Some("gpt-4o-mini"),
    )
    .await
    .expect("seed auto");
    upsert_local_model_binding_sqlx(
        &pool,
        tenant,
        "manual-rebind",
        "openai",
        LocalBindingAction::Rebind,
        Some("gpt-4o"),
    )
    .await
    .expect("seed rebind");
    upsert_local_model_binding_sqlx(
        &pool,
        tenant,
        "manual-ignore",
        "private",
        LocalBindingAction::Ignore,
        None,
    )
    .await
    .expect("seed ignore");

    let written = upsert_auto_bindings_sqlx(
        &pool,
        tenant,
        &[
            AutoBindingInput {
                raw_model: "auto-raw".to_string(),
                provider: "azure".to_string(),
                target_base_model_id: Some("gpt-4o".to_string()),
            },
            AutoBindingInput {
                raw_model: "manual-rebind".to_string(),
                provider: "azure".to_string(),
                target_base_model_id: Some("claude-3-7-sonnet".to_string()),
            },
            AutoBindingInput {
                raw_model: "manual-ignore".to_string(),
                provider: "azure".to_string(),
                target_base_model_id: Some("gpt-4o").map(str::to_string),
            },
            AutoBindingInput {
                raw_model: "brand-new-auto".to_string(),
                provider: "google".to_string(),
                target_base_model_id: Some("gemini-2.5-pro".to_string()),
            },
        ],
        AutoBindingWriteMode::RecomputeAutoOnly,
    )
    .await
    .expect("recompute auto");

    assert_eq!(
        written, 2,
        "one auto row updated plus one missing row inserted"
    );

    let bindings = load_local_model_bindings_sqlx(&pool, tenant)
        .await
        .expect("load");

    let auto = bindings
        .iter()
        .find(|b| b.raw_model_norm == "auto-raw")
        .expect("auto kept");
    assert_eq!(auto.action, LocalBindingAction::Auto);
    assert_eq!(auto.provider, "azure");
    assert_eq!(auto.target_base_model_id.as_deref(), Some("gpt-4o"));

    let rebind = bindings
        .iter()
        .find(|b| b.raw_model_norm == "manual-rebind")
        .expect("rebind kept");
    assert_eq!(rebind.action, LocalBindingAction::Rebind);
    assert_eq!(rebind.provider, "openai", "rebind provider untouched");
    assert_eq!(
        rebind.target_base_model_id.as_deref(),
        Some("gpt-4o"),
        "rebind target untouched"
    );

    let ignore = bindings
        .iter()
        .find(|b| b.raw_model_norm == "manual-ignore")
        .expect("ignore kept");
    assert_eq!(ignore.action, LocalBindingAction::Ignore);
    assert_eq!(ignore.provider, "private", "ignore provider untouched");
    assert_eq!(ignore.target_base_model_id, None);

    let new_auto = bindings
        .iter()
        .find(|b| b.raw_model_norm == "brand-new-auto")
        .expect("missing row inserted as auto");
    assert_eq!(new_auto.action, LocalBindingAction::Auto);
    assert_eq!(new_auto.provider, "google");
    assert_eq!(
        new_auto.target_base_model_id.as_deref(),
        Some("gemini-2.5-pro")
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn revert_to_auto_overwrites_manual_rows_and_keeps_created_at() {
    let pool = create_test_pool().await;
    let tenant = "t10";

    upsert_local_model_binding_sqlx(
        &pool,
        tenant,
        "rebound-model",
        "openai",
        LocalBindingAction::Rebind,
        Some("gpt-4o"),
    )
    .await
    .expect("seed rebind");
    upsert_local_model_binding_sqlx(
        &pool,
        tenant,
        "ignored-model",
        "private",
        LocalBindingAction::Ignore,
        None,
    )
    .await
    .expect("seed ignore");

    let before = load_local_model_bindings_sqlx(&pool, tenant)
        .await
        .expect("load before");
    let rebind_created_at = before
        .iter()
        .find(|b| b.raw_model_norm == "rebound-model")
        .expect("rebind before")
        .created_at
        .clone();
    let ignore_created_at = before
        .iter()
        .find(|b| b.raw_model_norm == "ignored-model")
        .expect("ignore before")
        .created_at
        .clone();

    revert_local_model_binding_to_auto_sqlx(
        &pool,
        tenant,
        "rebound-model",
        "openai",
        Some("gpt-4o-mini"),
    )
    .await
    .expect("revert rebind to auto");
    revert_local_model_binding_to_auto_sqlx(&pool, tenant, "ignored-model", "private", None)
        .await
        .expect("revert ignore to auto");

    let after = load_local_model_bindings_sqlx(&pool, tenant)
        .await
        .expect("load after");

    let rebound = after
        .iter()
        .find(|b| b.raw_model_norm == "rebound-model")
        .expect("rebound row");
    assert_eq!(rebound.action, LocalBindingAction::Auto);
    assert_eq!(rebound.target_base_model_id.as_deref(), Some("gpt-4o-mini"));
    assert_eq!(
        rebound.created_at, rebind_created_at,
        "revert must preserve the original created_at"
    );

    let unignored = after
        .iter()
        .find(|b| b.raw_model_norm == "ignored-model")
        .expect("unignored row");
    assert_eq!(unignored.action, LocalBindingAction::Auto);
    assert_eq!(unignored.target_base_model_id, None);
    assert_eq!(unignored.created_at, ignore_created_at);

    assert!(
        revert_local_model_binding_to_auto_sqlx(&pool, tenant, "  ", "openai", None)
            .await
            .is_err()
    );
}

#[test]
fn action_parse_and_as_str_cover_all_three_states() {
    for (raw, expected) in [
        ("auto", LocalBindingAction::Auto),
        (" ReBind ", LocalBindingAction::Rebind),
        ("IGNORE", LocalBindingAction::Ignore),
    ] {
        let parsed = LocalBindingAction::parse(raw).expect("parse");
        assert_eq!(parsed, expected);
        assert_eq!(LocalBindingAction::parse(parsed.as_str()), Some(expected));
    }
    assert_eq!(LocalBindingAction::Auto.as_str(), "auto");
    assert_eq!(LocalBindingAction::parse("unknown"), None);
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

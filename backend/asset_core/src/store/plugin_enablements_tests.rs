use super::*;
use crate::backend::store::load_state_revisions_sqlx;
use crate::backend::store::test_support::create_test_pool;

#[tokio::test(flavor = "multi_thread")]
async fn setting_and_toggling_plugin_enablement_persists_and_bumps_all_tenants() {
    let pool = create_test_pool().await;
    sqlx::query(
        "INSERT OR IGNORE INTO tenants (id, slug, name, kind, status, created_at, updated_at)
         VALUES ('tenant-b', 'tenant-b', 'Tenant B', 'local_workspace', 'active', '2026-12-05T00:00:00Z', '2026-12-05T00:00:00Z')",
    )
    .execute(&pool)
    .await
    .expect("seed second tenant");

    assert!(!has_any_plugin_enablements_sqlx(&pool).await.unwrap());
    assert!(list_enabled_plugin_ids_sqlx(&pool)
        .await
        .unwrap()
        .is_empty());

    let default_before = load_state_revisions_sqlx(&pool, "default")
        .await
        .unwrap()
        .revision(StateDomain::Adapters);
    let tenant_b_before = load_state_revisions_sqlx(&pool, "tenant-b")
        .await
        .unwrap()
        .revision(StateDomain::Adapters);

    set_plugin_enabled_and_bump_adapters_sqlx(&pool, "com.assetiweave.codex-session", true)
        .await
        .expect("enable codex");

    assert!(has_any_plugin_enablements_sqlx(&pool).await.unwrap());
    assert_eq!(
        list_enabled_plugin_ids_sqlx(&pool).await.unwrap(),
        BTreeSet::from(["com.assetiweave.codex-session".to_string()])
    );
    assert_eq!(
        load_state_revisions_sqlx(&pool, "default")
            .await
            .unwrap()
            .revision(StateDomain::Adapters),
        default_before + 1
    );
    assert_eq!(
        load_state_revisions_sqlx(&pool, "tenant-b")
            .await
            .unwrap()
            .revision(StateDomain::Adapters),
        tenant_b_before + 1
    );

    set_plugin_enabled_and_bump_adapters_sqlx(&pool, "com.assetiweave.codex-session", false)
        .await
        .expect("disable codex");

    assert!(has_any_plugin_enablements_sqlx(&pool).await.unwrap());
    assert!(list_enabled_plugin_ids_sqlx(&pool)
        .await
        .unwrap()
        .is_empty());
    assert_eq!(
        load_state_revisions_sqlx(&pool, "default")
            .await
            .unwrap()
            .revision(StateDomain::Adapters),
        default_before + 2
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn rolled_back_enablement_transaction_does_not_persist_or_bump() {
    let pool = create_test_pool().await;
    let baseline = load_state_revisions_sqlx(&pool, "default")
        .await
        .unwrap()
        .revision(StateDomain::Adapters);

    let mut tx = begin_immediate(&pool).await.expect("begin tx");
    set_plugin_enabled_sqlx_tx(&mut tx, "com.assetiweave.codex-session", true)
        .await
        .expect("write inside tx");
    bump_state_revision_all_tenants_sqlx(&mut tx, StateDomain::Adapters)
        .await
        .expect("bump inside tx");
    tx.rollback().await.expect("rollback");

    assert!(!has_any_plugin_enablements_sqlx(&pool).await.unwrap());
    assert_eq!(
        load_state_revisions_sqlx(&pool, "default")
            .await
            .unwrap()
            .revision(StateDomain::Adapters),
        baseline
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn disabling_canonical_id_clearing_bare_alias_leaves_neither_enabled_and_bumps_once() {
    let pool = create_test_pool().await;
    set_plugin_enabled_and_bump_adapters_sqlx(&pool, "claude-code", true)
        .await
        .expect("seed bare alias row");
    let before = load_state_revisions_sqlx(&pool, "default")
        .await
        .unwrap()
        .revision(StateDomain::Adapters);

    set_plugin_enabled_clearing_aliases_and_bump_adapters_sqlx(
        &pool,
        "com.assetiweave.claude-code",
        &["claude-code", "com.assetiweave.claude-code"],
        false,
    )
    .await
    .expect("disable canonical while clearing bare alias");

    let enabled = list_enabled_plugin_ids_sqlx(&pool).await.unwrap();
    assert!(
        !enabled.contains("claude-code"),
        "bare alias must be removed"
    );
    assert!(
        !enabled.contains("com.assetiweave.claude-code"),
        "canonical id must be disabled"
    );
    assert_eq!(
        load_state_revisions_sqlx(&pool, "default")
            .await
            .unwrap()
            .revision(StateDomain::Adapters),
        before + 1,
        "must bump adapters exactly once"
    );
}

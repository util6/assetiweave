use super::*;
use sqlx::Row;

/// Fresh migrated SQLite pool with the conversations + accounts migration
/// hooks wired (mirrors the production composition root).
async fn create_test_pool() -> sqlx::SqlitePool {
    let dir = std::env::temp_dir().join(format!(
        "assetiweave-web-bridge-store-{}",
        uuid::Uuid::new_v4()
    ));
    std::fs::create_dir_all(&dir).expect("create temp dir");
    let hook = ::conversations::ConversationsMigrationHook::with_source_id_rebind(
        std::sync::Arc::new(::accounts::WebSyncSourceRebindHook),
    );
    asset_core::store::open_migrated_pool_with_hooks(&dir.join("app.db"), &[&hook])
        .await
        .expect("open migrated pool")
}

fn pairing(instance_id: &str, token_sha256: &str) -> WebCompanionPairing {
    WebCompanionPairing {
        instance_id: instance_id.to_string(),
        token_sha256: token_sha256.to_string(),
        locked_origin: "chrome-extension://abcdefghijklmnopabcdefghijklmnop".to_string(),
        browser: "chrome".to_string(),
        profile_label: Some("Default".to_string()),
        extension_version: "1.0.0".to_string(),
        paired_at: "2026-12-10T00:00:00Z".to_string(),
        last_seen_at: "2026-12-10T00:00:00Z".to_string(),
    }
}

#[tokio::test]
async fn insert_and_lookup_by_token_digest() {
    let pool = create_test_pool().await;
    insert_web_companion_pairing_sqlx(&pool, &pairing("instance-a", "digest-a"))
        .await
        .expect("insert pairing");

    let found = find_web_companion_pairing_by_token_sha256_sqlx(&pool, "digest-a")
        .await
        .expect("lookup")
        .expect("pairing exists");
    assert_eq!(found.instance_id, "instance-a");
    assert_eq!(
        found.locked_origin,
        pairing("instance-a", "digest-a").locked_origin
    );

    assert!(
        find_web_companion_pairing_by_token_sha256_sqlx(&pool, "digest-missing")
            .await
            .expect("lookup")
            .is_none()
    );
}

#[tokio::test]
async fn multiple_profiles_can_pair_and_revoke_independently() {
    let pool = create_test_pool().await;
    insert_web_companion_pairing_sqlx(&pool, &pairing("instance-a", "digest-a"))
        .await
        .expect("insert a");
    insert_web_companion_pairing_sqlx(&pool, &pairing("instance-b", "digest-b"))
        .await
        .expect("insert b");

    assert_eq!(
        list_web_companion_pairings_sqlx(&pool)
            .await
            .expect("list")
            .len(),
        2
    );

    assert!(delete_web_companion_pairing_sqlx(&pool, "instance-a")
        .await
        .expect("revoke a"));
    assert!(!delete_web_companion_pairing_sqlx(&pool, "instance-a")
        .await
        .expect("revoke again"));
    let remaining = list_web_companion_pairings_sqlx(&pool).await.expect("list");
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0].instance_id, "instance-b");
}

#[tokio::test]
async fn no_plaintext_token_column_exists() {
    let pool = create_test_pool().await;
    let columns: Vec<String> = sqlx::query("PRAGMA table_info(web_companion_pairings)")
        .fetch_all(&pool)
        .await
        .expect("table info")
        .iter()
        .map(|row| row.try_get::<String, _>("name").expect("column name"))
        .collect();
    assert!(columns.iter().any(|name| name == "token_sha256"));
    assert!(!columns.iter().any(|name| name == "token"));
}

#[tokio::test]
async fn pairing_writes_bump_settings_revision_exactly_once() {
    use asset_core::domain::StateDomain;

    let pool = create_test_pool().await;
    let settings_revision = |pool: sqlx::SqlitePool| async move {
        asset_core::store::load_state_revisions_sqlx(&pool)
            .await
            .expect("load state revisions")
            .revision(StateDomain::Settings)
    };
    let baseline = settings_revision(pool.clone()).await;

    insert_web_companion_pairing_sqlx(&pool, &pairing("instance-rev", "digest-rev"))
        .await
        .expect("insert pairing");
    assert_eq!(
        settings_revision(pool.clone()).await,
        baseline + 1,
        "insert must bump StateDomain::Settings exactly once"
    );

    touch_web_companion_pairing_sqlx(&pool, "instance-rev", "2026-12-11T00:00:00Z")
        .await
        .expect("touch pairing");
    assert_eq!(
        settings_revision(pool.clone()).await,
        baseline + 1,
        "heartbeat touch must not bump any state revision"
    );

    assert!(delete_web_companion_pairing_sqlx(&pool, "instance-rev")
        .await
        .expect("delete pairing"));
    assert_eq!(
        settings_revision(pool.clone()).await,
        baseline + 2,
        "delete must bump StateDomain::Settings exactly once"
    );

    assert!(!delete_web_companion_pairing_sqlx(&pool, "instance-rev")
        .await
        .expect("delete missing pairing"));
    assert_eq!(
        settings_revision(pool.clone()).await,
        baseline + 2,
        "deleting a missing row must not bump state_revisions"
    );
}

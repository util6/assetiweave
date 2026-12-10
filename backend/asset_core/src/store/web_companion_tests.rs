use super::*;
use crate::backend::store::test_support::create_test_pool;
use sqlx::Row;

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

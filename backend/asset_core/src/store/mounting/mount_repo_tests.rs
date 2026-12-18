use super::*;
use uuid::Uuid;

#[tokio::test]
async fn sqlx_mount_repo_sets_lists_filters_and_cascades() {
    let db_path =
        std::env::temp_dir().join(format!("assetiweave-mount-sqlx-{}.sqlite", Uuid::new_v4()));
    let database = crate::backend::store::Database::open_async(&db_path)
        .await
        .expect("open database");

    insert_skill(database.pool(), "asset-a")
        .await
        .expect("insert asset-a");
    insert_skill(database.pool(), "asset-b")
        .await
        .expect("insert asset-b");
    insert_target(database.pool(), "profile-a", "copy_to_target")
        .await
        .expect("insert target");
    let initial = set_asset_mount_sqlx(
        database.pool(),
        "asset-a",
        "profile-a",
        true,
        DeploymentStrategy::SymlinkToSource,
    )
    .await
    .expect("set asset mount");
    let updated = set_asset_mount_sqlx(
        database.pool(),
        "asset-a",
        "profile-a",
        false,
        DeploymentStrategy::CopyToTarget,
    )
    .await
    .expect("update asset mount");
    set_asset_mount_sqlx(
        database.pool(),
        "asset-b",
        "profile-a",
        true,
        DeploymentStrategy::SymlinkToSource,
    )
    .await
    .expect("set second asset mount");

    let scoped = load_asset_mounts_sqlx(database.pool(), Some("asset-a"))
        .await
        .expect("load scoped mounts");
    let enabled = load_enabled_asset_mounts_sqlx(database.pool(), Some("profile-a"))
        .await
        .expect("load enabled mounts");
    assert_eq!(initial.created_at, updated.created_at);
    assert!(!updated.enabled);
    assert_eq!(updated.strategy, DeploymentStrategy::CopyToTarget);
    assert_eq!(scoped, vec![updated]);
    assert_eq!(enabled.len(), 1);
    assert_eq!(enabled[0].asset_id, "asset-b");

    sqlx::query("DELETE FROM skills WHERE id = 'asset-b'")
        .execute(database.pool())
        .await
        .expect("delete asset-b");
    let all_after_cascade = load_asset_mounts_sqlx(database.pool(), None)
        .await
        .expect("load all mounts after cascade");

    assert_eq!(all_after_cascade.len(), 1);
    assert_eq!(all_after_cascade[0].asset_id, "asset-a");

    drop(database);
    cleanup_database(&db_path);
}

#[tokio::test]
async fn sqlx_verified_mount_persistence_updates_mount_atomically() {
    let db_path = std::env::temp_dir().join(format!(
        "assetiweave-verified-mount-sqlx-{}.sqlite",
        Uuid::new_v4()
    ));
    let database = crate::backend::store::Database::open_async(&db_path)
        .await
        .expect("open database");

    insert_skill(database.pool(), "asset-a")
        .await
        .expect("insert asset");
    insert_target(database.pool(), "profile-a", "copy_to_target")
        .await
        .expect("insert target");

    let mounted = persist_verified_mount_sqlx(
        database.pool(),
        "asset-a",
        "profile-a",
        DeploymentStrategy::CopyToTarget,
    )
    .await
    .expect("persist verified mount");
    let unmounted = persist_verified_unmount_sqlx(
        database.pool(),
        "asset-a",
        "profile-a",
        DeploymentStrategy::CopyToTarget,
    )
    .await
    .expect("persist verified unmount");
    let stored_mounts = load_asset_mounts_sqlx(database.pool(), Some("asset-a"))
        .await
        .expect("load stored mounts");

    assert!(mounted.enabled);
    assert!(!unmounted.enabled);
    assert_eq!(unmounted.strategy, DeploymentStrategy::CopyToTarget);
    assert_eq!(mounted.created_at, unmounted.created_at);
    assert_eq!(stored_mounts, vec![unmounted]);

    drop(database);
    cleanup_database(&db_path);
}

async fn insert_skill(pool: &SqlitePool, asset_id: &str) -> StoreResult<()> {
    sqlx::query(
        r#"
        INSERT OR IGNORE INTO skill_sources (
            id, name, origin_type, root_path, created_at, updated_at
        ) VALUES ('source-a', 'source-a', 'local_folder', '/tmp/source-a', ?1, ?1)
        "#,
    )
    .bind("2026-06-18T00:00:00Z")
    .execute(pool)
    .await?;
    sqlx::query(
        r#"
        INSERT INTO skills (
            id, source_id, slug, name, relative_path, stored_path,
            entry_file, description, content_hash, discovered_at, updated_at
        ) VALUES (?1, 'source-a', ?1, ?1, ?1, ?1, 'SKILL.md', NULL, NULL, ?2, ?2)
        "#,
    )
    .bind(asset_id)
    .bind("2026-06-18T00:00:00Z")
    .execute(pool)
    .await?;
    Ok(())
}

async fn insert_target(pool: &SqlitePool, target_id: &str, strategy: &str) -> StoreResult<()> {
    sqlx::query(
        r#"
        INSERT INTO skill_mount_targets (
            id, name, provider_id, strategy, target_dir, created_at, updated_at
        ) VALUES (?1, ?1, 'generic', ?2, '/target', ?3, ?3)
        "#,
    )
    .bind(target_id)
    .bind(strategy)
    .bind("2026-06-18T00:00:00Z")
    .execute(pool)
    .await?;
    Ok(())
}

fn cleanup_database(db_path: &std::path::Path) {
    let _ = std::fs::remove_file(db_path);
    let _ = std::fs::remove_file(db_path.with_extension("sqlite-wal"));
    let _ = std::fs::remove_file(db_path.with_extension("sqlite-shm"));
}

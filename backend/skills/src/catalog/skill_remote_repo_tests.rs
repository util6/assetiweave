use super::*;
use crate::catalog::{Asset, AssetFormat, AssetKind};

#[tokio::test]
async fn sqlx_skill_remote_source_round_trips_and_updates_check_result() {
    let db_path = std::env::temp_dir().join(format!(
        "assetiweave-skill-remote-sqlx-{}.sqlite",
        uuid::Uuid::new_v4()
    ));
    let database = asset_core::db::Database::open_async(&db_path)
        .await
        .expect("open database");
    seed_source_and_skill(database.pool()).await;
    let mut source = test_remote_source();

    upsert_skill_remote_source_sqlx(database.pool(), &source)
        .await
        .expect("upsert skill remote source");
    source.last_checked_at = Some("2026-01-02T00:00:00Z".to_string());
    source.latest_tree_sha = Some("new-tree".to_string());
    source.status = "changed".to_string();
    source.message = Some("Remote Skill changed since import".to_string());
    update_skill_remote_check_result_sqlx(database.pool(), &source)
        .await
        .expect("update check result");
    let loaded = load_skill_remote_source_sqlx(database.pool(), "asset-a")
        .await
        .expect("load remote source");
    let listed = list_skill_remote_sources_sqlx(database.pool())
        .await
        .expect("list remote sources");

    assert_eq!(loaded.expect("loaded remote").status, "changed");
    assert_eq!(listed.len(), 1);

    drop(database);
    let _ = std::fs::remove_file(&db_path);
    let _ = std::fs::remove_file(db_path.with_extension("sqlite-wal"));
    let _ = std::fs::remove_file(db_path.with_extension("sqlite-shm"));
}

#[tokio::test]
async fn sqlx_rejects_orphan_skill_remote_source_and_cascades_on_skill_delete() {
    let db_path = std::env::temp_dir().join(format!(
        "assetiweave-skill-remote-orphan-sqlx-{}.sqlite",
        uuid::Uuid::new_v4()
    ));
    let database = asset_core::db::Database::open_async(&db_path)
        .await
        .expect("open database");
    seed_source_and_skill(database.pool()).await;
    let retained = test_remote_source();
    let mut orphan = test_remote_source();
    orphan.asset_id = "missing-asset".to_string();

    upsert_skill_remote_source_sqlx(database.pool(), &retained)
        .await
        .expect("upsert retained");
    let orphan_err = upsert_skill_remote_source_sqlx(database.pool(), &orphan)
        .await
        .expect_err("FK must reject orphan skill_upstreams row");
    assert!(
        orphan_err.to_string().contains("FOREIGN KEY")
            || orphan_err.to_string().contains("constraint")
    );

    sqlx::query("DELETE FROM skills WHERE id = 'asset-a'")
        .execute(database.pool())
        .await
        .expect("delete parent skill");
    let listed = list_skill_remote_sources_sqlx(database.pool())
        .await
        .expect("list remaining remote sources");

    assert!(
        listed.is_empty(),
        "ON DELETE CASCADE must remove upstream row"
    );
    drop(database);
    let _ = std::fs::remove_file(&db_path);
    let _ = std::fs::remove_file(db_path.with_extension("sqlite-wal"));
    let _ = std::fs::remove_file(db_path.with_extension("sqlite-shm"));
}

async fn seed_source_and_skill(pool: &sqlx::SqlitePool) {
    let asset = test_asset();
    sqlx::query(
        "INSERT INTO skill_sources (id, name, origin_type, root_path, created_at, updated_at)
         VALUES (?1, ?1, 'local_folder', '/tmp/source-a', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
    )
    .bind(&asset.source_id)
    .execute(pool)
    .await
    .expect("seed skill source");
    crate::catalog::asset_repo::replace_source_assets_sqlx(
        pool,
        &asset.source_id,
        std::slice::from_ref(&asset),
    )
    .await
    .expect("replace source assets");
}

fn test_asset() -> Asset {
    Asset {
        id: "asset-a".to_string(),
        source_id: "source-a".to_string(),
        slug: "Skill-A".to_string(),
        name: "Skill A".to_string(),
        kind: AssetKind::Skill,
        detector_id: "legacy.classifier".to_string(),
        detector_version: 1,
        format: AssetFormat::Directory,
        relative_path: "skill-a".to_string(),
        stored_path: "/tmp/source-a/skill-a".to_string(),
        entry_file: Some("/tmp/source-a/skill-a/SKILL.md".to_string()),
        description: None,
        invocation_mode: Default::default(),
        content_hash: Some("hash-a".to_string()),
        metadata: Default::default(),
        discovered_at: "2026-01-01T00:00:00Z".to_string(),
        updated_at: "2026-01-01T00:00:00Z".to_string(),
    }
}

fn test_remote_source() -> SkillRemoteSource {
    SkillRemoteSource {
        asset_id: "asset-a".to_string(),
        provider: "github".to_string(),
        source_url: "https://github.com/example/repo/tree/main/skill".to_string(),
        repo_url: "https://github.com/example/repo.git".to_string(),
        branch: "main".to_string(),
        path: Some("skill".to_string()),
        acquired_at: "2026-01-01T00:00:00Z".to_string(),
        acquired_tree_sha: Some("old-tree".to_string()),
        local_content_hash: Some("local".to_string()),
        last_checked_at: None,
        latest_tree_sha: None,
        status: "unknown".to_string(),
        message: None,
    }
}

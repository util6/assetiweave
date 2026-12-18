use super::*;

#[tokio::test]
async fn sqlx_asset_repo_replaces_filters_and_updates_descriptions() {
    let db_path = std::env::temp_dir().join(format!(
        "assetiweave-asset-sqlx-{}.sqlite",
        uuid::Uuid::new_v4()
    ));
    let database = crate::backend::store::Database::open_async(&db_path)
        .await
        .expect("open database");
    sqlx::query(
        "INSERT INTO skill_sources (id, name, origin_type, root_path, created_at, updated_at)
         VALUES ('source-a', 'source-a', 'local_folder', '/tmp/source-a', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
    )
    .execute(database.pool())
    .await
    .expect("seed skill source");
    let mut skill = test_asset("skill-a", AssetKind::Skill);
    skill.slug = "custom-skill-slug".to_string();
    skill.invocation_mode = crate::backend::domain::SkillInvocationMode::ManualOnly;
    skill.metadata = crate::backend::domain::SkillMetadata {
        entry_bytes: 25 * 1024,
        entry_lines: 810,
        exceeds_line_budget: true,
        exceeds_byte_budget: false,
        exceeds_preload_budget: true,
        has_scripts: true,
        has_references: false,
    };
    let rule = test_asset("design", AssetKind::Rule);

    replace_source_assets_sqlx(database.pool(), "source-a", &[skill.clone(), rule])
        .await
        .expect("replace source assets");
    let scoped_assets = load_assets_sqlx(database.pool(), Some(AssetKind::Skill))
        .await
        .expect("load scoped assets");
    let loaded_skill = load_asset_sqlx(database.pool(), &skill.id)
        .await
        .expect("load asset");
    let missing_asset = load_asset_sqlx(database.pool(), "missing")
        .await
        .expect("load missing asset");
    skill.description = Some("Updated".to_string());
    update_asset_description_sqlx(database.pool(), &skill)
        .await
        .expect("update description");
    let all_assets = load_assets_sqlx(database.pool(), None)
        .await
        .expect("load all assets");

    assert_eq!(scoped_assets.len(), 1);
    assert_eq!(scoped_assets[0].name, "skill-a");
    assert_eq!(scoped_assets[0].slug, "custom-skill-slug");
    assert_eq!(
        scoped_assets[0].invocation_mode,
        crate::backend::domain::SkillInvocationMode::ManualOnly
    );
    assert!(scoped_assets[0].metadata.exceeds_line_budget);
    assert!(scoped_assets[0].metadata.exceeds_preload_budget);
    assert!(scoped_assets[0].metadata.has_scripts);
    assert!(!scoped_assets[0].metadata.has_references);
    assert_eq!(loaded_skill.expect("load asset by id").id, skill.id);
    assert!(missing_asset.is_none());
    let updated = all_assets
        .iter()
        .find(|asset| asset.id == "asset-skill-a")
        .expect("updated asset");
    assert_eq!(updated.description.as_deref(), Some("Updated"));

    drop(database);
    let _ = std::fs::remove_file(&db_path);
    let _ = std::fs::remove_file(db_path.with_extension("sqlite-wal"));
    let _ = std::fs::remove_file(db_path.with_extension("sqlite-shm"));
}

fn test_asset(name: &str, kind: AssetKind) -> Asset {
    Asset {
        id: format!("asset-{name}"),
        source_id: "source-a".to_string(),
        slug: name.to_string(),
        name: name.to_string(),
        kind,
        detector_id: "legacy.classifier".to_string(),
        detector_version: 1,
        format: AssetFormat::Markdown,
        relative_path: format!("{name}.md"),
        stored_path: format!("/tmp/{name}.md"),
        entry_file: None,
        description: None,
        invocation_mode: Default::default(),
        content_hash: None,
        metadata: Default::default(),
        discovered_at: "2026-01-01T00:00:00Z".to_string(),
        updated_at: "2026-01-01T00:00:00Z".to_string(),
    }
}

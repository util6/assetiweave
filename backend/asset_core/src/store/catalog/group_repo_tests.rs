use super::*;
use crate::backend::domain::{AssetFormat, AssetKind, StateDomain};
use crate::backend::store::load_state_revisions_sqlx;

#[test]
fn resolves_manual_and_rule_members_without_duplicates() {
    let assets = vec![
        test_asset("frontend-ui", "source-a", "frontend/frontend-ui"),
        test_asset("tampermonkey", "source-b", "scripts/tampermonkey"),
        test_asset("rust-api", "source-a", "backend/rust-api"),
    ];
    let group = test_group(AssetGroupRules {
        source_ids: vec!["source-a".to_string()],
        relative_path_globs: vec!["frontend/**".to_string()],
        name_contains: Some("ui".to_string()),
    });
    let manual_members = BTreeMap::from([(
        group.id.clone(),
        BTreeSet::from(["tampermonkey".to_string(), "frontend-ui".to_string()]),
    )]);

    let detail = build_group_detail(group, &assets, &manual_members).expect("resolve group");

    assert_eq!(detail.members.len(), 2);
    assert_eq!(
        detail
            .members
            .iter()
            .find(|member| member.asset_id == "frontend-ui")
            .map(|member| member.origin),
        Some(AssetGroupMemberOrigin::ManualAndRule)
    );
    assert_eq!(
        detail
            .members
            .iter()
            .find(|member| member.asset_id == "tampermonkey")
            .map(|member| member.origin),
        Some(AssetGroupMemberOrigin::Manual)
    );
}

#[test]
fn empty_rules_do_not_match_every_skill() {
    let group = test_group(AssetGroupRules {
        source_ids: vec![],
        relative_path_globs: vec![],
        name_contains: None,
    });
    let detail = build_group_detail(
        group,
        &[test_asset("frontend-ui", "source-a", "frontend-ui")],
        &BTreeMap::new(),
    )
    .expect("resolve group");

    assert!(detail.members.is_empty());
}

#[test]
fn rule_resolution_only_matches_skills() {
    let assets = vec![
        test_asset("frontend-ui", "source-a", "frontend-ui"),
        Asset {
            kind: AssetKind::Rule,
            detector_id: "legacy.classifier".to_string(),
            detector_version: 1,
            ..test_asset("frontend-rule", "source-a", "frontend-rule")
        },
    ];
    let group = test_group(AssetGroupRules {
        source_ids: vec!["source-a".to_string()],
        relative_path_globs: vec![],
        name_contains: Some("frontend".to_string()),
    });

    let detail = build_group_detail(group, &assets, &BTreeMap::new()).expect("resolve group");

    assert_eq!(detail.members.len(), 1);
    assert_eq!(detail.members[0].asset_id, "frontend-ui");
}

#[tokio::test]
async fn sqlx_group_repo_round_trips_members_and_cleans_orphans() {
    let db_path = std::env::temp_dir().join(format!(
        "assetiweave-group-sqlx-{}.sqlite",
        uuid::Uuid::new_v4()
    ));
    let database = crate::backend::store::Database::open_async(&db_path)
        .await
        .expect("open database");
    let assets = vec![
        test_asset("frontend-ui", "source-a", "frontend/frontend-ui"),
        test_asset("tampermonkey", "source-a", "scripts/tampermonkey"),
        Asset {
            kind: AssetKind::Rule,
            detector_id: "legacy.classifier".to_string(),
            detector_version: 1,
            ..test_asset("frontend-rule", "source-a", "frontend-rule")
        },
    ];
    let group = test_group(AssetGroupRules {
        source_ids: vec!["source-a".to_string()],
        relative_path_globs: vec!["frontend/**".to_string()],
        name_contains: Some("ui".to_string()),
    });

    crate::backend::store::replace_source_assets_sqlx(database.pool(), "source-a", &assets)
        .await
        .expect("replace source assets");
    upsert_asset_group_sqlx(database.pool(), &group)
        .await
        .expect("upsert asset group");
    replace_asset_group_members_sqlx(
        database.pool(),
        &group.id,
        &[
            "tampermonkey".to_string(),
            "frontend-ui".to_string(),
            "tampermonkey".to_string(),
        ],
        &assets,
    )
    .await
    .expect("replace asset group members");
    let details = load_skill_group_details_sqlx(database.pool(), &assets)
        .await
        .expect("load skill group details");
    let detail = load_skill_group_detail_sqlx(database.pool(), &group.id, &assets)
        .await
        .expect("load skill group detail");
    sqlx::query(sql::INSERT_ASSET_GROUP_MEMBER)
        .bind("default")
        .bind(&group.id)
        .bind("missing-skill")
        .bind("2026-01-01T00:00:00Z")
        .execute(database.pool())
        .await
        .expect("insert asset group member");
    delete_orphan_asset_group_members_sqlx(database.pool())
        .await
        .expect("delete orphan asset group members");
    let cleaned_detail = load_skill_group_detail_sqlx(database.pool(), &group.id, &assets)
        .await
        .expect("load cleaned skill group detail");
    delete_asset_group_sqlx(database.pool(), &group.id)
        .await
        .expect("delete asset group");
    let after_delete = load_skill_group_details_sqlx(database.pool(), &assets)
        .await
        .expect("load skill group details after delete");

    assert_eq!(details.len(), 1);
    assert_eq!(
        detail.manual_asset_ids,
        vec!["frontend-ui".to_string(), "tampermonkey".to_string()]
    );
    assert_eq!(
        detail
            .members
            .iter()
            .find(|member| member.asset_id == "frontend-ui")
            .map(|member| member.origin),
        Some(AssetGroupMemberOrigin::ManualAndRule)
    );
    assert!(!cleaned_detail
        .manual_asset_ids
        .iter()
        .any(|asset_id| asset_id == "missing-skill"));
    assert!(after_delete.is_empty());

    drop(database);
    cleanup_database(&db_path);
}

#[tokio::test]
async fn sqlx_group_repo_writes_bump_asset_sources_revision_in_same_transaction() {
    let db_path = std::env::temp_dir().join(format!(
        "assetiweave-group-revisions-{}.sqlite",
        uuid::Uuid::new_v4()
    ));
    let database = crate::backend::store::Database::open_async(&db_path)
        .await
        .expect("open database");
    let assets = vec![
        test_asset("frontend-ui", "source-a", "frontend/frontend-ui"),
        test_asset("tampermonkey", "source-a", "scripts/tampermonkey"),
    ];
    crate::backend::store::replace_source_assets_sqlx(database.pool(), "source-a", &assets)
        .await
        .expect("replace source assets");
    let baseline = load_state_revisions_sqlx(database.pool())
        .await
        .expect("read baseline revisions");
    let asset_baseline = baseline.revision(StateDomain::AssetSources);

    let mut group = test_group(AssetGroupRules {
        source_ids: vec![],
        relative_path_globs: vec![],
        name_contains: None,
    });
    upsert_asset_group_sqlx(database.pool(), &group)
        .await
        .expect("create asset group");
    let after_create = load_state_revisions_sqlx(database.pool())
        .await
        .expect("read revisions after create");
    assert_eq!(
        after_create.revision(StateDomain::AssetSources),
        asset_baseline + 1,
        "creating an asset group must advance asset_sources exactly once"
    );

    group.name = "Frontend Renamed".to_string();
    upsert_asset_group_sqlx(database.pool(), &group)
        .await
        .expect("update asset group");
    let after_update = load_state_revisions_sqlx(database.pool())
        .await
        .expect("read revisions after update");
    assert_eq!(
        after_update.revision(StateDomain::AssetSources),
        asset_baseline + 2,
        "updating an asset group must advance asset_sources exactly once"
    );

    replace_asset_group_members_sqlx(
        database.pool(),
        &group.id,
        &["frontend-ui".to_string()],
        &assets,
    )
    .await
    .expect("replace asset group members");
    let after_replace = load_state_revisions_sqlx(database.pool())
        .await
        .expect("read revisions after replace");
    assert_eq!(
        after_replace.revision(StateDomain::AssetSources),
        asset_baseline + 3,
        "replacing manual members must advance asset_sources exactly once"
    );

    delete_asset_group_sqlx(database.pool(), &group.id)
        .await
        .expect("delete asset group");
    let after_delete = load_state_revisions_sqlx(database.pool())
        .await
        .expect("read revisions after delete");
    assert_eq!(
        after_delete.revision(StateDomain::AssetSources),
        asset_baseline + 4,
        "deleting an asset group must advance asset_sources exactly once"
    );

    // A rejected write must leave the revision untouched (same transaction).
    let failed = replace_asset_group_members_sqlx(
        database.pool(),
        &group.id,
        &["missing-skill".to_string()],
        &assets,
    )
    .await;
    assert!(failed.is_err(), "missing group/member must fail");
    let after_failed = load_state_revisions_sqlx(database.pool())
        .await
        .expect("read revisions after failed write");
    assert_eq!(
        after_failed.revision(StateDomain::AssetSources),
        asset_baseline + 4,
        "a rejected group write must not advance asset_sources"
    );
    for domain in [
        StateDomain::Conversations,
        StateDomain::Adapters,
        StateDomain::Accounts,
        StateDomain::Settings,
    ] {
        assert_eq!(
            after_failed.revision(domain),
            baseline.revision(domain),
            "domain {domain} must not move for asset group writes"
        );
    }

    drop(database);
    cleanup_database(&db_path);
}

#[tokio::test]
async fn create_asset_group_with_members_is_atomic_and_bumps_revision_once() {
    let db_path = std::env::temp_dir().join(format!(
        "assetiweave-group-atomic-create-{}.sqlite",
        uuid::Uuid::new_v4()
    ));
    let database = crate::backend::store::Database::open_async(&db_path)
        .await
        .expect("open database");
    let mut rule_asset = test_asset("rule-only", "source-a", "rules/rule-only");
    rule_asset.kind = AssetKind::Rule;
    let assets = vec![
        test_asset("frontend-ui", "source-a", "frontend/frontend-ui"),
        test_asset("tampermonkey", "source-a", "scripts/tampermonkey"),
        rule_asset,
    ];
    crate::backend::store::replace_source_assets_sqlx(database.pool(), "source-a", &assets)
        .await
        .expect("replace source assets");
    let baseline = load_state_revisions_sqlx(database.pool())
        .await
        .expect("read baseline revisions");
    let asset_baseline = baseline.revision(StateDomain::AssetSources);

    let invalid_group = AssetGroup {
        id: "atomic-invalid".to_string(),
        ..test_group(AssetGroupRules {
            source_ids: vec![],
            relative_path_globs: vec![],
            name_contains: None,
        })
    };

    for invalid_member in ["missing-skill", "rule-only"] {
        let error = create_asset_group_with_members_sqlx(
            database.pool(),
            &invalid_group,
            &[invalid_member.to_string()],
            &assets,
        )
        .await
        .expect_err("invalid member must roll back the whole create");
        assert!(matches!(
            error,
            crate::backend::store::StoreError::Validation(_)
        ));

        let group_count: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM asset_groups WHERE id = ?1")
                .bind(&invalid_group.id)
                .fetch_one(database.pool())
                .await
                .expect("count groups");
        let member_count: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM asset_group_members WHERE group_id = ?1")
                .bind(&invalid_group.id)
                .fetch_one(database.pool())
                .await
                .expect("count members");
        assert_eq!(group_count, 0, "failed atomic create must leave no group");
        assert_eq!(
            member_count, 0,
            "failed atomic create must leave no members"
        );
        let after_failed = load_state_revisions_sqlx(database.pool())
            .await
            .expect("read revisions after failed create");
        assert_eq!(
            after_failed.revision(StateDomain::AssetSources),
            asset_baseline,
            "rejected atomic create must not advance asset_sources"
        );
    }

    let valid_group = AssetGroup {
        id: "atomic-valid".to_string(),
        ..test_group(AssetGroupRules {
            source_ids: vec![],
            relative_path_globs: vec![],
            name_contains: None,
        })
    };
    create_asset_group_with_members_sqlx(
        database.pool(),
        &valid_group,
        &[
            "tampermonkey".to_string(),
            "frontend-ui".to_string(),
            "tampermonkey".to_string(),
        ],
        &assets,
    )
    .await
    .expect("atomic create with members");
    let after_create = load_state_revisions_sqlx(database.pool())
        .await
        .expect("read revisions after create");
    assert_eq!(
        after_create.revision(StateDomain::AssetSources),
        asset_baseline + 1,
        "atomic group + members create must advance asset_sources exactly once"
    );
    let detail = load_skill_group_detail_sqlx(database.pool(), &valid_group.id, &assets)
        .await
        .expect("load created group detail");
    assert_eq!(
        detail.manual_asset_ids,
        vec!["frontend-ui".to_string(), "tampermonkey".to_string()]
    );

    drop(database);
    cleanup_database(&db_path);
}

fn test_group(rules: AssetGroupRules) -> AssetGroup {
    AssetGroup {
        id: "frontend".to_string(),
        name: "Frontend".to_string(),
        description: None,
        color: "#10b981".to_string(),
        asset_kind: AssetKind::Skill,
        display_icon: None,
        icon_svg: None,
        enabled: true,
        sort_order: 0,
        rules,
        created_at: "2026-01-01T00:00:00Z".to_string(),
        updated_at: "2026-01-01T00:00:00Z".to_string(),
    }
}

fn cleanup_database(db_path: &std::path::Path) {
    let _ = std::fs::remove_file(db_path);
    let _ = std::fs::remove_file(db_path.with_extension("sqlite-wal"));
    let _ = std::fs::remove_file(db_path.with_extension("sqlite-shm"));
}

fn test_asset(id: &str, source_id: &str, relative_path: &str) -> Asset {
    Asset {
        id: id.to_string(),
        source_id: source_id.to_string(),
        name: id.to_string(),
        kind: AssetKind::Skill,
        detector_id: "legacy.classifier".to_string(),
        detector_version: 1,
        format: AssetFormat::Directory,
        relative_path: relative_path.to_string(),
        stored_path: format!("/tmp/{relative_path}"),
        entry_file: Some("SKILL.md".to_string()),
        description: None,
        content_hash: None,
        discovered_at: "2026-01-01T00:00:00Z".to_string(),
        updated_at: "2026-01-01T00:00:00Z".to_string(),
    }
}

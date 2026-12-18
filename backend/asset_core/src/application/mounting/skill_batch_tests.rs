use super::*;
use crate::backend::application::mounting::test_support::*;
use crate::backend::application::mounting::types::TargetProfileInput;
use crate::backend::domain::catalog::{Asset, AssetKind};
use crate::backend::domain::mounting::{
    AppKind, AssetGroupRules, DeploymentStrategy, PhysicalMountStateDto, TargetProfile,
};
use std::fs;
use std::path::PathBuf;

fn empty_rules() -> AssetGroupRules {
    AssetGroupRules {
        source_ids: vec![],
        relative_path_globs: vec![],
        name_contains: None,
    }
}

async fn add_profile(ctx: &TestMountContext, suffix: &str) -> (TargetProfile, PathBuf) {
    let target_dir = ctx.root.join(format!("target-{suffix}"));
    fs::create_dir_all(&target_dir).expect("create second target dir");
    let profile = ctx
        .service
        .create_profile(TargetProfileInput {
            id: Some(format!("profile-{suffix}")),
            name: format!("Profile {suffix}"),
            app_kind: Some(AppKind::Custom),
            target_provider_id: None,
            target_paths: Some(vec![target_dir.to_string_lossy().to_string()]),
            supported_kinds: Some(vec![AssetKind::Skill]),
            deployment_strategy: Some(DeploymentStrategy::SymlinkToSource),
            enabled: Some(true),
            include: None,
            exclude: None,
            safety: None,
            ..Default::default()
        })
        .await
        .expect("create second profile");
    (profile, target_dir)
}

async fn add_same_name_duplicate(ctx: &TestMountContext, id: &str, name: &str) -> Asset {
    let dup_dir = ctx.root.join("sources").join(id);
    fs::create_dir_all(&dup_dir).expect("create duplicate dir");
    fs::write(dup_dir.join("SKILL.md"), "dup skill").unwrap();
    let mut duplicate = fixture_asset(id, &ctx.asset_a.source_id, &dup_dir);
    duplicate.name = name.to_string();
    duplicate.relative_path = id.to_string();
    ctx.replace_source_assets(&[ctx.asset_a.clone(), ctx.asset_b.clone(), duplicate.clone()])
        .await;
    duplicate
}

async fn profile_mount_enabled(service: &AppService, asset_id: &str, profile_id: &str) -> bool {
    service
        .list_asset_mounts(Some(asset_id))
        .await
        .unwrap()
        .iter()
        .find(|mount| mount.profile_id == profile_id)
        .map(|mount| mount.enabled)
        .unwrap_or(false)
}

async fn add_non_skill_asset(ctx: &TestMountContext, id: &str) -> Asset {
    let dir = ctx.root.join(id);
    fs::create_dir_all(&dir).expect("create non-skill asset dir");
    let mut asset = fixture_asset(id, &ctx.asset_a.source_id, &dir);
    asset.kind = AssetKind::Prompt;
    ctx.replace_source_assets(&[ctx.asset_a.clone(), ctx.asset_b.clone(), asset.clone()])
        .await;
    asset
}

#[tokio::test]
async fn apply_skill_batch_mount_mounts_skills_across_profiles() {
    let ctx = TestMountContext::setup("batch-mount").await;
    let (profile_b, target_b) = add_profile(&ctx, "b").await;

    let outcome = ctx
        .service
        .apply_skill_batch_mount(
            vec![ctx.asset_a.id.clone(), ctx.asset_b.id.clone()],
            vec![ctx.profile.id.clone(), profile_b.id.clone()],
            true,
            false,
        )
        .await
        .expect("batch mount across profiles");

    assert!(!outcome.dry_run);
    assert!(outcome.enabled);
    assert_eq!(outcome.requested_count, 4);
    assert_eq!(outcome.updated_count, 4);
    assert_eq!(outcome.error_count, 0);
    assert!(outcome.errors.is_empty());
    assert_eq!(outcome.results.len(), 2);
    for entry in &outcome.results {
        assert_eq!(entry.requested_count, 2);
        assert_eq!(entry.updated_count, 2);
        assert_eq!(entry.error_count, 0);
        assert_eq!(entry.results.len(), 2);
        assert!(entry.preview.is_empty());
        assert_eq!(entry.asset_ids.len(), 2);
    }

    for asset in [&ctx.asset_a, &ctx.asset_b] {
        let link_a = ctx.target_dir.join(&asset.id);
        assert!(fs::symlink_metadata(&link_a)
            .expect("symlink in first target dir")
            .file_type()
            .is_symlink());
        assert_eq!(
            fs::read_link(&link_a).unwrap().canonicalize().unwrap(),
            PathBuf::from(&asset.stored_path).canonicalize().unwrap()
        );
        let link_b = target_b.join(&asset.id);
        assert!(fs::symlink_metadata(&link_b)
            .expect("symlink in second target dir")
            .file_type()
            .is_symlink());
        assert!(profile_mount_enabled(&ctx.service, &asset.id, &ctx.profile.id).await);
        assert!(profile_mount_enabled(&ctx.service, &asset.id, &profile_b.id).await);
    }
}

#[tokio::test]
async fn apply_skill_batch_mount_dry_run_has_no_side_effects() {
    let ctx = TestMountContext::setup("batch-dry-run").await;
    let (profile_b, target_b) = add_profile(&ctx, "b").await;

    let outcome = ctx
        .service
        .apply_skill_batch_mount(
            vec![ctx.asset_a.id.clone(), ctx.asset_b.id.clone()],
            vec![ctx.profile.id.clone(), profile_b.id.clone()],
            true,
            true,
        )
        .await
        .expect("dry-run preview");

    assert!(outcome.dry_run);
    assert_eq!(outcome.requested_count, 4);
    assert_eq!(outcome.updated_count, 0);
    assert_eq!(outcome.error_count, 0);
    assert_eq!(outcome.results.len(), 2);
    for entry in &outcome.results {
        assert!(entry.results.is_empty());
        assert_eq!(entry.preview.len(), 2);
        assert!(entry
            .preview
            .iter()
            .all(|status| status.state == PhysicalMountStateDto::NotMounted));
    }
    assert!(fs::symlink_metadata(ctx.target_dir.join(&ctx.asset_a.id)).is_err());
    assert!(fs::symlink_metadata(target_b.join(&ctx.asset_a.id)).is_err());
    assert!(ctx
        .service
        .list_asset_mounts(None)
        .await
        .unwrap()
        .iter()
        .all(|mount| !mount.enabled));
}

#[tokio::test]
async fn apply_skill_batch_mount_mounts_batch_and_unmounts_batch() {
    let ctx = TestMountContext::setup("batch-unmount").await;
    let (profile_b, target_b) = add_profile(&ctx, "b").await;
    let asset_ids = vec![ctx.asset_a.id.clone(), ctx.asset_b.id.clone()];
    let profile_ids = vec![ctx.profile.id.clone(), profile_b.id.clone()];
    ctx.service
        .apply_skill_batch_mount(asset_ids.clone(), profile_ids.clone(), true, false)
        .await
        .expect("mount first");

    let unmount = ctx
        .service
        .apply_skill_batch_mount(asset_ids, profile_ids, false, false)
        .await
        .expect("batch unmount");

    assert!(!unmount.enabled);
    assert_eq!(unmount.requested_count, 4);
    assert_eq!(unmount.updated_count, 4);
    assert_eq!(unmount.error_count, 0);
    for asset in [&ctx.asset_a, &ctx.asset_b] {
        assert!(fs::symlink_metadata(ctx.target_dir.join(&asset.id)).is_err());
        assert!(fs::symlink_metadata(target_b.join(&asset.id)).is_err());
        assert!(!profile_mount_enabled(&ctx.service, &asset.id, &ctx.profile.id).await);
        assert!(!profile_mount_enabled(&ctx.service, &asset.id, &profile_b.id).await);
    }
}

#[tokio::test]
async fn apply_skill_batch_mount_rejects_same_name_conflicts_atomically_across_profiles() {
    let ctx = TestMountContext::setup("batch-conflict").await;
    let duplicate = add_same_name_duplicate(&ctx, "skill-a-dup", &ctx.asset_a.name).await;
    let (profile_b, target_b) = add_profile(&ctx, "b").await;
    let asset_ids = vec![
        ctx.asset_a.id.clone(),
        duplicate.id.clone(),
        ctx.asset_b.id.clone(),
    ];
    let profile_ids = vec![ctx.profile.id.clone(), profile_b.id.clone()];

    for dry_run in [false, true] {
        let error = ctx
            .service
            .apply_skill_batch_mount(asset_ids.clone(), profile_ids.clone(), true, dry_run)
            .await
            .expect_err("same-name candidates must be rejected atomically");
        let view = error.view();
        assert_eq!(view.code, "asset_name_conflict");
        let conflicts = view.details.expect("conflict details")["conflicts"]
            .as_array()
            .cloned()
            .expect("conflicts array");
        assert_eq!(conflicts.len(), 1);
        assert_eq!(conflicts[0]["link_name"], ctx.asset_a.name);
        assert_eq!(conflicts[0]["members"].as_array().unwrap().len(), 2);

        assert!(
            fs::symlink_metadata(ctx.target_dir.join(&ctx.asset_a.id)).is_err(),
            "conflicting asset must not create a symlink in profile one"
        );
        assert!(
            fs::symlink_metadata(ctx.target_dir.join(&ctx.asset_b.id)).is_err(),
            "non-conflicting asset must stay untouched in profile one"
        );
        assert!(fs::symlink_metadata(target_b.join(&ctx.asset_a.id)).is_err());
        assert!(fs::symlink_metadata(target_b.join(&ctx.asset_b.id)).is_err());
        assert!(ctx
            .service
            .list_asset_mounts(None)
            .await
            .unwrap()
            .iter()
            .all(|mount| !mount.enabled));
    }
}

#[tokio::test]
async fn unmount_all_managed_skill_mounts_gates_and_clears_profiles() {
    let ctx = TestMountContext::setup("unmount-all").await;
    let (profile_b, target_b) = add_profile(&ctx, "b").await;
    let asset_ids = vec![ctx.asset_a.id.clone(), ctx.asset_b.id.clone()];
    let profile_ids = vec![ctx.profile.id.clone(), profile_b.id.clone()];
    ctx.service
        .apply_skill_batch_mount(asset_ids, profile_ids.clone(), true, false)
        .await
        .expect("mount first");

    let gate_error = ctx
        .service
        .unmount_all_managed_skill_mounts(profile_ids.clone(), false, false)
        .await
        .expect_err("--all without --yes must fail validation");
    assert!(matches!(gate_error, AppError::Validation(_)));
    assert!(gate_error.to_string().contains("--yes"));

    let preview = ctx
        .service
        .unmount_all_managed_skill_mounts(profile_ids.clone(), true, false)
        .await
        .expect("dry-run preview does not require --yes");
    assert!(preview.dry_run);
    assert_eq!(preview.requested_count, 4);
    assert_eq!(preview.updated_count, 0);
    assert_eq!(preview.error_count, 0);
    for entry in &preview.results {
        assert!(entry.results.is_empty());
        assert_eq!(entry.preview.len(), 2);
        assert!(entry
            .preview
            .iter()
            .all(|status| status.state == PhysicalMountStateDto::Mounted));
    }
    assert!(fs::symlink_metadata(ctx.target_dir.join(&ctx.asset_a.id)).is_ok());
    assert!(fs::symlink_metadata(target_b.join(&ctx.asset_b.id)).is_ok());

    let outcome = ctx
        .service
        .unmount_all_managed_skill_mounts(profile_ids, false, true)
        .await
        .expect("--all --yes clears enabled mounts");
    assert_eq!(outcome.requested_count, 4);
    assert_eq!(outcome.updated_count, 4);
    assert_eq!(outcome.error_count, 0);
    for asset in [&ctx.asset_a, &ctx.asset_b] {
        assert!(fs::symlink_metadata(ctx.target_dir.join(&asset.id)).is_err());
        assert!(fs::symlink_metadata(target_b.join(&asset.id)).is_err());
        assert!(!profile_mount_enabled(&ctx.service, &asset.id, &ctx.profile.id).await);
        assert!(!profile_mount_enabled(&ctx.service, &asset.id, &profile_b.id).await);
    }
}

#[tokio::test]
async fn apply_skill_batch_mount_rejects_non_skill_assets() {
    let ctx = TestMountContext::setup("batch-non-skill").await;
    let prompt = add_non_skill_asset(&ctx, "prompt-only").await;
    assert!(
        crate::backend::store::load_asset_sqlx(ctx.service.db.pool(), &prompt.id)
            .await
            .unwrap()
            .is_none(),
        "non-skill assets must not be persisted into the skills table"
    );

    for (asset_ids, dry_run) in [
        (vec![prompt.id.clone()], false),
        (vec![ctx.asset_a.id.clone(), prompt.id.clone()], true),
    ] {
        let error = ctx
            .service
            .apply_skill_batch_mount(asset_ids, vec![ctx.profile.id.clone()], true, dry_run)
            .await
            .expect_err("non-skill asset must be rejected");
        assert!(
            matches!(error, AppError::NotFound(_) | AppError::Validation(_)),
            "unexpected error variant: {error}"
        );
    }

    assert!(fs::symlink_metadata(ctx.target_dir.join(&ctx.asset_a.id)).is_err());
    assert!(fs::symlink_metadata(ctx.target_dir.join(&prompt.id)).is_err());
    assert!(ctx
        .service
        .list_asset_mounts(None)
        .await
        .unwrap()
        .iter()
        .all(|mount| !mount.enabled));
}

#[tokio::test]
async fn unmount_all_managed_skill_mounts_rejects_non_skill_fk_and_clears_skills() {
    let ctx = TestMountContext::setup("unmount-all-skills-only").await;
    let prompt = add_non_skill_asset(&ctx, "prompt-mounted").await;
    let fk_error = crate::backend::store::set_asset_mount_sqlx(
        ctx.service.db.pool(),
        &prompt.id,
        &ctx.profile.id,
        true,
        DeploymentStrategy::SymlinkToSource,
    )
    .await
    .expect_err("non-skill mount intent must be rejected by FK on skills");
    assert!(
        fk_error.to_string().contains("FOREIGN KEY") || fk_error.to_string().contains("constraint"),
        "unexpected FK error: {fk_error}"
    );
    ctx.service
        .apply_skill_batch_mount(
            vec![ctx.asset_a.id.clone()],
            vec![ctx.profile.id.clone()],
            true,
            false,
        )
        .await
        .expect("mount skill a");

    let outcome = ctx
        .service
        .unmount_all_managed_skill_mounts(vec![ctx.profile.id.clone()], false, true)
        .await
        .expect("unmount all managed skill mounts");
    assert_eq!(outcome.requested_count, 1);
    assert_eq!(outcome.updated_count, 1);
    assert_eq!(outcome.error_count, 0);
    assert_eq!(outcome.results.len(), 1);
    assert_eq!(outcome.results[0].asset_ids, vec![ctx.asset_a.id.clone()]);

    assert!(fs::symlink_metadata(ctx.target_dir.join(&ctx.asset_a.id)).is_err());
}

#[tokio::test]
async fn apply_skill_group_union_mount_mounts_deduped_union_across_profiles() {
    let ctx = TestMountContext::setup("group-union").await;
    let all_assets = [ctx.asset_a.clone(), ctx.asset_b.clone()];
    let group_one = ctx
        .create_group_with_assets("Group One", empty_rules(), &[&ctx.asset_a.id], &all_assets)
        .await;
    let group_two = ctx
        .create_group_with_assets(
            "Group Two",
            empty_rules(),
            &[&ctx.asset_a.id, &ctx.asset_b.id],
            &all_assets,
        )
        .await;
    let (profile_b, target_b) = add_profile(&ctx, "b").await;
    let group_ids = vec![group_one.id.clone(), group_two.id.clone()];
    let profile_ids = vec![ctx.profile.id.clone(), profile_b.id.clone()];

    let preview = ctx
        .service
        .apply_skill_group_union_mount(group_ids.clone(), profile_ids.clone(), true, true, false)
        .await
        .expect("group union dry-run preview");
    assert!(preview.dry_run);
    assert_eq!(preview.requested_count, 4);
    assert_eq!(preview.updated_count, 0);
    assert_eq!(preview.error_count, 0);
    assert_eq!(preview.groups.len(), 2);
    assert_eq!(preview.groups[0].group_id, group_one.id);
    assert_eq!(preview.groups[0].member_count, 1);
    assert_eq!(preview.groups[1].member_count, 2);
    assert_eq!(preview.results.len(), 2);
    for entry in &preview.results {
        assert_eq!(entry.preview.len(), 2);
        assert!(entry.results.is_empty());
    }
    assert!(fs::symlink_metadata(ctx.target_dir.join(&ctx.asset_a.id)).is_err());
    assert!(fs::symlink_metadata(target_b.join(&ctx.asset_b.id)).is_err());

    let outcome = ctx
        .service
        .apply_skill_group_union_mount(group_ids.clone(), profile_ids.clone(), true, false, false)
        .await
        .expect("group union mount");
    assert_eq!(outcome.requested_count, 4);
    assert_eq!(outcome.updated_count, 4);
    assert_eq!(outcome.error_count, 0);
    assert_eq!(outcome.group_ids, group_ids);
    for asset in [&ctx.asset_a, &ctx.asset_b] {
        assert!(fs::symlink_metadata(ctx.target_dir.join(&asset.id))
            .expect("symlink in profile one")
            .file_type()
            .is_symlink());
        assert!(fs::symlink_metadata(target_b.join(&asset.id))
            .expect("symlink in profile two")
            .file_type()
            .is_symlink());
        assert!(profile_mount_enabled(&ctx.service, &asset.id, &ctx.profile.id).await);
        assert!(profile_mount_enabled(&ctx.service, &asset.id, &profile_b.id).await);
    }
}

#[tokio::test]
async fn apply_skill_group_union_unmount_requires_yes_and_removes_members() {
    let ctx = TestMountContext::setup("group-union-unmount").await;
    let all_assets = [ctx.asset_a.clone(), ctx.asset_b.clone()];
    let group = ctx
        .create_group_with_assets(
            "Group Union",
            empty_rules(),
            &[&ctx.asset_a.id, &ctx.asset_b.id],
            &all_assets,
        )
        .await;
    let (profile_b, target_b) = add_profile(&ctx, "b").await;
    let group_ids = vec![group.id.clone()];
    let profile_ids = vec![ctx.profile.id.clone(), profile_b.id.clone()];
    ctx.service
        .apply_skill_group_union_mount(group_ids.clone(), profile_ids.clone(), true, false, false)
        .await
        .expect("mount union first");

    let gate_error = ctx
        .service
        .apply_skill_group_union_mount(group_ids.clone(), profile_ids.clone(), false, false, false)
        .await
        .expect_err("group unmount without --yes must fail validation");
    assert!(matches!(gate_error, AppError::Validation(_)));
    assert!(gate_error.to_string().contains("--yes"));

    let dry_run = ctx
        .service
        .apply_skill_group_union_mount(group_ids.clone(), profile_ids.clone(), false, true, false)
        .await
        .expect("group unmount dry-run preview");
    assert!(dry_run.dry_run);
    assert_eq!(dry_run.requested_count, 4);
    assert_eq!(dry_run.updated_count, 0);
    assert!(dry_run
        .results
        .iter()
        .flat_map(|entry| &entry.preview)
        .all(|status| status.state == PhysicalMountStateDto::Mounted));
    assert!(fs::symlink_metadata(ctx.target_dir.join(&ctx.asset_a.id)).is_ok());

    let outcome = ctx
        .service
        .apply_skill_group_union_mount(group_ids, profile_ids, false, false, true)
        .await
        .expect("group unmount with --yes");
    assert_eq!(outcome.requested_count, 4);
    assert_eq!(outcome.updated_count, 4);
    assert_eq!(outcome.error_count, 0);
    for asset in [&ctx.asset_a, &ctx.asset_b] {
        assert!(fs::symlink_metadata(ctx.target_dir.join(&asset.id)).is_err());
        assert!(fs::symlink_metadata(target_b.join(&asset.id)).is_err());
        assert!(!profile_mount_enabled(&ctx.service, &asset.id, &ctx.profile.id).await);
        assert!(!profile_mount_enabled(&ctx.service, &asset.id, &profile_b.id).await);
    }
}

#[tokio::test]
async fn apply_skill_group_union_mount_rejects_same_name_conflicts_across_groups() {
    let ctx = TestMountContext::setup("group-union-conflict").await;
    let duplicate = add_same_name_duplicate(&ctx, "skill-a-dup", &ctx.asset_a.name).await;
    let all_assets = [ctx.asset_a.clone(), ctx.asset_b.clone(), duplicate.clone()];
    let group_one = ctx
        .create_group_with_assets("Group One", empty_rules(), &[&ctx.asset_a.id], &all_assets)
        .await;
    let group_two = ctx
        .create_group_with_assets("Group Two", empty_rules(), &[&duplicate.id], &all_assets)
        .await;
    let (profile_b, target_b) = add_profile(&ctx, "b").await;

    let error = ctx
        .service
        .apply_skill_group_union_mount(
            vec![group_one.id.clone(), group_two.id.clone()],
            vec![ctx.profile.id.clone(), profile_b.id.clone()],
            true,
            false,
            false,
        )
        .await
        .expect_err("union-wide same-name conflict must reject the batch");
    let view = error.view();
    assert_eq!(view.code, "asset_name_conflict");
    let conflicts = view.details.expect("conflict details")["conflicts"]
        .as_array()
        .cloned()
        .expect("conflicts array");
    assert_eq!(conflicts.len(), 1);
    assert_eq!(conflicts[0]["link_name"], ctx.asset_a.name);
    assert_eq!(conflicts[0]["members"].as_array().unwrap().len(), 2);

    assert!(fs::symlink_metadata(ctx.target_dir.join(&ctx.asset_a.id)).is_err());
    assert!(fs::symlink_metadata(target_b.join(&ctx.asset_a.id)).is_err());
    assert!(ctx
        .service
        .list_asset_mounts(None)
        .await
        .unwrap()
        .iter()
        .all(|mount| !mount.enabled));
}

#[tokio::test]
async fn apply_skill_group_union_mount_rejects_disabled_mount_but_allows_disabled_unmount() {
    let ctx = TestMountContext::setup("group-union-disabled").await;
    let all_assets = [ctx.asset_a.clone(), ctx.asset_b.clone()];
    let mut group = ctx
        .create_group_with_assets(
            "Dormant Group",
            empty_rules(),
            &[&ctx.asset_a.id],
            &all_assets,
        )
        .await;
    // Mount while enabled, then disable the group so unmount can remove the
    // managed mount while mount remains rejected.
    ctx.service
        .apply_skill_group_union_mount(
            vec![group.id.clone()],
            vec![ctx.profile.id.clone()],
            true,
            false,
            false,
        )
        .await
        .expect("mount enabled group");
    group.enabled = false;
    ctx.service
        .update_skill_group(group.clone())
        .await
        .expect("disable group");

    let mount_error = ctx
        .service
        .apply_skill_group_union_mount(
            vec![group.id.clone()],
            vec![ctx.profile.id.clone()],
            true,
            false,
            false,
        )
        .await
        .expect_err("disabled group cannot be mounted");
    assert!(matches!(mount_error, AppError::Validation(_)));
    assert!(mount_error.to_string().contains("asset group is disabled"));

    let preview = ctx
        .service
        .apply_skill_group_union_mount(
            vec![group.id.clone()],
            vec![ctx.profile.id.clone()],
            false,
            true,
            false,
        )
        .await
        .expect("disabled group may be previewed for unmount");
    assert_eq!(preview.requested_count, 1);
    assert_eq!(preview.updated_count, 0);
    assert_eq!(preview.error_count, 0);

    let unmounted = ctx
        .service
        .apply_skill_group_union_mount(
            vec![group.id.clone()],
            vec![ctx.profile.id.clone()],
            false,
            false,
            true,
        )
        .await
        .expect("disabled group can be unmounted");
    assert_eq!(unmounted.requested_count, 1);
    assert_eq!(unmounted.updated_count, 1);
    assert_eq!(unmounted.error_count, 0);
    assert!(fs::symlink_metadata(ctx.target_dir.join(&ctx.asset_a.id)).is_err());
    assert!(!profile_mount_enabled(&ctx.service, &ctx.asset_a.id, &ctx.profile.id).await);
}

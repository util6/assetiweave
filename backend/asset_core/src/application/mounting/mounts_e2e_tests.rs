use crate::backend::application::mounting::test_support::*;
use crate::backend::application::mounting::types::SkillGroupExclusiveMountInput;
use crate::backend::application::AppError;
use crate::backend::domain::mounting::{AssetGroupRules, PhysicalMountStateDto};
use std::fs;
use std::path::PathBuf;

#[tokio::test]
async fn test_e2e_mount_and_unmount_closed_loop() {
    let ctx = TestMountContext::setup("closed-loop").await;
    let target_a = ctx.target_path(&ctx.asset_a);

    let initial = ctx
        .service
        .list_asset_mounts(Some(&ctx.asset_a.id))
        .await
        .unwrap();
    assert!(initial.is_empty() || !initial[0].enabled);
    assert!(!target_a.exists());

    // 1. 挂载后：物理软链接存在，list_asset_mounts 返回 enabled = true
    let mount_res = ctx
        .service
        .mount_asset_by_id(&ctx.asset_a.id, &ctx.profile.id)
        .await
        .unwrap();
    assert!(mount_res.mount.enabled);
    assert_eq!(mount_res.status.state, PhysicalMountStateDto::Mounted);
    assert!(fs::symlink_metadata(&target_a)
        .unwrap()
        .file_type()
        .is_symlink());
    assert_eq!(
        fs::read_link(&target_a).unwrap().canonicalize().unwrap(),
        PathBuf::from(&ctx.asset_a.stored_path)
            .canonicalize()
            .unwrap()
    );
    ctx.assert_mount_enabled(&ctx.asset_a.id, true).await;

    // 2. 卸载后：物理软链接被删除，list_asset_mounts 返回 enabled = false
    let unmount_res = ctx
        .service
        .unmount_asset_by_id(&ctx.asset_a.id, &ctx.profile.id)
        .await
        .unwrap();
    assert!(!unmount_res.mount.enabled);
    assert_eq!(unmount_res.status.state, PhysicalMountStateDto::NotMounted);
    assert!(
        fs::symlink_metadata(&target_a).is_err(),
        "物理软链接应被删除"
    );
    ctx.assert_mount_enabled(&ctx.asset_a.id, false).await;
}

#[tokio::test]
async fn test_e2e_external_manual_symlink_consistency_and_unmount() {
    let ctx = TestMountContext::setup("manual-symlink").await;
    let target_b = ctx.target_path(&ctx.asset_b);

    // 预先通过 symlink 手动创建指向源资产目录的软链接
    #[cfg(unix)]
    std::os::unix::fs::symlink(&ctx.asset_b.stored_path, &target_b).unwrap();
    assert!(fs::symlink_metadata(&target_b)
        .unwrap()
        .file_type()
        .is_symlink());

    // 挂载状态刷新前：asset_mounts 未记录或 enabled = false
    let initial = ctx
        .service
        .list_asset_mounts(Some(&ctx.asset_b.id))
        .await
        .unwrap();
    assert!(initial.is_empty() || !initial.iter().any(|m| m.enabled));

    // 调用挂载状态刷新：asset_mounts enabled 自动同步为 true
    let statuses = ctx
        .service
        .refresh_asset_mount_statuses(None)
        .await
        .unwrap();
    let status_b = statuses
        .iter()
        .find(|s| s.asset_id == ctx.asset_b.id && s.profile_id == ctx.profile.id)
        .unwrap();
    assert_eq!(status_b.state, PhysicalMountStateDto::Mounted);
    ctx.assert_mount_enabled(&ctx.asset_b.id, true).await;

    // 单项卸载：外部手动软链接被顺利删除，enabled 同步为 false
    let unmount_res = ctx
        .service
        .unmount_asset_by_id(&ctx.asset_b.id, &ctx.profile.id)
        .await
        .unwrap();
    assert!(!unmount_res.mount.enabled);
    assert!(
        fs::symlink_metadata(&target_b).is_err(),
        "外部软链接必须被物理删除"
    );
    ctx.assert_mount_enabled(&ctx.asset_b.id, false).await;

    // 重新创建外部手动软链接
    #[cfg(unix)]
    std::os::unix::fs::symlink(&ctx.asset_b.stored_path, &target_b).unwrap();
    assert!(fs::symlink_metadata(&target_b).is_ok());

    // 创建仅包含 asset_a 的分组
    let group = ctx
        .create_exclusive_group("Exclusive Group", &[&ctx.asset_a.id])
        .await;

    // 分组互斥挂载预览：外部手动软链接不再被跳过，纳入 unmount 清单
    let input = SkillGroupExclusiveMountInput {
        group_ids: vec![group.id.clone()],
        profile_id: ctx.profile.id.clone(),
        mount_selected: true,
        dry_run: false,
    };
    let preview = ctx
        .service
        .preview_skill_group_exclusive_mount(input.clone())
        .await
        .unwrap();
    assert_eq!(preview.mount.len(), 1);
    assert_eq!(preview.mount[0].asset_id, ctx.asset_a.id);
    assert_eq!(preview.unmount.len(), 1);
    assert_eq!(preview.unmount[0].asset_id, ctx.asset_b.id);
    assert!(preview.skipped.is_empty(), "外部手动软链接不应被跳过");

    // 执行分组互斥挂载：外部手动软链接被顺利卸载并物理删除
    let result = ctx
        .service
        .apply_skill_group_exclusive_mount(input)
        .await
        .unwrap();
    assert!(result.errors.is_empty(), "互斥挂载执行不应报错");

    let target_a = ctx.target_path(&ctx.asset_a);
    assert!(fs::symlink_metadata(&target_a)
        .unwrap()
        .file_type()
        .is_symlink());
    ctx.assert_mount_enabled(&ctx.asset_a.id, true).await;

    assert!(
        fs::symlink_metadata(&target_b).is_err(),
        "外部手动软链接应在互斥挂载中被删除"
    );
    ctx.assert_mount_enabled(&ctx.asset_b.id, false).await;
}

#[tokio::test]
async fn test_e2e_conflict_and_damage_protection_not_degraded() {
    let ctx = TestMountContext::setup("conflict-protection").await;
    let target_a = ctx.target_path(&ctx.asset_a);

    // 1. 目标路径存在普通文件（非软链接）
    fs::write(&target_a, "conflicting ordinary file").unwrap();

    let mount_err = ctx
        .service
        .mount_asset_by_id(&ctx.asset_a.id, &ctx.profile.id)
        .await
        .unwrap_err();
    assert!(matches!(mount_err, AppError::Conflict(_)));
    assert!(target_a.is_file(), "普通文件必须安全保留");
    assert_eq!(
        fs::read_to_string(&target_a).unwrap(),
        "conflicting ordinary file"
    );

    let group = ctx
        .create_exclusive_group("Conflict Group", &[&ctx.asset_a.id])
        .await;

    let input = SkillGroupExclusiveMountInput {
        group_ids: vec![group.id.clone()],
        profile_id: ctx.profile.id.clone(),
        mount_selected: true,
        dry_run: false,
    };
    let preview = ctx
        .service
        .preview_skill_group_exclusive_mount(input.clone())
        .await
        .unwrap();
    assert_eq!(preview.skipped.len(), 1);
    assert_eq!(preview.skipped[0].asset_id, ctx.asset_a.id);
    assert!(preview.skipped[0]
        .reason
        .contains("target path is occupied"));

    let res = ctx
        .service
        .apply_skill_group_exclusive_mount(input)
        .await
        .unwrap();
    assert_eq!(res.preview.skipped.len(), 1);
    assert_eq!(
        fs::read_to_string(&target_a).unwrap(),
        "conflicting ordinary file"
    );

    // 2. 目标路径存在指向其他非源资产路径的软链接（异物软链接）
    fs::remove_file(&target_a).unwrap();
    let alien_dir = ctx.root.join("alien-dir");
    fs::create_dir_all(&alien_dir).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(&alien_dir, &target_a).unwrap();

    let mount_err = ctx
        .service
        .mount_asset_by_id(&ctx.asset_a.id, &ctx.profile.id)
        .await
        .unwrap_err();
    assert!(matches!(mount_err, AppError::Conflict(_)));
    assert!(fs::symlink_metadata(&target_a)
        .unwrap()
        .file_type()
        .is_symlink());
    assert_eq!(fs::read_link(&target_a).unwrap(), alien_dir);

    let input = SkillGroupExclusiveMountInput {
        group_ids: vec![group.id.clone()],
        profile_id: ctx.profile.id.clone(),
        mount_selected: true,
        dry_run: false,
    };
    let preview = ctx
        .service
        .preview_skill_group_exclusive_mount(input)
        .await
        .unwrap();
    assert_eq!(preview.skipped.len(), 1);
    assert_eq!(preview.skipped[0].asset_id, ctx.asset_a.id);
    assert_eq!(fs::read_link(&target_a).unwrap(), alien_dir);
}

#[tokio::test]
async fn test_e2e_target_profile_deletion_guard() {
    let ctx = TestMountContext::setup("profile-deletion-guard").await;

    // 1. 挂载 asset_a
    ctx.service
        .mount_asset_by_id(&ctx.asset_a.id, &ctx.profile.id)
        .await
        .unwrap();
    let target_a = ctx.target_path(&ctx.asset_a);
    assert!(fs::symlink_metadata(&target_a)
        .unwrap()
        .file_type()
        .is_symlink());

    // 2. 存在物理处于 Mounted 状态的软链接时，拒绝删除该 Profile
    let delete_err = ctx
        .service
        .delete_profile(ctx.profile.id.clone())
        .await
        .unwrap_err();
    assert!(matches!(delete_err, AppError::Conflict(_)));
    assert!(delete_err
        .to_string()
        .contains("profile has mounted assets"));
    assert!(ctx
        .service
        .list_profiles()
        .await
        .unwrap()
        .iter()
        .any(|p| p.id == ctx.profile.id));

    // 3. 卸载后，允许顺利删除自定义 Profile
    ctx.service
        .unmount_asset_by_id(&ctx.asset_a.id, &ctx.profile.id)
        .await
        .unwrap();
    assert!(fs::symlink_metadata(&target_a).is_err());

    ctx.service
        .delete_profile(ctx.profile.id.clone())
        .await
        .unwrap();
    assert!(!ctx
        .service
        .list_profiles()
        .await
        .unwrap()
        .iter()
        .any(|p| p.id == ctx.profile.id));
}

/// #462: a batch explicit mount with two distinct assets sharing a final link
/// name must fail fast before any symlink or `asset_mounts` write happens.
#[tokio::test]
async fn test_e2e_explicit_batch_mount_rejects_same_name_conflicts_atomically() {
    let ctx = TestMountContext::setup("explicit-name-conflict").await;
    let dup_dir = ctx.root.join("sources").join("skill-a-dup");
    fs::create_dir_all(&dup_dir).unwrap();
    fs::write(dup_dir.join("SKILL.md"), "dup skill").unwrap();
    let mut duplicate = fixture_asset("skill-a-dup", &ctx.asset_a.source_id, &dup_dir);
    duplicate.name = ctx.asset_a.name.clone();
    duplicate.relative_path = "skill-a-dup".to_string();
    ctx.replace_source_assets(&[ctx.asset_a.clone(), ctx.asset_b.clone(), duplicate.clone()])
        .await;

    let error = ctx
        .service
        .apply_explicit_mount_with_progress(
            vec![
                ctx.asset_b.id.clone(),
                ctx.asset_a.id.clone(),
                duplicate.id.clone(),
            ],
            &ctx.profile.id,
            true,
            |_, _, _| Ok(()),
        )
        .await
        .expect_err("same-name candidates must be rejected before mounting");
    let view = error.view();
    assert_eq!(view.code, "asset_name_conflict");
    let details = view.details.expect("conflict details");
    let conflicts = details["conflicts"].as_array().expect("conflicts array");
    assert_eq!(conflicts.len(), 1);
    assert_eq!(conflicts[0]["link_name"], ctx.asset_a.name);
    assert_eq!(conflicts[0]["members"].as_array().unwrap().len(), 2);

    assert!(
        fs::symlink_metadata(ctx.target_path(&ctx.asset_a)).is_err(),
        "conflicting asset must not create a symlink"
    );
    assert!(
        fs::symlink_metadata(ctx.target_path(&ctx.asset_b)).is_err(),
        "non-conflicting batch member must also stay untouched"
    );
    let mounts = ctx.service.list_asset_mounts(None).await.unwrap();
    assert!(
        mounts.iter().all(|mount| !mount.enabled),
        "no asset_mounts intent may be written on conflict: {mounts:?}"
    );
}

#[tokio::test]
async fn test_e2e_explicit_batch_mount_mounts_distinct_names() {
    let ctx = TestMountContext::setup("explicit-batch-ok").await;

    let result = ctx
        .service
        .apply_explicit_mount_with_progress(
            vec![ctx.asset_a.id.clone(), ctx.asset_b.id.clone()],
            &ctx.profile.id,
            true,
            |_, _, _| Ok(()),
        )
        .await
        .expect("distinct names mount normally");

    assert_eq!(result.requested_count, 2);
    assert_eq!(result.updated_count, 2);
    assert_eq!(result.error_count, 0);
    assert!(fs::symlink_metadata(ctx.target_path(&ctx.asset_a)).is_ok());
    assert!(fs::symlink_metadata(ctx.target_path(&ctx.asset_b)).is_ok());
    ctx.assert_mount_enabled(&ctx.asset_a.id, true).await;
    ctx.assert_mount_enabled(&ctx.asset_b.id, true).await;
}

/// #462: group overlay mount resolves manual + rule members and rejects the
/// whole batch when any resolved pair shares a final link name.
#[tokio::test]
async fn test_e2e_group_mount_rejects_same_name_conflicts_from_rule_and_manual_members() {
    let ctx = TestMountContext::setup("group-name-conflict").await;
    let dup_dir = ctx.root.join("sources").join("skill-a-dup");
    fs::create_dir_all(&dup_dir).unwrap();
    fs::write(dup_dir.join("SKILL.md"), "dup skill").unwrap();
    let mut duplicate = fixture_asset("skill-a-dup", &ctx.asset_a.source_id, &dup_dir);
    duplicate.name = ctx.asset_a.name.clone();
    duplicate.relative_path = "skill-a-dup".to_string();
    let all_assets = vec![ctx.asset_a.clone(), ctx.asset_b.clone(), duplicate.clone()];
    ctx.replace_source_assets(&all_assets).await;

    let group = ctx
        .create_group_with_assets(
            "Rule And Manual",
            AssetGroupRules {
                source_ids: vec![ctx.asset_a.source_id.clone()],
                relative_path_globs: vec![],
                name_contains: Some(ctx.asset_a.name.clone()),
            },
            &[&duplicate.id, &ctx.asset_b.id],
            &all_assets,
        )
        .await;

    let error = ctx
        .service
        .apply_skill_group_mount(&group.id, &ctx.profile.id, true)
        .await
        .expect_err("resolved same-name members must reject the group mount");
    let view = error.view();
    assert_eq!(view.code, "asset_name_conflict");
    let conflicts = view.details.expect("conflict details")["conflicts"]
        .as_array()
        .cloned()
        .expect("conflicts array");
    assert_eq!(conflicts.len(), 1);
    assert_eq!(conflicts[0]["link_name"], ctx.asset_a.name);
    let member_ids = conflicts[0]["members"]
        .as_array()
        .unwrap()
        .iter()
        .map(|member| member["asset_id"].as_str().unwrap().to_string())
        .collect::<Vec<_>>();
    assert_eq!(
        member_ids,
        vec![ctx.asset_a.id.clone(), duplicate.id.clone()]
    );

    assert!(
        fs::symlink_metadata(ctx.target_path(&ctx.asset_a)).is_err(),
        "conflicting rule member must not create a symlink"
    );
    assert!(
        fs::symlink_metadata(ctx.target_path(&ctx.asset_b)).is_err(),
        "unrelated manual member must stay untouched on atomic reject"
    );
    let mounts = ctx.service.list_asset_mounts(None).await.unwrap();
    assert!(
        mounts.iter().all(|mount| !mount.enabled),
        "no asset_mounts intent may be written on conflict: {mounts:?}"
    );
}

/// #462: exclusive mount preview and apply must reject a selected set with
/// duplicate link names before planning or touching the filesystem.
#[tokio::test]
async fn test_e2e_exclusive_mount_preview_and_apply_reject_same_name_conflicts() {
    let ctx = TestMountContext::setup("exclusive-name-conflict").await;
    let dup_dir = ctx.root.join("sources").join("skill-a-dup");
    fs::create_dir_all(&dup_dir).unwrap();
    fs::write(dup_dir.join("SKILL.md"), "dup skill").unwrap();
    let mut duplicate = fixture_asset("skill-a-dup", &ctx.asset_a.source_id, &dup_dir);
    duplicate.name = ctx.asset_a.name.clone();
    duplicate.relative_path = "skill-a-dup".to_string();
    let all_assets = vec![ctx.asset_a.clone(), ctx.asset_b.clone(), duplicate.clone()];
    ctx.replace_source_assets(&all_assets).await;
    let group = ctx
        .create_group_with_assets(
            "Same Name Exclusive",
            AssetGroupRules {
                source_ids: vec![],
                relative_path_globs: vec![],
                name_contains: None,
            },
            &[&ctx.asset_a.id, &duplicate.id],
            &all_assets,
        )
        .await;
    let input = SkillGroupExclusiveMountInput {
        group_ids: vec![group.id.clone()],
        profile_id: ctx.profile.id.clone(),
        mount_selected: true,
        dry_run: false,
    };

    let preview_error = ctx
        .service
        .preview_skill_group_exclusive_mount(input.clone())
        .await
        .expect_err("preview must reject same-name selected skills");
    let preview_view = preview_error.view();
    assert_eq!(preview_view.code, "asset_name_conflict");
    assert_eq!(
        preview_view.details.expect("conflict details")["conflicts"][0]["link_name"],
        ctx.asset_a.name
    );

    let apply_error = ctx
        .service
        .apply_skill_group_exclusive_mount(input)
        .await
        .expect_err("apply must reject same-name selected skills");
    assert_eq!(apply_error.view().code, "asset_name_conflict");

    assert!(
        fs::symlink_metadata(ctx.target_path(&ctx.asset_a)).is_err(),
        "conflicting selected skill must not create a symlink"
    );
    assert!(
        fs::symlink_metadata(ctx.target_path(&ctx.asset_b)).is_err(),
        "exclusive apply must not unmount or mount anything on conflict"
    );
    let mounts = ctx.service.list_asset_mounts(None).await.unwrap();
    assert!(
        mounts.iter().all(|mount| !mount.enabled),
        "no asset_mounts intent may be written on conflict: {mounts:?}"
    );
}

/// #462: a union of multiple exclusive groups that resolves to two same-name
/// skills must be rejected as one candidate set.
#[tokio::test]
async fn test_e2e_exclusive_mount_rejects_same_name_conflicts_across_groups() {
    let ctx = TestMountContext::setup("exclusive-cross-group-conflict").await;
    let dup_dir = ctx.root.join("sources").join("skill-a-dup");
    fs::create_dir_all(&dup_dir).unwrap();
    fs::write(dup_dir.join("SKILL.md"), "dup skill").unwrap();
    let mut duplicate = fixture_asset("skill-a-dup", &ctx.asset_a.source_id, &dup_dir);
    duplicate.name = ctx.asset_a.name.clone();
    duplicate.relative_path = "skill-a-dup".to_string();
    let all_assets = vec![ctx.asset_a.clone(), ctx.asset_b.clone(), duplicate.clone()];
    ctx.replace_source_assets(&all_assets).await;
    let empty_rules = AssetGroupRules {
        source_ids: vec![],
        relative_path_globs: vec![],
        name_contains: None,
    };
    let group_one = ctx
        .create_group_with_assets(
            "Group One",
            empty_rules.clone(),
            &[&ctx.asset_a.id],
            &all_assets,
        )
        .await;
    let group_two = ctx
        .create_group_with_assets("Group Two", empty_rules, &[&duplicate.id], &all_assets)
        .await;
    let input = SkillGroupExclusiveMountInput {
        group_ids: vec![group_one.id.clone(), group_two.id.clone()],
        profile_id: ctx.profile.id.clone(),
        mount_selected: true,
        dry_run: true,
    };

    let error = ctx
        .service
        .preview_skill_group_exclusive_mount(input)
        .await
        .expect_err("cross-group same-name union must be rejected");
    let view = error.view();
    assert_eq!(view.code, "asset_name_conflict");
    let conflicts = view.details.expect("conflict details")["conflicts"]
        .as_array()
        .cloned()
        .expect("conflicts array");
    assert_eq!(conflicts.len(), 1);
    assert_eq!(conflicts[0]["members"].as_array().unwrap().len(), 2);
    assert!(fs::symlink_metadata(ctx.target_path(&ctx.asset_a)).is_err());
}

/// #389 regression: the physical symlink and the reported mount state must both
/// follow the profile's *current* stored target path. The original defect let
/// the stored path be silently rewritten to a different directory, so mounts
/// reported "success" while the host agent looked at another folder, and the
/// status refresh then flipped genuinely-mounted skills to unmounted.
#[tokio::test]
async fn test_e2e_mount_follows_the_profile_stored_target_path() {
    let ctx = TestMountContext::setup("path-follow").await;
    let old_target = ctx.target_path(&ctx.asset_a);

    ctx.service
        .mount_asset_by_id(&ctx.asset_a.id, &ctx.profile.id)
        .await
        .unwrap();
    assert!(fs::symlink_metadata(&old_target)
        .unwrap()
        .file_type()
        .is_symlink());

    // Repoint the same profile at a different directory, exactly like a saved
    // path edit does.
    let new_target_dir = ctx.root.join("target-moved");
    fs::create_dir_all(&new_target_dir).unwrap();
    let mut moved_profile = ctx.profile.clone();
    moved_profile.target_paths = vec![new_target_dir.to_string_lossy().to_string()];
    ctx.service.update_profile(moved_profile).await.unwrap();

    // The stored path moved, so the old directory no longer describes the
    // profile's mount state: the status must report NotMounted rather than
    // claiming a mount that the host agent cannot see.
    let statuses = ctx
        .service
        .refresh_asset_mount_statuses(Some(&ctx.asset_a.id))
        .await
        .unwrap();
    let moved_status = statuses
        .iter()
        .find(|status| status.profile_id == ctx.profile.id)
        .expect("status for the repointed profile");
    assert_eq!(moved_status.state, PhysicalMountStateDto::NotMounted);

    // Mounting again lands the symlink in the directory the profile now points
    // at, not in the old one.
    ctx.service
        .mount_asset_by_id(&ctx.asset_a.id, &ctx.profile.id)
        .await
        .unwrap();
    let new_target = new_target_dir.join(&ctx.asset_a.id);
    assert!(fs::symlink_metadata(&new_target)
        .unwrap()
        .file_type()
        .is_symlink());
    assert_eq!(
        fs::read_link(&new_target).unwrap().canonicalize().unwrap(),
        crate::backend::infrastructure::scanner::skill_paths::resolve_asset_path(&ctx.asset_a)
            .unwrap()
            .canonicalize()
            .unwrap()
    );

    // Unmounting removes the link the host agent actually reads.
    ctx.service
        .unmount_asset_by_id(&ctx.asset_a.id, &ctx.profile.id)
        .await
        .unwrap();
    assert!(
        fs::symlink_metadata(&new_target).is_err(),
        "卸载必须移除宿主实际加载目录中的软链接"
    );
}

/// #462 regression: exclusive mount switching from Group 1 (SourceA:tdd) to
/// Group 2 (SourceB:tdd) must unmount the outgoing managed symlink and mount
/// the incoming same-named skill in a single pass, and subsequent previews of
/// Group 2 must not report the unmounted SourceA:tdd as an occupied conflict.
#[tokio::test]
async fn test_e2e_exclusive_mount_replaces_same_name_across_sources_in_one_pass() {
    let ctx = TestMountContext::setup("exclusive-cross-source-replace").await;
    let source_b_root = ctx.root.join("sources-b");
    let skill_b_tdd_dir = source_b_root.join("skill-a");
    fs::create_dir_all(&skill_b_tdd_dir).unwrap();
    fs::write(
        skill_b_tdd_dir.join("SKILL.md"),
        "---\nname: skill-a\n---\nSource B copy\n",
    )
    .unwrap();
    let source_b = crate::backend::domain::catalog::Source {
        id: format!("source-b-{}", uuid::Uuid::new_v4().simple()),
        name: "Source B".to_string(),
        kind: crate::backend::domain::catalog::SourceKind::Local,
        root_path: source_b_root.to_string_lossy().to_string(),
        scanner_kind: crate::backend::domain::catalog::SourceScannerKind::Skill,
        source_origin: crate::backend::domain::catalog::SourceOrigin::LocalFolder,
        repo_root: None,
        scan_root: String::new(),
        git_remote_url: None,
        git_branch: None,
        git_commit_sha: None,
        git_last_fetched_at: None,
        git_sync_status: None,
        origin_app_kind: None,
        origin_provider_id: None,
        include_globs: vec!["**/SKILL.md".to_string()],
        exclude_globs: Vec::new(),
        default_kind: Some(crate::backend::domain::catalog::AssetKind::Skill),
        enabled: true,
        priority: 0,
        last_scanned_at: None,
        last_scan_status: None,
    };
    crate::backend::store::upsert_source_sqlx(ctx.service.db.pool(), &source_b)
        .await
        .unwrap();
    let mut asset_a_from_b = fixture_asset("skill-a-from-b", &source_b.id, &skill_b_tdd_dir);
    asset_a_from_b.name = ctx.asset_a.name.clone();
    asset_a_from_b.relative_path = "skill-a".to_string();
    crate::backend::store::replace_source_assets_sqlx(
        ctx.service.db.pool(),
        &source_b.id,
        &[asset_a_from_b.clone()],
    )
    .await
    .unwrap();

    let all_assets = vec![
        ctx.asset_a.clone(),
        ctx.asset_b.clone(),
        asset_a_from_b.clone(),
    ];
    let empty_rules = AssetGroupRules {
        source_ids: vec![],
        relative_path_globs: vec![],
        name_contains: None,
    };
    let group_one = ctx
        .create_group_with_assets(
            "Group One",
            empty_rules.clone(),
            &[&ctx.asset_a.id],
            &all_assets,
        )
        .await;
    let group_two = ctx
        .create_group_with_assets("Group Two", empty_rules, &[&asset_a_from_b.id], &all_assets)
        .await;

    ctx.service
        .mount_asset_by_id(&ctx.asset_a.id, &ctx.profile.id)
        .await
        .unwrap();

    let switch_input = SkillGroupExclusiveMountInput {
        group_ids: vec![group_two.id.clone()],
        profile_id: ctx.profile.id.clone(),
        mount_selected: true,
        dry_run: true,
    };
    let preview = ctx
        .service
        .preview_skill_group_exclusive_mount(switch_input.clone())
        .await
        .unwrap();
    assert_eq!(preview.mount.len(), 1);
    assert_eq!(preview.mount[0].asset_id, asset_a_from_b.id);
    assert_eq!(preview.unmount.len(), 1);
    assert_eq!(preview.unmount[0].asset_id, ctx.asset_a.id);
    assert!(
        preview.skipped.is_empty(),
        "no false skip: {:?}",
        preview.skipped
    );

    let applied = ctx
        .service
        .apply_skill_group_exclusive_mount(SkillGroupExclusiveMountInput {
            dry_run: false,
            ..switch_input.clone()
        })
        .await
        .unwrap();
    assert!(
        applied.errors.is_empty(),
        "single-pass replace errors: {:?}",
        applied.errors
    );
    let link_target = fs::read_link(ctx.target_path(&ctx.asset_a))
        .unwrap()
        .canonicalize()
        .unwrap();
    assert_eq!(link_target, skill_b_tdd_dir.canonicalize().unwrap());
    ctx.assert_mount_enabled(&ctx.asset_a.id, false).await;
    ctx.assert_mount_enabled(&asset_a_from_b.id, true).await;

    // Re-previewing Group Two should keep SourceB and produce zero false skipped conflicts for SourceA.
    let settled = ctx
        .service
        .preview_skill_group_exclusive_mount(switch_input)
        .await
        .unwrap();
    assert_eq!(settled.keep.len(), 1);
    assert_eq!(settled.keep[0].asset_id, asset_a_from_b.id);
    assert!(settled.mount.is_empty());
    assert!(settled.unmount.is_empty());
    assert!(
        settled.skipped.is_empty(),
        "unexpected skipped: {:?}",
        settled.skipped
    );

    // Silence unused warning if group_one id isn't queried again.
    assert!(!group_one.id.is_empty());
}

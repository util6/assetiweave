//! Engine 命令注册表：Mounting 领域

use super::types::*;

#[derive(Debug, Default, serde::Deserialize, schemars::JsonSchema)]
pub(crate) struct ReconcileTargetParams {
    #[serde(default, alias = "targetId")]
    pub target_id: Option<String>,
    #[serde(default, alias = "dryRun")]
    pub dry_run: Option<bool>,
}

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
pub(crate) struct MigrateTargetToManifestParams {
    #[serde(alias = "targetId")]
    pub target_id: String,
    #[serde(default, alias = "dryRun")]
    pub dry_run: Option<bool>,
}

pub(super) const COMMANDS: &[CommandSpec] = &[
    command!(
        "profile.list",
        "profile.list",
        "List target profiles",
        Read,
        Friendly,
        false,
        NoParams,
        ServiceAsync => |service, _params| service.skills().list_profiles().await,
        &[],
        Some("aiwc profile list")
    ),
    command!(
        "list_target_profile_descriptors",
        "target.catalog.list",
        "List target provider descriptors",
        Read,
        App,
        false,
        NoParams,
        Service => |service, _params| service.skills().list_target_profile_descriptors(),
        &[],
        None,
        since: "0.6.1", deprecated: false
    ),
    command!(
        "refresh_target_profile_descriptors",
        "target.catalog.refresh",
        "Reload target provider descriptors from the app-owned override directory",
        Write,
        App,
        false,
        NoParams,
        ServiceAsync => |service, _params| service.skills().refresh_target_profile_descriptors().await,
        &[],
        None,
        since: "0.6.1", deprecated: false
    ),
    command!(
        "list_profiles",
        "profile.list",
        "List target profiles",
        Read,
        App,
        false,
        NoParams,
        ServiceAsync => |service, _params| service.skills().list_profiles().await,
        &[],
        None
    ),
    command!(
        "create_profile",
        "create_profile",
        "Create a target profile",
        Write,
        App,
        false,
        asset_service::skills::CreateProfileParams,
        ServiceAsync => |service, params| service.skills().create_profile(params.input).await,
        &[param!("input", "Target profile input")],
        None
    ),
    command!(
        "update_profile",
        "update_profile",
        "Update a target profile",
        Write,
        App,
        false,
        asset_service::skills::UpdateProfileParams,
        ServiceAsync => |service, params| service.skills().update_profile(params.profile).await,
        &[param!("profile", "Complete target profile record")],
        None
    ),
    command!(
        "delete_profile",
        "delete_profile",
        "Delete a target profile",
        HighRiskWrite,
        App,
        false,
        asset_service::skills::IdParams,
        ServiceAsync => |service, params| service.skills().delete_profile(params.id).await,
        &[param!("id", "Target profile identifier")],
        None
    ),
    command!(
        "list_asset_mounts",
        "list_asset_mounts",
        "List requested asset mounts",
        Read,
        App,
        false,
        asset_service::skills::AssetIdParams,
        ServiceAsync => |service, params| service.skills().list_asset_mounts(params.asset_id.as_deref()).await,
        &[param!("asset_id", "Optional asset identifier", ["assetId"])],
        None
    ),
    command!(
        "list_asset_mount_statuses",
        "list_asset_mount_statuses",
        "Inspect physical asset mount statuses",
        Read,
        App,
        false,
        asset_service::skills::AssetIdParams,
        ServiceAsync => |service, params| service.skills().list_asset_mount_statuses(params.asset_id.as_deref()).await,
        &[param!("asset_id", "Optional asset identifier", ["assetId"])],
        None
    ),
    command!(
        "refresh_asset_mount_statuses",
        "refresh_asset_mount_statuses",
        "Refresh physical asset mount observations",
        Write,
        App,
        false,
        asset_service::skills::AssetIdParams,
        ServiceAsync => |service, params| service.skills().refresh_asset_mount_statuses(params.asset_id.as_deref()).await,
        &[param!("asset_id", "Optional asset identifier", ["assetId"])],
        None
    ),
    command!(
        "list_skill_groups",
        "skill.group.list",
        "List Skill groups",
        Read,
        App,
        false,
        NoParams,
        ServiceAsync => |service, _params| service.skills().list_skill_groups().await,
        &[],
        None
    ),
    command!(
        "create_skill_group",
        "create_skill_group",
        "Create a Skill group",
        Write,
        App,
        false,
        asset_service::skills::CreateSkillGroupParams,
        ServiceAsync => |service, params| service.skills().create_skill_group(params.input).await,
        &[param!("input", "Skill group input")],
        None
    ),
    command!(
        "update_skill_group",
        "update_skill_group",
        "Update a Skill group",
        Write,
        App,
        false,
        asset_service::skills::UpdateSkillGroupParams,
        ServiceAsync => |service, params| service.skills().update_skill_group(params.group).await,
        &[param!("group", "Complete Skill group record")],
        None
    ),
    command!(
        "delete_skill_group",
        "delete_skill_group",
        "Delete a Skill group",
        HighRiskWrite,
        App,
        false,
        asset_service::skills::GroupIdParams,
        ServiceAsync => |service, params| service.skills().delete_skill_group(params.group_id).await,
        &[param!("group_id", "Skill group identifier", ["groupId"])],
        None
    ),
    command!(
        "set_skill_group_manual_members",
        "set_skill_group_manual_members",
        "Replace the manual members of a Skill group",
        Write,
        App,
        false,
        asset_service::skills::SetSkillGroupManualMembersParams,
        ServiceAsync => |service, params| service.skills().set_skill_group_manual_members(params.group_id, params.asset_ids).await,
        &[
            param!("group_id", "Skill group identifier", ["groupId"]),
            param!("asset_ids", "Manual member asset identifiers", ["assetIds"]),
        ],
        None
    ),
    command!(
        "apply_skill_group_mount",
        "apply_skill_group_mount",
        "Apply a Skill group mount state",
        HighRiskWrite,
        App,
        false,
        asset_service::skills::ApplySkillGroupMountParams,
        ServiceAsync => |service, params| service.skills().apply_skill_group_mount(&params.group_id, &params.profile_id, params.enabled).await,
        &[
            param!("group_id", "Skill group identifier", ["groupId"]),
            param!("profile_id", "Target profile identifier", ["profileId"]),
            param!("enabled", "Requested mount state"),
        ],
        None
    ),
    command!(
        "preview_skill_group_exclusive_mount",
        "preview_skill_group_exclusive_mount",
        "Preview an exclusive Skill group mount operation",
        Read,
        App,
        false,
        asset_service::skills::SkillGroupExclusiveMountParams,
        ServiceAsync => |service, params| service.skills().preview_skill_group_exclusive_mount(params.input).await,
        &[param!("input", "Exclusive mount input")],
        None
    ),
    command!(
        "apply_skill_group_exclusive_mount",
        "apply_skill_group_exclusive_mount",
        "Apply an exclusive Skill group mount operation",
        HighRiskWrite,
        App,
        false,
        asset_service::skills::SkillGroupExclusiveMountParams,
        ServiceAsync => |service, params| service.skills().apply_skill_group_exclusive_mount(params.input).await,
        &[param!("input", "Exclusive mount input")],
        None
    ),
    command!(
        "toggle_asset_mount",
        "toggle_asset_mount",
        "Toggle an asset mount using physical state",
        HighRiskWrite,
        App,
        false,
        asset_service::skills::AssetProfileParams,
        ServiceAsync => |service, params| service.skills().toggle_asset_mount(&params.asset_id, &params.profile_id).await,
        &[
            param!("asset_id", "Asset identifier", ["assetId"]),
            param!("profile_id", "Target profile identifier", ["profileId"]),
        ],
        None
    ),
    command!(
        "mount_asset_mount",
        "mount_asset_mount",
        "Mount an asset to a target profile",
        Write,
        App,
        false,
        asset_service::skills::AssetProfileParams,
        ServiceAsync => |service, params| service.skills().mount_asset_by_id(&params.asset_id, &params.profile_id).await,
        &[
            param!("asset_id", "Asset identifier", ["assetId"]),
            param!("profile_id", "Target profile identifier", ["profileId"]),
        ],
        None
    ),
    command!(
        "unmount_asset_mount",
        "unmount_asset_mount",
        "Unmount an asset from a target profile",
        HighRiskWrite,
        App,
        false,
        asset_service::skills::AssetProfileParams,
        ServiceAsync => |service, params| service.skills().unmount_asset_by_id(&params.asset_id, &params.profile_id).await,
        &[
            param!("asset_id", "Asset identifier", ["assetId"]),
            param!("profile_id", "Target profile identifier", ["profileId"]),
        ],
        None
    ),
    command!(
        "set_asset_mount",
        "set_asset_mount",
        "Set an asset mount state",
        HighRiskWrite,
        App,
        false,
        asset_service::skills::SetAssetMountParams,
        ServiceAsync => |service, params| service.skills().set_asset_mount(&params.asset_id, &params.profile_id, params.enabled, params.strategy).await,
        &[
            param!("asset_id", "Asset identifier", ["assetId"]),
            param!("profile_id", "Target profile identifier", ["profileId"]),
            param!("enabled", "Requested mount state"),
            param!("strategy", "Optional deployment strategy"),
        ],
        None
    ),
    command!(
        "reconcile_target",
        "reconcile_target",
        "Reconcile a target profile or all target profiles with desired Skill mounts",
        Write,
        App,
        true,
        ReconcileTargetParams,
        ServiceAsync => |service, params| {
            let dry_run = params.dry_run.unwrap_or(false);
            if let Some(id) = params
                .target_id
                .as_deref()
                .map(str::trim)
                .filter(|v| !v.is_empty())
            {
                Ok(vec![service.skills().reconcile_target(id, dry_run).await?])
            } else {
                service.skills().reconcile_all_targets(dry_run).await
            }
        },
        &[
            param!("target_id", "Optional target identifier", ["targetId"]),
            param!("dry_run", "Preview reconcile without writing filesystem", ["dryRun"]),
        ],
        None,
        since: "0.7.0", deprecated: false
    ),
    command!(
        "migrate_target_to_manifest",
        "migrate_target_to_manifest",
        "Migrate a legacy symlink target to manifest reference projection mode",
        Write,
        App,
        true,
        MigrateTargetToManifestParams,
        ServiceAsync => |service, params| service
            .skills().run_migrate_target_pipeline_task(params.target_id, params.dry_run.unwrap_or(false))
            .await,
        &[
            param!("target_id", "Target identifier", ["targetId"]),
            param!("dry_run", "Preview migration without mutating filesystem", ["dryRun"]),
        ],
        None,
        since: "0.7.0", deprecated: false
    ),
    command!(
        "diagnose_skill_health",
        "diagnose_skill_health",
        "Diagnose Skill target, source, and metadata health",
        Read,
        App,
        false,
        NoParams,
        ServiceAsync => |service, _params| service.skills().diagnose_skill_health().await,
        &[],
        None,
        since: "0.7.0", deprecated: false
    ),
];

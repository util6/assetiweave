//! Catalog 领域 Tauri Command 模块
//!
//! 包含资产列表/删除、数据源增删改查/扫描、Skill 搜索/拉取/备份与远程源等命令。

#[macro_use]
pub(crate) mod assets;
#[macro_use]
pub(crate) mod skills;
#[macro_use]
pub(crate) mod sources;

pub(crate) use assets::{
    delete_asset, delete_skill_local_path_remapping, get_skill_invocation_stats, list_assets,
    list_skill_local_path_remappings, list_source_assets, save_skill_local_path_remapping,
    update_asset_description,
};
pub(crate) use skills::{
    acquire_skill, backup_skill, backup_skills, cancel_skill_acquire_task,
    check_skill_remote_sources, get_skill_acquire_task, get_skill_backup_settings,
    get_skill_backup_task, list_skill_acquire_tasks, list_skill_remote_sources, search_skills,
    start_skill_acquire, update_skill_backup_settings,
};
pub(crate) use sources::{
    cancel_git_source_pull, cancel_source_scan, create_source, delete_source,
    get_git_source_pull_task, get_source_scan_task, list_git_source_pull_tasks, list_skill_sources,
    list_source_scan_tasks, list_sources, probe_source_path, rehydrate_skills,
    split_container_source, start_git_source_pull, start_source_scan, update_source,
};

#[cfg(test)]
#[path = "catalog_tests.rs"]
mod tests;

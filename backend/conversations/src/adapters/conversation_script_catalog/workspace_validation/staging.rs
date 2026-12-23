//! 阶段 A 的临时区与阶段 B 的原子覆盖（#322）。
//!
//! 预检与冒烟必须先在一份「与受管目录无关」的临时副本上完成：
//! - `--dry-run` 只用系统临时目录，并在 [`WorkspaceStage`] 析构时自动清理；
//! - 正式执行把变更项先落临时快照，成功后再原子替换受管目录。
//!
//! 任何失败都只清理临时区，受管工作区与数据库毫发无伤。

use asset_core::contracts::{AppError, AppResult};
use std::path::{Path, PathBuf};
use std::{env, fs};
use uuid::Uuid;

/// 系统临时目录中的一次预检/冒烟暂存。
pub struct WorkspaceStage {
    root: PathBuf,
}

impl WorkspaceStage {
    /// 在系统临时目录下创建 `<prefix>-<uuid>` 暂存目录。
    pub fn system_temp(prefix: &str) -> AppResult<Self> {
        let root = env::temp_dir().join(format!("{prefix}-{}", short_uuid_full()));
        fs::create_dir_all(&root).map_err(AppError::external)?;
        Ok(Self { root })
    }

    #[allow(dead_code)]
    pub fn path(&self) -> &Path {
        &self.root
    }

    /// 把源包整份复制到暂存目录下的 `<adapter_id>` 子目录并返回其路径。
    pub fn copy_package(&self, source_dir: &Path, adapter_id: &str) -> AppResult<PathBuf> {
        let destination = self.root.join(adapter_id);
        asset_core::host::filesystem::copy_dir(source_dir, &destination)?;
        Ok(destination)
    }
}

/// 受管目录内的暂存副本位置（`packages/<package_id>/prepared/<uuid>`）。
///
/// 只用于**正式执行**：快照 rename 必须在同一卷内完成，才能保持原子性。
pub fn managed_staging_dir(managed_root: &Path, package_id: &str) -> AppResult<PathBuf> {
    let dir = managed_root
        .join("packages")
        .join(package_id)
        .join("prepared")
        .join(short_uuid_full());
    if let Some(parent) = dir.parent() {
        fs::create_dir_all(parent).map_err(AppError::external)?;
    }
    Ok(dir)
}

impl Drop for WorkspaceStage {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn short_uuid_full() -> String {
    Uuid::new_v4().to_string()
}

/// 已落位的暂存副本：除非显式放行，析构时必定清理。
///
/// 正式执行时暂存副本会被 `rename` 成不可变快照，届时调用
/// [`StagedWorkspace::disarm`] 解除清理责任。
pub struct StagedWorkspace {
    path: Option<PathBuf>,
}

impl StagedWorkspace {
    pub fn adopt(path: PathBuf) -> Self {
        Self { path: Some(path) }
    }

    pub fn path(&self) -> &Path {
        self.path.as_deref().unwrap_or_else(|| Path::new(""))
    }

    /// 交出所有权：目录已被 rename 或已手工清理，不再由本守卫负责。
    pub fn disarm(&mut self) {
        self.path = None;
    }
}

impl Drop for StagedWorkspace {
    fn drop(&mut self) {
        if let Some(path) = self.path.take() {
            let _ = fs::remove_dir_all(&path);
            // `managed_staging_dir` 会预先 `create_dir_all` 出 `prepared/` 父目录，
            // 只删 uuid 子目录会残留一个空的 `packages/<package_id>/prepared/`。
            // 父目录为空时一并清掉——`remove_dir` 对非空目录直接失败，天然不会误删。
            if let Some(parent) = path.parent() {
                let _ = fs::remove_dir(parent);
            }
        }
    }
}

/// 把源工作区原子同步到受管 `<adapter_id>` 目录。
///
/// 源目录本身就是受管目录时直接返回；否则先复制到隐藏中转目录，再整体替换，
/// 失败自动回滚，受管目录永远不会留下半写入内容。
pub fn sync_managed_workspace(source_dir: &Path, managed_dir: &Path) -> AppResult<()> {
    if fs::canonicalize(source_dir).ok() == fs::canonicalize(managed_dir).ok() {
        return Ok(());
    }
    let parent = managed_dir.parent().ok_or_else(|| {
        AppError::Validation(format!(
            "conversation adapter managed directory has no parent: {}",
            managed_dir.display()
        ))
    })?;
    fs::create_dir_all(parent).map_err(AppError::external)?;
    let transfer = parent.join(format!(".workspace-sync-{}", short_uuid_full()));
    asset_core::host::filesystem::copy_dir(source_dir, &transfer)?;
    let outcome = super::super::developer_sync::replace_directory(&transfer, managed_dir);
    let _ = fs::remove_dir_all(&transfer);
    outcome
}

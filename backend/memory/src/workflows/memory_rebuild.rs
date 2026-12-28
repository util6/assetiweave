//! Non-destructive pure re-projection of Markdown views from cumulative `.state/projects/*.json`.

use asset_core::contracts::AppResult;

use crate::service::MemoryService;
use crate::storage::projection::sync_project_markdown;
use crate::storage::state_loader::load_all_project_states;
use crate::storage::storage::MemoryStorage;

/// Summary produced by pure non-destructive Markdown re-projection.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MemoryReprojectReport {
    pub projects_reprojected: usize,
    pub sessions_tracked: usize,
}

impl MemoryService {
    /// 非破坏性重建：从项目累计状态树重新投影 Markdown 视图（零 LLM 调用）。
    ///
    /// 严禁物理删除任何累计状态或全局长期记忆 `MEMORY.md`——那些是跨周累积、
    /// 无法由流水线重跑再生的事实。
    pub async fn reproject_memory_views(
        &self,
        storage: &MemoryStorage,
    ) -> AppResult<MemoryReprojectReport> {
        storage
            .init_dirs()
            .map_err(asset_core::contracts::AppError::from)?;
        let states = load_all_project_states(storage)?;
        let mut sessions_tracked = 0usize;
        for state in &states {
            sync_project_markdown(storage, state).map_err(asset_core::contracts::AppError::from)?;
            sessions_tracked += state.session_watermarks.len();
        }
        Ok(MemoryReprojectReport {
            projects_reprojected: states.len(),
            sessions_tracked,
        })
    }
}

#[cfg(test)]
#[path = "memory_rebuild_tests.rs"]
mod tests;

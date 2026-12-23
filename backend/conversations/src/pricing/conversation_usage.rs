use asset_core::contracts::{AppError, AppResult};

use super::usage_dto::{UsageDashboardDto, UsageDashboardFilter};
use crate::pricing::usage_query::query_usage_dashboard_sqlx;
use crate::service::ConversationsService;

impl ConversationsService {
    pub async fn get_conversation_usage_dashboard(
        &self,
        filter: UsageDashboardFilter,
    ) -> AppResult<UsageDashboardDto> {
        let pool = self.kernel.read_pool();
        let registered_roots = self
            .source_roots
            .list_registered_repo_roots()
            .await
            .map_err(AppError::from)?;
        Ok(query_usage_dashboard_sqlx(
            pool,
            &filter,
            &registered_roots,
            asset_core::host::project_path::resolve_project_directory,
            asset_core::runtime::app_registry::normalize_app_kind,
            asset_core::runtime::app_registry::display_name,
        )
        .await?)
    }
}

#[cfg(test)]
#[path = "conversation_usage_tests.rs"]
mod tests;

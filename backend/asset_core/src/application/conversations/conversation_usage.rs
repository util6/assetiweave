use super::service::ConversationsService;
use super::usage_dto::{UsageDashboardDto, UsageDashboardFilter};
use crate::backend::application::prelude::*;
use crate::backend::store::conversations::query_usage_dashboard_sqlx;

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
            |path, roots| {
                crate::backend::infrastructure::project_path::resolve_project_directory(path, roots)
            },
            crate::backend::infrastructure::app_registry::normalize_app_kind,
            crate::backend::infrastructure::app_registry::display_name,
        )
        .await?)
    }
}

#[cfg(test)]
#[path = "conversation_usage_tests.rs"]
mod tests;

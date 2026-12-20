use super::usage_dto::{UsageDashboardDto, UsageDashboardFilter};
use crate::backend::application::prelude::*;
use crate::backend::store::conversations::query_usage_dashboard_sqlx;

impl AppService {
    pub async fn get_conversation_usage_dashboard(
        &self,
        filter: UsageDashboardFilter,
    ) -> AppResult<UsageDashboardDto> {
        let pool = self.read_pool();
        Ok(query_usage_dashboard_sqlx(pool, &filter).await?)
    }
}

#[cfg(test)]
#[path = "conversation_usage_tests.rs"]
mod tests;

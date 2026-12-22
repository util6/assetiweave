use crate::AppService;
use asset_core::application::prelude::*;
use asset_core::application::AppResult as RuntimeAppResult;

impl AppService {
    pub async fn navigation_model(&self) -> RuntimeAppResult<NavigationModel> {
        Ok(super::menu_repo::load_navigation_model_sqlx(self.db.pool()).await?)
    }

    pub async fn update_navigation_model(
        &self,
        model: NavigationModel,
    ) -> RuntimeAppResult<NavigationModel> {
        super::menu_repo::save_navigation_model_sqlx(self.db.pool(), &model).await?;
        Ok(super::menu_repo::load_navigation_model_sqlx(self.db.pool()).await?)
    }
}

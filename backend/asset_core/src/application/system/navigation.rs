use crate::backend::application::prelude::*;
use crate::backend::application::AppResult as RuntimeAppResult;

impl AppService {
    pub async fn navigation_model(&self) -> RuntimeAppResult<NavigationModel> {
        Ok(crate::backend::store::load_navigation_model_sqlx(self.db.pool()).await?)
    }

    pub async fn update_navigation_model(
        &self,
        model: NavigationModel,
    ) -> RuntimeAppResult<NavigationModel> {
        crate::backend::store::save_navigation_model_sqlx(self.db.pool(), &model).await?;
        Ok(crate::backend::store::load_navigation_model_sqlx(self.db.pool()).await?)
    }
}

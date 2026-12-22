use crate::backend::application::prelude::*;
use crate::backend::application::{AppResult, AppService};

impl AppService {
    pub async fn save_app_settings(
        &self,
        settings: Value,
    ) -> AppResult<crate::backend::infrastructure::app_settings::AppSettingsFile> {
        self.validate_ai_business_bindings(&settings)?;
        self.validate_memory_settings(&settings).await?;
        let home = self.runtime.config().home_dir.clone();
        // #345: a settings save bumps the `settings` revision in the
        // same transaction as the persisted document.
        let file = crate::backend::application::system::settings_persistence::save_app_settings_with_revision_and_home_sqlx(
            self.db.pool(),
            settings,
            Some(&home),
        )
        .await?;
        self.runtime
            .update_app_settings_value(file.settings.clone());
        Ok(file)
    }
}

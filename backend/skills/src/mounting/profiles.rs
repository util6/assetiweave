use crate::mounting::types::TargetProfileInput;
use crate::mounting::{AppShortcut, DeploymentStrategy, TargetProfile};

use crate::service::SkillsService;
use asset_core::contracts::{AppError, AppResult as RuntimeAppResult};

impl SkillsService {
    pub async fn list_profiles(&self) -> RuntimeAppResult<Vec<TargetProfile>> {
        super::profile_ops::load_target_profiles_sqlx(self.kernel.pool()).await
    }

    pub async fn create_profile(
        &self,
        input: TargetProfileInput,
    ) -> RuntimeAppResult<TargetProfile> {
        let profile = super::profile_ops::target_profile_from_input(input)?;
        if self
            .list_profiles()
            .await?
            .iter()
            .any(|candidate| candidate.id == profile.id)
        {
            return Err(AppError::Conflict(format!(
                "profile already exists: {}",
                profile.id
            )));
        }
        super::profile_ops::upsert_target_profile_sqlx(self.kernel.pool(), &profile).await?;
        Ok(super::profile_ops::attach_display_target_paths(profile))
    }

    pub async fn update_profile(&self, profile: TargetProfile) -> RuntimeAppResult<TargetProfile> {
        let profile = super::profile_ops::normalize_target_profile_paths(profile)?;
        super::profile_ops::validate_target_profile(&profile)?;
        let existing_profile = self
            .list_profiles()
            .await?
            .into_iter()
            .find(|candidate| candidate.id == profile.id);
        let Some(existing_profile) = existing_profile else {
            return Err(AppError::NotFound(format!(
                "profile not found: {}",
                profile.id
            )));
        };
        super::profile_ops::ensure_default_profile_update_is_allowed(&existing_profile, &profile)?;
        if existing_profile.enabled
            && !profile.enabled
            && matches!(
                profile.deployment_strategy,
                DeploymentStrategy::ManifestReference | DeploymentStrategy::ConfigMerge
            )
        {
            super::drivers::driver_for_target(&profile).cleanup_target(&profile, false)?;
        }
        super::profile_ops::upsert_target_profile_sqlx(self.kernel.pool(), &profile).await?;
        Ok(super::profile_ops::attach_display_target_paths(profile))
    }

    pub async fn delete_profile(&self, id: String) -> RuntimeAppResult<()> {
        if !self
            .list_profiles()
            .await?
            .iter()
            .any(|profile| profile.id == id)
        {
            return Err(AppError::NotFound(format!("profile not found: {id}")));
        }
        super::profile_ops::ensure_profile_can_be_deleted_sqlx(self.kernel.pool(), &id).await?;
        Ok(crate::mounting::profile_repo::delete_profile_sqlx(self.kernel.pool(), &id).await?)
    }

    pub async fn list_app_shortcuts(&self) -> RuntimeAppResult<Vec<crate::mounting::AppShortcut>> {
        Ok(crate::mounting::shortcut_repo::load_app_shortcuts_sqlx(self.kernel.pool()).await?)
    }

    pub async fn list_app_shortcut_settings(
        &self,
    ) -> RuntimeAppResult<Vec<crate::mounting::AppShortcut>> {
        Ok(
            crate::mounting::shortcut_repo::load_app_shortcut_settings_sqlx(self.kernel.pool())
                .await?,
        )
    }

    pub async fn update_app_shortcuts(
        &self,
        shortcuts: Vec<AppShortcut>,
    ) -> RuntimeAppResult<Vec<AppShortcut>> {
        crate::mounting::shortcut_repo::save_app_shortcuts_sqlx(self.kernel.pool(), &shortcuts)
            .await?;
        Ok(
            crate::mounting::shortcut_repo::load_app_shortcut_settings_sqlx(self.kernel.pool())
                .await?,
        )
    }
}

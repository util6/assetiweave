//! CLI orchestration for `aiwc skill reconcile`, `doctor`, and `rehydrate` (#481).

use anyhow::{Context, Result};
use asset_service::skills::{RehydrateMode, RehydrateParams};

use crate::service::resolve::{resolve_profile_ref, resolve_source_ref};
use crate::service::CliService;
use crate::view_models::skill_ops::{
    SkillDoctorViewModel, SkillReconcileViewModel, SkillRehydrateViewModel,
};

impl CliService {
    /// `aiwc skill reconcile [--target <PROFILE_REF>] [--dry-run]`
    pub async fn reconcile_skills(
        &self,
        target_ref: Option<String>,
        dry_run: bool,
    ) -> Result<SkillReconcileViewModel> {
        let results = if let Some(reference) = target_ref {
            let profiles = self.list_profiles().await?;
            let resolved =
                resolve_profile_ref(&profiles, &reference).map_err(anyhow::Error::new)?;
            let outcome = self
                .app_service
                .skills()
                .reconcile_target(&resolved.id, dry_run)
                .await
                .context("failed to reconcile target")?;
            vec![outcome]
        } else {
            self.app_service
                .skills()
                .reconcile_all_targets(dry_run)
                .await
                .context("failed to reconcile all targets")?
        };
        Ok(SkillReconcileViewModel::from_results(dry_run, results))
    }

    /// `aiwc skill doctor` (strictly read-only).
    pub async fn doctor_skills(&self) -> Result<SkillDoctorViewModel> {
        let report = self
            .app_service
            .skills()
            .diagnose_skill_health()
            .await
            .context("failed to run skill health doctor")?;
        Ok(SkillDoctorViewModel { report })
    }

    /// `aiwc skill rehydrate [--source <SOURCE_REF>] [--mode branch|commit_sha] [--lock-sha] [--no-reconcile] [--dry-run]`
    pub async fn rehydrate_skills(
        &self,
        source_ref: Option<String>,
        mode: RehydrateMode,
        reconcile: bool,
        dry_run: bool,
    ) -> Result<SkillRehydrateViewModel> {
        let source_id = match source_ref {
            Some(reference) => {
                let sources = self
                    .app_service
                    .skills()
                    .list_sources()
                    .await
                    .context("failed to list sources")?;
                let resolved =
                    resolve_source_ref(&sources, &reference).map_err(anyhow::Error::new)?;
                Some(resolved.id)
            }
            None => None,
        };
        let result = self
            .app_service
            .skills()
            .rehydrate_skills(RehydrateParams {
                source_id,
                mode,
                dry_run,
                reconcile,
            })
            .await
            .context("failed to rehydrate skills")?;
        Ok(SkillRehydrateViewModel { result })
    }
}

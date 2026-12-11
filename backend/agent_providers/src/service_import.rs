//! External account import facade.
//!
//! Split out of `service.rs` purely for file size. The discovery/classification logic lives in
//! the neutral [`crate::account_import`] module; this file is only the control-plane seam that
//! binds it to the instance repository and the `0600` credential store.

use crate::{
    account_import::{
        AccountImportItemStatus, AccountImportPreview, AccountImportReport, AccountImportService,
        AccountImportSourceRoots, ExternalAccountCandidate,
    },
    error::ProviderServiceError,
    runtime::ProgressCallback,
};

use super::{ProviderCredentialWrite, ProviderService};

impl ProviderService {
    // ---- external account import ----------------------------------------

    /// Reads every configured external account store and classifies what an apply would do.
    ///
    /// Strictly read-only: no file under a source root is opened for writing.
    pub async fn preview_account_import(
        &self,
        roots: &AccountImportSourceRoots,
    ) -> Result<AccountImportPreview, ProviderServiceError> {
        let service = AccountImportService::new(self.anchors.clone());
        let candidates = service.discover(roots)?;
        let existing = self.repository.list_instances().await?;
        Ok(service.preview(candidates, &existing))
    }

    /// Applies an import using the environment-resolved source roots.
    pub async fn apply_account_import(&self) -> Result<AccountImportReport, ProviderServiceError> {
        self.apply_account_import_with_progress(&crate::account_import::default_roots(), None)
            .await
    }

    /// Applies an import from explicit roots.
    ///
    /// `New` candidates are created and `Refreshable` ones are updated in place; `Conflict` and
    /// `AlreadyUpToDate` are skipped. Re-running the same import is a no-op, which is what
    /// makes the neutral `import_source` fingerprint worth persisting.
    pub async fn apply_account_import_with_progress(
        &self,
        roots: &AccountImportSourceRoots,
        progress: Option<ProgressCallback>,
    ) -> Result<AccountImportReport, ProviderServiceError> {
        let service = AccountImportService::new(self.anchors.clone());
        let candidates = service.discover(roots)?;
        let existing = self.repository.list_instances().await?;
        let preview = service.preview(candidates.clone(), &existing);

        let mut report = AccountImportReport {
            skipped: preview.skipped_count(),
            ..AccountImportReport::default()
        };
        let total = preview.items.len() as u64;
        for (index, item) in preview.items.into_iter().enumerate() {
            if let Some(progress) = progress.as_ref() {
                progress(crate::runtime::ProviderProgress {
                    phase: "import".to_string(),
                    completed: index as u64,
                    total: Some(total),
                    message: Some(item.instance_id.to_string()),
                });
            }
            if !matches!(
                item.status,
                AccountImportItemStatus::New | AccountImportItemStatus::Refreshable
            ) {
                continue;
            }
            let Some(candidate) = candidates
                .iter()
                .find(|candidate| candidate.instance_id == item.instance_id)
            else {
                continue;
            };
            let credential = candidate
                .credential
                .clone()
                .map(ProviderCredentialWrite::new);
            let outcome = match item.status {
                AccountImportItemStatus::New => self
                    .create_instance(candidate.to_config(), credential)
                    .await
                    .map(|record| record.config.instance_id),
                _ => self
                    .refresh_imported_instance(candidate, credential)
                    .await
                    .map(|record| record.config.instance_id),
            };
            match outcome {
                Ok(instance_id) => match item.status {
                    AccountImportItemStatus::New => report.imported.push(instance_id),
                    _ => report.refreshed.push(instance_id),
                },
                Err(error) => report
                    .failed
                    .push(crate::account_import::AccountImportFailure {
                        instance_id: item.instance_id,
                        message: error.user_message(),
                    }),
            }
        }
        Ok(report)
    }

    /// Re-imports one already-existing account without disturbing anything the user edited
    /// locally beyond the provenance fields the importer owns.
    async fn refresh_imported_instance(
        &self,
        candidate: &ExternalAccountCandidate,
        credential: Option<ProviderCredentialWrite>,
    ) -> Result<crate::domain::ProviderInstanceRecord, ProviderServiceError> {
        let existing = self.get_instance(&candidate.instance_id).await?;
        let mut config = existing.config;
        // Only the importer-owned provenance moves; identity, layout and directories stay as
        // the user configured them.
        config.import_source = Some(format!(
            "{}:{}",
            candidate.source_kind, candidate.source_fingerprint
        ));
        if config.account_identifier.is_none() {
            config.account_identifier = candidate.account_identifier.clone();
        }
        if config.display_name.is_none() {
            config.display_name = candidate.display_name.clone();
        }
        self.update_instance(config, credential).await
    }
}

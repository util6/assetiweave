//! External account import facade.
//!
//! Split out of `service.rs` purely for file size. The discovery/classification logic lives in
//! the neutral [`crate::account_import`] module; this file is only the control-plane seam that
//! binds it to the instance repository, the `0600` credential store and the engine-native
//! `AuthOverlay` materialization.

use agent_contracts::{
    DriverKind, PortablePath, ProviderInstanceConfig, ProviderInstanceId, StorageLayout,
};

use crate::{
    account_import::{
        materialize_native_credential, native_home_anchor, overlay_anchor, write_private_file,
        AccountImportItemStatus, AccountImportPreview, AccountImportReport, AccountImportService,
        AccountImportSourceRoots, ExternalAccountCandidate,
    },
    domain::ProviderInstanceRecord,
    env_secrets,
    error::ProviderServiceError,
    gateway_templates::{plan_instance, template, GatewayInstancePlan},
    runtime::ProgressCallback,
};

use super::{ProviderCredentialWrite, ProviderService};

/// Everything the add-account wizard submits for a Coding Plan / gateway instance.
#[derive(Clone, Debug)]
pub struct GatewayInstanceRequest {
    pub template_id: String,
    pub host: DriverKind,
    pub instance_id: ProviderInstanceId,
    pub display_name: Option<String>,
    pub base_url: Option<String>,
    pub api_key: String,
    pub default_model: Option<String>,
}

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
        let discovery = service.discover(roots)?;
        let existing = self.repository.list_instances().await?;
        Ok(service.preview(discovery, &existing))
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
    ///
    /// For every applied candidate the raw snapshot lands in the `0600` credential store and is
    /// then converted into the target engine's native `AuthOverlay` credential file, so the
    /// account is usable the moment the import returns — no second sign-in.
    pub async fn apply_account_import_with_progress(
        &self,
        roots: &AccountImportSourceRoots,
        progress: Option<ProgressCallback>,
    ) -> Result<AccountImportReport, ProviderServiceError> {
        let service = AccountImportService::new(self.anchors.clone());
        let discovery = service.discover(roots)?;
        let existing = self.repository.list_instances().await?;
        let preview = service.preview(discovery.clone(), &existing);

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
            let Some(candidate) = discovery
                .candidates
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
                _ => self.refresh_imported_instance(candidate, credential).await,
            };
            let instance_id = match outcome {
                Ok(instance_id) => instance_id,
                Err(error) => {
                    report
                        .failed
                        .push(crate::account_import::AccountImportFailure {
                            instance_id: item.instance_id,
                            message: error.user_message(),
                        });
                    continue;
                }
            };
            match item.status {
                AccountImportItemStatus::New => report.imported.push(instance_id.clone()),
                _ => report.refreshed.push(instance_id.clone()),
            }

            let record = match self.get_instance(&instance_id).await {
                Ok(record) => record,
                Err(error) => {
                    report
                        .failed
                        .push(crate::account_import::AccountImportFailure {
                            instance_id: instance_id.clone(),
                            message: error.user_message(),
                        });
                    continue;
                }
            };
            match self.materialize_imported_credential(&record, candidate) {
                Ok(()) => report.probed.push(instance_id),
                Err(error) => report
                    .failed
                    .push(crate::account_import::AccountImportFailure {
                        instance_id,
                        message: error.user_message(),
                    }),
            }
        }

        self.dispatch_import_probes(report.probed.clone());
        Ok(report)
    }

    /// Converts a decoded snapshot into the engine's native credential file inside the
    /// instance's `AuthOverlay` directory.
    ///
    /// Only the **private** entries each driver declares private are written; the projection
    /// back to the native home stays owned by the engine driver.
    fn materialize_imported_credential(
        &self,
        record: &ProviderInstanceRecord,
        candidate: &ExternalAccountCandidate,
    ) -> Result<(), ProviderServiceError> {
        let Some(secret) = candidate.secret.as_ref() else {
            return Err(ProviderServiceError::invalid(
                "external credential was not decodable read-only",
            ));
        };
        let overlay = self
            .anchors
            .expand_opt(record.config.isolated_dir.as_ref())
            .ok_or_else(|| {
                ProviderServiceError::invalid(
                    "imported instance has no isolated AuthOverlay directory",
                )
            })?;
        materialize_native_credential(
            &record.config.driver,
            &overlay,
            secret,
            record.config.region.as_deref(),
        )?;
        Ok(())
    }

    /// Dispatches the background two-stage lightweight handshake probe for freshly imported
    /// instances.
    ///
    /// Stage one is the passive probe (no session may start); stage two is the zero-session
    /// `initialize` handshake that fills identity, plan and capability truth into the cache.
    /// Both run detached: an import must never block on a vendor process.
    fn dispatch_import_probes(&self, instances: Vec<ProviderInstanceId>) {
        if instances.is_empty() {
            return;
        }
        let service = self.clone();
        tokio::spawn(async move {
            for instance_id in instances {
                let _ = service.probe_passive(&instance_id).await;
                let _ = service.handshake_capabilities(&instance_id).await;
            }
        });
    }

    // ---- Coding Plan / compatible-gateway templates -----------------------

    /// Creates one instance from a built-in gateway template.
    ///
    /// The API key never enters `control_plane.sqlite`: it is written to the instance's `0600`
    /// `<instance>.env.json` blob and referenced by `secret_ref`. A Codex gateway instance gets
    /// its provider declaration inside its own `AuthOverlay`; the user's `~/.codex/config.toml`
    /// is read once as a seed and never written.
    pub async fn create_gateway_instance(
        &self,
        request: GatewayInstanceRequest,
    ) -> Result<ProviderInstanceRecord, ProviderServiceError> {
        let template = template(&request.template_id).ok_or_else(|| {
            ProviderServiceError::invalid(format!(
                "unknown gateway template '{}'",
                request.template_id
            ))
        })?;
        let native_toml = self.native_codex_config_toml(&request.host);
        let plan = plan_instance(
            template,
            &request.host,
            &request.instance_id,
            request.base_url.as_deref(),
            &request.api_key,
            native_toml.as_deref(),
        )?;

        let mut config =
            ProviderInstanceConfig::new(request.instance_id.clone(), request.host.clone());
        config.display_name = request
            .display_name
            .clone()
            .or_else(|| Some(template.label.to_string()));
        config.auth_method = Some("api_key".to_string());
        config.storage_layout = StorageLayout::AuthOverlay;
        config.shared_home_dir =
            native_home_anchor(&request.host).and_then(|home| PortablePath::parse(home).ok());
        config.isolated_dir = overlay_anchor(&request.host, &request.instance_id)
            .and_then(|path| PortablePath::parse(path).ok());
        config.env_overrides = plan.env_overrides.clone();
        config.launch_args = plan.launch_args.clone();
        config.driver_config = Some(plan.driver_config.clone());
        config.gateway_template_id = Some(template.id.to_string());
        config.default_model = request.default_model.clone().or_else(|| {
            template
                .default_models
                .first()
                .map(|model| (*model).to_string())
        });

        self.credentials.write_env_secrets(
            &request.instance_id,
            &env_secrets::encode(&plan.env_secrets),
        )?;
        let record = match self.create_instance(config, None).await {
            Ok(record) => record,
            Err(error) => {
                let _ = self.credentials.delete_env_secrets(&request.instance_id);
                return Err(error);
            }
        };
        self.write_gateway_overlay_files(&record, &plan)?;
        Ok(record)
    }

    /// Reads the host's own `~/.codex/config.toml` as a **seed** for an instance overlay.
    ///
    /// Read-only by construction: the file is opened, never written. A missing or unreadable
    /// file simply yields `None`, and the instance starts from an empty configuration.
    fn native_codex_config_toml(&self, host: &DriverKind) -> Option<String> {
        if *host != DriverKind::Codex {
            return None;
        }
        let path = self.anchors.home.join(".codex").join("config.toml");
        std::fs::read_to_string(path).ok()
    }

    fn write_gateway_overlay_files(
        &self,
        record: &ProviderInstanceRecord,
        plan: &GatewayInstancePlan,
    ) -> Result<(), ProviderServiceError> {
        if plan.overlay_files.is_empty() {
            return Ok(());
        }
        let overlay = self
            .anchors
            .expand_opt(record.config.isolated_dir.as_ref())
            .ok_or_else(|| {
                ProviderServiceError::invalid("gateway instance has no isolated overlay directory")
            })?;
        for (name, contents) in &plan.overlay_files {
            write_private_file(&overlay.join(name), contents.as_bytes())?;
        }
        Ok(())
    }

    /// Re-imports one already-existing account without disturbing anything the user edited    /// locally beyond the provenance fields the importer owns.
    ///
    /// The target is resolved by `(driver, account)` as well as by instance id: an account the
    /// user renamed after the first import must still refresh **in place**, because deleting and
    /// recreating it would throw away its model preferences, `role_notes` and business bindings.
    async fn refresh_imported_instance(
        &self,
        candidate: &ExternalAccountCandidate,
        credential: Option<ProviderCredentialWrite>,
    ) -> Result<ProviderInstanceId, ProviderServiceError> {
        let existing = self.list_instances().await?;
        let target = existing
            .iter()
            .find(|record| record.config.instance_id == candidate.instance_id)
            .or_else(|| {
                let key = candidate
                    .account_identifier
                    .as_deref()?
                    .trim()
                    .to_lowercase();
                existing.iter().find(|record| {
                    record.config.driver == candidate.driver
                        && record
                            .config
                            .account_identifier
                            .as_deref()
                            .map(|value| value.trim().to_lowercase() == key)
                            .unwrap_or(false)
                })
            })
            .cloned()
            .ok_or_else(|| ProviderServiceError::NotFound {
                entity: "provider instance",
                id: candidate.instance_id.to_string(),
            })?;

        let mut config = target.config;
        // Only the importer-owned provenance moves; identity, layout, directories, model
        // preferences, role notes and business bindings stay exactly as the user configured
        // them.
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
        if config.region.is_none() {
            config.region = candidate.region.clone();
        }
        let instance_id = config.instance_id.clone();
        self.update_instance(config, credential).await?;
        Ok(instance_id)
    }
}

#[cfg(test)]
#[path = "service_import_tests.rs"]
mod tests;

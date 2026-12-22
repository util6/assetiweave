//! External account import facade.
//!
//! Split out of `service.rs` purely for file size. The discovery/classification logic lives in
//! the neutral [`crate::account_import`] module; this file is only the control-plane seam that
//! binds it to the instance repository, the `0600` credential store and the engine-native
//! `AuthOverlay` materialization.
//!
//! This crate never links `asset_core`, so it deliberately spawns **no** background work of
//! its own: the two-stage lightweight handshake probe for freshly imported instances is
//! dispatched by the host as an ADR-0017 pipeline task (see `report.probed`).

use std::path::Path;

use agent_contracts::{
    DriverKind, PortablePath, ProviderInstanceConfig, ProviderInstanceId, StorageLayout,
};

use crate::{
    account_import::{
        claude_api_key_plan, ensure_materializable, materialize_native_credential,
        native_home_anchor, overlay_anchor, write_private_file, AccountImportAdapterDescriptor,
        AccountImportItemStatus, AccountImportPreview, AccountImportReport, AccountImportRoot,
        AccountImportService, ExternalAccountCandidate,
    },
    domain::ProviderInstanceRecord,
    env_secrets,
    error::ProviderServiceError,
    gateway_templates::{plan_instance, template, GatewayInstancePlan},
    runtime::ProgressCallback,
};

use super::{ProviderCredentialWrite, ProviderService};

/// One registered import source plus what its probe found on this machine.
///
/// The descriptor half is static and vendor-declared; the probe half is what makes the
/// source picker honest about a machine that simply does not have that store.
#[derive(Clone, Debug)]
pub struct AccountImportAdapterStatus {
    pub descriptor: AccountImportAdapterDescriptor,
    /// The directory this adapter would read, when it found one.
    pub root: Option<String>,
    /// Stable machine identifier of the probe step that produced `root`.
    pub root_origin: Option<String>,
    /// Human-readable explanation of how the root was located.
    pub detail: String,
    /// True when the probe found a readable data root.
    pub detected: bool,
}

/// Refuses a candidate this build cannot turn into an instance the engine can authenticate
/// with, **before** any row is written.
///
/// Two shapes are refused: a credential with no usable secret at all, and an API-key Claude
/// account whose upstream endpoint cannot be handed to a child process. Both are honest
/// failures — the alternative is an instance that imports cleanly and then fails every turn.
fn ensure_importable(candidate: &ExternalAccountCandidate) -> Result<(), ProviderServiceError> {
    let Some(secret) = candidate.secret.as_ref() else {
        return Err(ProviderServiceError::invalid(
            "external credential was not decodable read-only",
        ));
    };
    ensure_materializable(&candidate.driver, secret, candidate.region.as_deref())?;
    if candidate.driver == DriverKind::Claude {
        claude_api_key_plan(secret, &candidate.instance_id)?;
    }
    Ok(())
}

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

    /// Lists every registered import source and what its probe found on this machine.
    ///
    /// Probing is read-only and cheap: an adapter that finds nothing reports `detected:
    /// false` instead of failing, because the source picker must work on a machine that has
    /// none of the stores.
    pub fn list_import_adapters(&self) -> Vec<AccountImportAdapterStatus> {
        let service = AccountImportService::new(self.anchors.clone());
        service
            .registry()
            .adapters()
            .iter()
            .map(|adapter| {
                let descriptor = adapter.descriptor();
                let probed = adapter.probe_root(&self.anchors.home, None);
                let detected = probed.detected();
                AccountImportAdapterStatus {
                    descriptor,
                    root: probed
                        .root
                        .as_ref()
                        .map(|path| path.to_string_lossy().to_string()),
                    root_origin: probed.origin,
                    detail: probed.detail,
                    detected,
                }
            })
            .collect()
    }

    /// Resolves one adapter's local data root, refusing an unknown `adapter_id`.
    pub fn probe_import_root(
        &self,
        adapter_id: &str,
        path: Option<&Path>,
    ) -> Result<AccountImportRoot, ProviderServiceError> {
        AccountImportService::new(self.anchors.clone()).probe(adapter_id, path)
    }

    /// Reads one adapter's account store and classifies what an apply would do.
    ///
    /// Strictly read-only: no file under a source root is opened for writing.
    ///
    /// The root this pass **actually** discovered through is returned beside the preview. A
    /// caller that probed separately to render the root would be showing a directory the
    /// discovery may never have read — two probes are two chances for the filesystem to move
    /// in between — so the preview is the single source of truth for both.
    pub async fn preview_account_import(
        &self,
        adapter_id: &str,
        path: Option<&Path>,
    ) -> Result<(AccountImportRoot, AccountImportPreview), ProviderServiceError> {
        let service = AccountImportService::new(self.anchors.clone());
        let root = service.probe(adapter_id, path)?;
        let discovery = service.discover(adapter_id, &root)?;
        let existing = self.repository.list_instances().await?;
        Ok((root, service.preview(discovery, &existing)))
    }

    /// Applies an import from one adapter.
    ///
    /// `New` candidates are created and `Refreshable` ones are updated in place; `Conflict` and
    /// `AlreadyUpToDate` are skipped. Re-running the same import is a no-op, which is what
    /// makes the neutral `import_source` fingerprint worth persisting.
    ///
    /// `selected_instance_ids` narrows the pass to the candidates the user ticked; `None`
    /// means "every actionable candidate", which is what the CLI does. `auto_probe` gates
    /// only the **report**: this crate never spawns a probe itself, so a caller that does not
    /// intend to probe asks for a report whose `probed` list is empty rather than reading a
    /// list it would then have to ignore.
    ///
    /// For every applied candidate the raw snapshot lands in the `0600` credential store and is
    /// then converted into the target engine's native `AuthOverlay` credential file, so the
    /// account is usable the moment the import returns — no second sign-in.
    pub async fn apply_account_import_with_progress(
        &self,
        adapter_id: &str,
        path: Option<&Path>,
        selected_instance_ids: Option<&[ProviderInstanceId]>,
        auto_probe: bool,
        progress: Option<ProgressCallback>,
    ) -> Result<AccountImportReport, ProviderServiceError> {
        let service = AccountImportService::new(self.anchors.clone());
        let root = service.probe(adapter_id, path)?;
        let discovery = service.discover(adapter_id, &root)?;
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
            // An explicitly ticked set is an allow-list, never a hint: a candidate the user
            // did not tick must not be imported even when it is perfectly importable.
            if let Some(selected) = selected_instance_ids {
                if !selected.contains(&item.instance_id) {
                    report.skipped += 1;
                    continue;
                }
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
            // Refuse before any row exists: an account whose upstream holds no usable secret
            // must surface as a failure, never as a half-imported instance.
            if let Err(error) = ensure_importable(candidate) {
                report
                    .failed
                    .push(crate::account_import::AccountImportFailure {
                        instance_id: item.instance_id,
                        message: error.user_message(),
                    });
                continue;
            }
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
            let previous_fp = self.instance_config_fingerprint(&record.config);
            match self.materialize_imported_credential(&record, candidate) {
                Ok(()) => {
                    let next_fp = self.instance_config_fingerprint(&record.config);
                    let _ = self
                        .invalidate_status_if_config_changed(&instance_id, &previous_fp, &next_fp)
                        .await;
                    if auto_probe {
                        report.probed.push(instance_id);
                    }
                }
                Err(error) => report
                    .failed
                    .push(crate::account_import::AccountImportFailure {
                        instance_id,
                        message: error.user_message(),
                    }),
            }
        }

        Ok(report)
    }

    /// Converts a decoded snapshot into the engine's native credential inside the instance's
    /// `AuthOverlay` directory.
    ///
    /// Only the **private** entries each driver declares private are written; the projection
    /// back to the native home stays owned by the engine driver. An API-key Claude account has
    /// no native file at all — its key lands in the instance's `0600` `<instance>.env.json`
    /// blob instead, which the driver's `claude_auth_hint` picks up through the environment.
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
        if record.config.driver == DriverKind::Claude {
            if let Some(synthesis) = claude_api_key_plan(secret, &record.config.instance_id)? {
                self.credentials.write_env_secrets(
                    &record.config.instance_id,
                    &env_secrets::encode(&synthesis.plan.env_secrets),
                )?;
            }
        }
        if record.config.driver == DriverKind::CodeBuddy {
            let token = ["access_token", "accessToken", "api_key", "apiKey"]
                .iter()
                .find_map(|key| secret.get(*key).and_then(serde_json::Value::as_str))
                .map(str::trim)
                .filter(|value| !value.is_empty());
            if let Some(token) = token {
                let mut secrets = env_secrets::decode(
                    self.credentials
                        .read_env_secrets(&record.config.instance_id)?
                        .as_deref(),
                );
                secrets.insert("CODEBUDDY_AUTH_TOKEN".to_string(), token.to_string());
                self.credentials.write_env_secrets(
                    &record.config.instance_id,
                    &env_secrets::encode(&secrets),
                )?;
            }
        }
        Ok(())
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

    /// Re-imports one already-existing account without disturbing anything the user edited
    /// locally beyond the provenance fields the importer owns.
    ///
    /// The target is resolved by `(engine, credential fingerprint)` as well as by instance id:
    /// an account the user renamed after the first import must still refresh **in place**,
    /// because deleting and recreating it would throw away its model preferences, `role_notes`
    /// and business bindings.
    async fn refresh_imported_instance(
        &self,
        candidate: &ExternalAccountCandidate,
        credential: Option<ProviderCredentialWrite>,
    ) -> Result<ProviderInstanceId, ProviderServiceError> {
        let existing = self.list_instances().await?;
        let target = crate::account_import::find_matching_existing(&existing, candidate)
            .cloned()
            .ok_or_else(|| ProviderServiceError::NotFound {
                entity: "provider instance",
                id: candidate.instance_id.to_string(),
            })?;

        let mut config = target.config;
        // Only the importer-owned provenance moves; identity, layout, directories, model
        // preferences, role notes and business bindings stay exactly as the user configured
        // them. Writing the three-segment form here is what migrates a row off the
        // historical two-segment provenance.
        config.import_source = Some(candidate.import_source());
        if config.account_identifier.is_none() {
            config.account_identifier = candidate.account_identifier.clone();
        }
        if config.display_name.is_none() {
            config.display_name = candidate.display_name.clone();
        }
        if config.region.is_none() {
            config.region = candidate.region.clone();
        }
        crate::service::apply_imported_plan_label(&mut config, candidate.plan_label.as_deref());
        let instance_id = config.instance_id.clone();
        self.update_instance(config, credential).await?;
        Ok(instance_id)
    }
}

#[cfg(test)]
#[path = "service_import_tests.rs"]
mod tests;

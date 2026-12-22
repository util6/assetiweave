//! Provider-instance lifecycle: create / read / update / delete, enable-disable,
//! custom-model supplements and sign-out.
//!
//! Split out of `service.rs` purely for file size. These are inherent
//! [`ProviderService`] methods living in a child module of `service`, so they keep direct
//! access to the service's private state (`repository`, `credentials`, `status_cache`)
//! without widening any visibility.

use agent_contracts::{
    ModelDescriptor, ProviderAuthStatus, ProviderHealthState, ProviderInstanceConfig,
    ProviderInstanceId, ProviderStatusSnapshot, StorageLayout,
};
use chrono::Utc;

use crate::{
    acp_market::effective_runtime_driver, domain::ProviderInstanceRecord,
    error::ProviderServiceError,
};

use super::{ProviderCredentialWrite, ProviderService};

impl ProviderService {
    /// Rejects a second native-primary instance for one driver.
    ///
    /// Every managed layout (`auth_overlay` / `isolated_data`) points *at* the vendor's native
    /// home, so two native-primary instances of one engine would claim the same directory twice
    /// and fight over its credential files. A driver therefore owns at most one native-primary
    /// slot; `existing_instance_id` is excluded so an instance can update itself.
    async fn ensure_single_native_primary(
        &self,
        config: &ProviderInstanceConfig,
        exclude: Option<&ProviderInstanceId>,
    ) -> Result<(), ProviderServiceError> {
        if config.storage_layout != StorageLayout::NativePrimary {
            return Ok(());
        }
        let Some(existing) = self
            .repository
            .find_native_primary_instance_id(&config.driver)
            .await?
        else {
            return Ok(());
        };
        if exclude.is_some_and(|id| id == &existing) {
            return Ok(());
        }
        Err(ProviderServiceError::NativePrimaryAlreadyExists {
            driver: config.driver.as_str().to_string(),
            existing: existing.to_string(),
        })
    }

    // ---- instances ------------------------------------------------------

    pub async fn list_instances(
        &self,
    ) -> Result<Vec<ProviderInstanceRecord>, ProviderServiceError> {
        self.repository.list_instances().await
    }

    pub async fn get_instance(
        &self,
        instance_id: &ProviderInstanceId,
    ) -> Result<ProviderInstanceRecord, ProviderServiceError> {
        self.repository
            .get_instance(instance_id)
            .await?
            .ok_or_else(|| ProviderServiceError::NotFound {
                entity: "provider instance",
                id: instance_id.to_string(),
            })
    }

    pub async fn create_instance(
        &self,
        mut config: ProviderInstanceConfig,
        credential: Option<ProviderCredentialWrite>,
    ) -> Result<ProviderInstanceRecord, ProviderServiceError> {
        config.validate()?;
        if self
            .repository
            .get_instance(&config.instance_id)
            .await?
            .is_some()
        {
            return Err(ProviderServiceError::AlreadyExists {
                entity: "provider instance",
                id: config.instance_id.to_string(),
            });
        }
        self.ensure_single_native_primary(&config, None).await?;

        let previous = self.credentials.read(&config.instance_id)?;
        let wrote_credential = if let Some(credential) = credential {
            config.credential_ref = Some(
                self.credentials
                    .write(&config.instance_id, credential.as_bytes())?,
            );
            true
        } else {
            false
        };

        let record = ProviderInstanceRecord::new(config, Utc::now());
        match self.repository.insert_instance(&record).await {
            Ok(()) => {
                self.sync_managed_stream(&record.config).await;
                Ok(record)
            }
            Err(error) => {
                if wrote_credential {
                    let _ = self
                        .credentials
                        .restore(&record.config.instance_id, previous.as_deref());
                }
                Err(error)
            }
        }
    }

    pub async fn update_instance(
        &self,
        config: ProviderInstanceConfig,
        credential: Option<ProviderCredentialWrite>,
    ) -> Result<ProviderInstanceRecord, ProviderServiceError> {
        self.update_instance_internal(config, credential, true)
            .await
    }

    pub(super) async fn update_instance_internal(
        &self,
        mut config: ProviderInstanceConfig,
        credential: Option<ProviderCredentialWrite>,
        preserve_existing_credential_ref: bool,
    ) -> Result<ProviderInstanceRecord, ProviderServiceError> {
        config.validate()?;
        let existing = self
            .repository
            .get_instance(&config.instance_id)
            .await?
            .ok_or_else(|| ProviderServiceError::NotFound {
                entity: "provider instance",
                id: config.instance_id.to_string(),
            })?;
        if existing.config.storage_layout == StorageLayout::NativePrimary
            && config.storage_layout != StorageLayout::NativePrimary
        {
            return Err(ProviderServiceError::NativePrimaryProtected {
                instance_id: existing.config.instance_id.to_string(),
            });
        }
        self.ensure_single_native_primary(&config, Some(&config.instance_id))
            .await?;

        let previous_fp = self.instance_config_fingerprint(&existing.config);
        let previous = if credential.is_some() {
            self.credentials.read(&config.instance_id)?
        } else {
            None
        };
        let wrote_credential = if let Some(credential) = credential {
            config.credential_ref = Some(
                self.credentials
                    .write(&config.instance_id, credential.as_bytes())?,
            );
            true
        } else {
            if preserve_existing_credential_ref {
                config.credential_ref = existing.config.credential_ref.clone();
            }
            false
        };

        let record = ProviderInstanceRecord {
            config,
            created_at: existing.created_at,
            updated_at: Utc::now(),
        };
        match self.repository.update_instance(&record).await {
            Ok(true) => {
                let next_fp = self.instance_config_fingerprint(&record.config);
                let _ = self
                    .invalidate_status_if_config_changed(
                        &record.config.instance_id,
                        &previous_fp,
                        &next_fp,
                    )
                    .await;
                self.sync_managed_stream(&record.config).await;
                Ok(record)
            }
            Ok(false) => {
                if wrote_credential {
                    let _ = self
                        .credentials
                        .restore(&record.config.instance_id, previous.as_deref());
                }
                Err(ProviderServiceError::NotFound {
                    entity: "provider instance",
                    id: record.config.instance_id.to_string(),
                })
            }
            Err(error) => {
                if wrote_credential {
                    let _ = self
                        .credentials
                        .restore(&record.config.instance_id, previous.as_deref());
                }
                Err(error)
            }
        }
    }

    /// Physically deletes an instance together with its stored credentials.
    ///
    /// A [`StorageLayout::NativePrimary`] instance is the machine's own default slot for that
    /// engine and is **never** deletable: it may be disabled, but removing it would leave the
    /// engine with no addressable instance at all.
    ///
    /// [`StorageLayout::NativePrimary`]: agent_contracts::StorageLayout::NativePrimary
    pub async fn delete_instance(
        &self,
        instance_id: &ProviderInstanceId,
    ) -> Result<(), ProviderServiceError> {
        let existing = self
            .repository
            .get_instance(instance_id)
            .await?
            .ok_or_else(|| ProviderServiceError::NotFound {
                entity: "provider instance",
                id: instance_id.to_string(),
            })?;
        if existing.config.storage_layout == agent_contracts::StorageLayout::NativePrimary {
            return Err(ProviderServiceError::NativePrimaryProtected {
                instance_id: instance_id.to_string(),
            });
        }
        let previous = self.credentials.read(instance_id)?;
        let removed_credential = self.credentials.delete(instance_id)?;

        match self.repository.delete_instance(instance_id).await {
            Ok(true) => {
                // The env-secret blob is a sibling file and is not covered by the
                // credential rollback above; drop it only after the row is gone.
                let _ = self.credentials.delete_env_secrets(instance_id);
                self.unsync_managed_stream(instance_id).await;
                Ok(())
            }
            Ok(false) => {
                if removed_credential {
                    let _ = self.credentials.restore(instance_id, previous.as_deref());
                }
                Err(ProviderServiceError::NotFound {
                    entity: "provider instance",
                    id: instance_id.to_string(),
                })
            }
            Err(error) => {
                if removed_credential {
                    let _ = self.credentials.restore(instance_id, previous.as_deref());
                }
                Err(error)
            }
        }
    }

    pub async fn set_instance_enabled(
        &self,
        instance_id: &ProviderInstanceId,
        enabled: bool,
    ) -> Result<ProviderInstanceRecord, ProviderServiceError> {
        let existing = self.get_instance(instance_id).await?;
        let mut config = existing.config;
        config.enabled = enabled;
        let record = self.update_instance(config, None).await?;
        self.rehydrate_status(&record).await?;
        Ok(record)
    }

    /// Replaces the instance's custom model supplements while preserving discovered
    /// and bundled-manifest models. Custom supplements are persisted in the cached
    /// status snapshot so the workspace renders them immediately after save, without
    /// spawning any probe subprocess.
    pub async fn update_instance_custom_models(
        &self,
        instance_id: &ProviderInstanceId,
        custom_models: Vec<ModelDescriptor>,
    ) -> Result<ProviderStatusSnapshot, ProviderServiceError> {
        let mut snapshot = self.status_snapshot(instance_id).await?;
        let mut merged: Vec<ModelDescriptor> = snapshot
            .models
            .iter()
            .filter(|model| !model.is_custom)
            .cloned()
            .collect();
        for mut model in custom_models {
            if model.slug.trim().is_empty() {
                continue;
            }
            if merged.iter().any(|existing| existing.slug == model.slug) {
                continue;
            }
            model.is_custom = true;
            merged.push(model);
        }
        snapshot.models = merged;
        self.status_cache.store(&snapshot).await?;
        Ok(snapshot)
    }

    /// Clears credentials and marks the instance unauthenticated without deleting it.
    ///
    /// Only the *auth* credential file is removed. Sensitive environment variables
    /// live in a separate `<instance>.env.json` blob and intentionally survive a
    /// sign-out: runtime configuration is not an authentication artefact. Deleting
    /// the instance removes both.
    ///
    /// Sign-out never touches a vendor's native home directory: it only removes the
    /// control-plane-owned credential files, so a [`StorageLayout::NativePrimary`]
    /// instance keeps the machine's own login exactly as it was.
    ///
    /// [`StorageLayout::NativePrimary`]: agent_contracts::StorageLayout::NativePrimary
    pub async fn sign_out_instance(
        &self,
        instance_id: &ProviderInstanceId,
    ) -> Result<ProviderInstanceRecord, ProviderServiceError> {
        let existing = self.get_instance(instance_id).await?;
        let previous = self.credentials.read(instance_id)?;
        self.credentials.delete(instance_id)?;
        let mut config = existing.config;
        config.credential_ref = None;
        let record = match self.update_instance_internal(config, None, false).await {
            Ok(record) => record,
            Err(error) => {
                let _ = self.credentials.restore(instance_id, previous.as_deref());
                return Err(error);
            }
        };

        let runtime = self
            .repository
            .get_runtime(&effective_runtime_driver(&record.config))
            .await?;
        let mut snapshot = self
            .status_cache
            .fallback_snapshot(&record, runtime.as_ref());
        snapshot.auth_status = ProviderAuthStatus::Unauthenticated;
        snapshot.usage_limits = None;
        snapshot.state = if record.config.enabled {
            ProviderHealthState::Warning
        } else {
            ProviderHealthState::Disabled
        };
        snapshot.checked_at = Utc::now();
        self.status_cache.store(&snapshot).await?;
        Ok(record)
    }
}

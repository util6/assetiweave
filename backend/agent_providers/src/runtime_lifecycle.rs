//! Managed-runtime lifecycle: discovery, the four install forms, upgrade and
//! boundary-checked uninstall.
//!
//! Split out of `service.rs` purely for file size. These are inherent
//! [`ProviderService`] methods living in a child module of `service`, so they
//! keep direct access to the service's private state (`repository`, `paths`,
//! `anchors`, `runtime_probe`, `runtime_installer`, `coordinator`,
//! `session_leases`) while the rest of `service.rs` stays focused on instances,
//! status, quota and import.

use agent_contracts::DriverKind;
use chrono::Utc;

use crate::{
    coordinator::MaintenanceScope,
    domain::{ProviderRuntimeRecord, RuntimeForm, RuntimeSource},
    error::ProviderServiceError,
    runtime::{
        self, default_launch_args, BinaryArchiveInstall, CustomRuntimeRegistration,
        InstalledRuntime, ManagedRuntimeRequest, PackageRuntimeInstall, ProgressCallback,
    },
};

use super::ProviderService;

impl ProviderService {
    /// Discovers a system runtime without replacing an existing managed install
    /// or a user-registered custom command.
    pub async fn discover_runtime(
        &self,
        driver: &DriverKind,
    ) -> Result<Option<ProviderRuntimeRecord>, ProviderServiceError> {
        if let Some(existing) = self.repository.get_runtime(driver).await? {
            if existing.source == RuntimeSource::Managed
                || existing.form == Some(RuntimeForm::CustomCommand)
            {
                return Ok(Some(existing));
            }
        }
        let Some(path) = self.runtime_probe.locate(driver) else {
            return self.repository.get_runtime(driver).await;
        };
        let binary_path = self.anchors.fold_portable(&path)?;
        let record = ProviderRuntimeRecord {
            driver: driver.clone(),
            source: RuntimeSource::SystemPath,
            form: None,
            binary_path: Some(binary_path.as_str().to_string()),
            managed_dir: None,
            version: None,
            // A verified local install may still need a sub-command to expose ACP
            // (`opencode acp`); the ledger is the single place that remembers it.
            launch_args: default_launch_args(driver),
            env: Default::default(),
            updated_at: Utc::now(),
        };
        self.repository.upsert_runtime(&record).await?;
        Ok(Some(record))
    }

    pub async fn discover_all_runtimes(
        &self,
        drivers: &[DriverKind],
    ) -> Result<Vec<ProviderRuntimeRecord>, ProviderServiceError> {
        let mut records = Vec::new();
        for driver in drivers {
            if let Some(record) = self.discover_runtime(driver).await? {
                records.push(record);
            }
        }
        Ok(records)
    }

    /// Installs a prebuilt binary/archive runtime for the current host.
    pub async fn install_binary_runtime(
        &self,
        driver: &DriverKind,
        request: BinaryArchiveInstall,
        progress: Option<ProgressCallback>,
    ) -> Result<ProviderRuntimeRecord, ProviderServiceError> {
        self.run_managed_install(
            driver,
            ManagedRuntimeRequest::Binary(request),
            progress,
            false,
        )
        .await
    }

    /// Prepares an isolated `npx` / `uvx` runtime and records its launch vector.
    pub async fn install_package_runtime(
        &self,
        driver: &DriverKind,
        request: PackageRuntimeInstall,
        progress: Option<ProgressCallback>,
    ) -> Result<ProviderRuntimeRecord, ProviderServiceError> {
        self.run_managed_install(
            driver,
            ManagedRuntimeRequest::Package(request),
            progress,
            false,
        )
        .await
    }

    /// Registers a locally provided command in manually-maintained mode.
    pub async fn register_custom_runtime(
        &self,
        driver: &DriverKind,
        request: CustomRuntimeRegistration,
    ) -> Result<ProviderRuntimeRecord, ProviderServiceError> {
        let installed = runtime::prepare_custom(&request).await?;
        self.persist_record(
            driver.clone(),
            RuntimeSource::SystemPath,
            RuntimeForm::CustomCommand,
            installed,
        )
        .await
    }

    /// Upgrades an app-owned runtime. A manually maintained runtime is refused
    /// without touching the external executable.
    pub async fn upgrade_managed_runtime(
        &self,
        driver: &DriverKind,
        request: ManagedRuntimeRequest,
        progress: Option<ProgressCallback>,
    ) -> Result<ProviderRuntimeRecord, ProviderServiceError> {
        self.run_managed_install(driver, request, progress, true)
            .await
    }

    async fn run_managed_install(
        &self,
        driver: &DriverKind,
        request: ManagedRuntimeRequest,
        progress: Option<ProgressCallback>,
        require_owned_existing: bool,
    ) -> Result<ProviderRuntimeRecord, ProviderServiceError> {
        let installer = self.runtime_installer.clone();
        let managed_root = self.paths.managed_runtimes_dir.clone();
        let driver_clone = driver.clone();
        let scope = MaintenanceScope::runtime(driver.as_str());
        self.coordinator
            .run_serialized(&scope, || async move {
                if require_owned_existing {
                    let existing = self
                        .repository
                        .get_runtime(&driver_clone)
                        .await?
                        .ok_or_else(|| ProviderServiceError::NotFound {
                            entity: "provider runtime",
                            id: driver_clone.to_string(),
                        })?;
                    if runtime::managed_dir_if_owned(&existing, &managed_root, &self.anchors)
                        .await
                        .is_none()
                    {
                        return Err(ProviderServiceError::RuntimeManualOnly {
                            driver: driver_clone.to_string(),
                        });
                    }
                }
                let installed = match &request {
                    ManagedRuntimeRequest::Binary(spec) => {
                        installer
                            .install_binary(&driver_clone, spec, &managed_root, progress.as_ref())
                            .await?
                    }
                    ManagedRuntimeRequest::Package(spec) => {
                        installer
                            .install_package(&driver_clone, spec, &managed_root)
                            .await?
                    }
                };
                self.persist_record(
                    driver_clone,
                    RuntimeSource::Managed,
                    installed.form,
                    installed,
                )
                .await
            })
            .await
    }

    async fn persist_record(
        &self,
        driver: DriverKind,
        source: RuntimeSource,
        form: RuntimeForm,
        installed: InstalledRuntime,
    ) -> Result<ProviderRuntimeRecord, ProviderServiceError> {
        let binary_path = self.anchors.fold_portable(&installed.binary_path)?;
        let managed_dir = match installed.managed_dir {
            Some(dir) => Some(self.anchors.fold_portable(&dir)?.as_str().to_string()),
            None => None,
        };
        let record = ProviderRuntimeRecord {
            driver,
            source,
            form: Some(form),
            binary_path: Some(binary_path.as_str().to_string()),
            managed_dir,
            version: installed.version,
            launch_args: installed.launch_args,
            env: installed.env,
            updated_at: Utc::now(),
        };
        self.repository.upsert_runtime(&record).await?;
        Ok(record)
    }

    /// Removes an app-owned runtime after proving nothing is using it.
    ///
    /// Runs under the runtime single-flight gate so a concurrent install/upgrade
    /// cannot race the removal. Inside that gate both an active session (a live
    /// one-shot turn or persistent session) and a still-enabled instance reject
    /// the request with distinct structured errors, so a session that outlives a
    /// disabled instance can never have its version directory deleted underneath
    /// it.
    pub async fn uninstall_runtime(&self, driver: &DriverKind) -> Result<(), ProviderServiceError> {
        let scope = MaintenanceScope::runtime(driver.as_str());
        let driver_clone = driver.clone();
        self.coordinator
            .try_run_exclusive(&scope, || async move {
                let Some(record) = self.repository.get_runtime(&driver_clone).await? else {
                    return Ok(());
                };
                let Some(managed_dir) = runtime::managed_dir_if_owned(
                    &record,
                    &self.paths.managed_runtimes_dir,
                    &self.anchors,
                )
                .await
                else {
                    return Err(ProviderServiceError::RuntimeManualOnly {
                        driver: driver_clone.to_string(),
                    });
                };
                let active_sessions = self.session_leases.count(driver_clone.as_str());
                if active_sessions > 0 {
                    return Err(ProviderServiceError::RuntimeHasActiveSessions {
                        driver: driver_clone.to_string(),
                        active_sessions,
                    });
                }
                let enabled = self
                    .repository
                    .count_enabled_instances_for_driver(&driver_clone)
                    .await?;
                if enabled > 0 {
                    return Err(ProviderServiceError::RuntimeInUse {
                        driver: driver_clone.to_string(),
                        instance_count: enabled,
                    });
                }
                runtime::remove_managed(&managed_dir, &self.paths.managed_runtimes_dir).await?;
                self.repository.delete_runtime(&driver_clone).await?;
                Ok(())
            })
            .await
    }
}

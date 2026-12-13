use std::collections::HashMap;

use agent_contracts::{
    DriverKind, InstanceModelPreferences, PortablePath, ProviderEnvVar, ProviderInstanceConfig,
    ProviderInstanceId, ProviderStatusSnapshot, StorageLayout,
};
use chrono::{DateTime, SecondsFormat, Utc};
use sqlx::{Row, SqlitePool};

use crate::{
    domain::{
        ProviderInstanceRecord, ProviderQuotaSource, ProviderRuntimeRecord, RuntimeForm,
        RuntimeSource,
    },
    error::ProviderServiceError,
};

/// Thin SQLite repository for the M001 control-plane tables.
#[derive(Clone, Debug)]
pub struct ProviderRepository {
    pool: SqlitePool,
}

impl ProviderRepository {
    pub fn new(pool: SqlitePool) -> Self {
        Self { pool }
    }

    pub fn pool(&self) -> &SqlitePool {
        &self.pool
    }

    // ---- runtimes -------------------------------------------------------

    pub async fn upsert_runtime(
        &self,
        record: &ProviderRuntimeRecord,
    ) -> Result<(), ProviderServiceError> {
        sqlx::query(
            "INSERT INTO provider_runtimes \
             (driver_kind, source, runtime_form, binary_path, managed_dir, version, \
              launch_args_json, env_json, updated_at) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9) \
             ON CONFLICT(driver_kind) DO UPDATE SET \
               source = excluded.source, \
               runtime_form = excluded.runtime_form, \
               binary_path = excluded.binary_path, \
               managed_dir = excluded.managed_dir, \
               version = excluded.version, \
               launch_args_json = excluded.launch_args_json, \
               env_json = excluded.env_json, \
               updated_at = excluded.updated_at",
        )
        .bind(record.driver.as_str())
        .bind(record.source.as_str())
        .bind(record.form.map(|form| form.as_str()))
        .bind(&record.binary_path)
        .bind(&record.managed_dir)
        .bind(&record.version)
        .bind(serde_json::to_string(&record.launch_args)?)
        .bind(serde_json::to_string(&record.env)?)
        .bind(format_timestamp(record.updated_at))
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn get_runtime(
        &self,
        driver: &DriverKind,
    ) -> Result<Option<ProviderRuntimeRecord>, ProviderServiceError> {
        let row = sqlx::query("SELECT * FROM provider_runtimes WHERE driver_kind = ?1")
            .bind(driver.as_str())
            .fetch_optional(&self.pool)
            .await?;
        row.as_ref().map(runtime_from_row).transpose()
    }

    pub async fn list_runtimes(&self) -> Result<Vec<ProviderRuntimeRecord>, ProviderServiceError> {
        let rows = sqlx::query("SELECT * FROM provider_runtimes ORDER BY driver_kind ASC")
            .fetch_all(&self.pool)
            .await?;
        rows.iter().map(runtime_from_row).collect()
    }

    pub async fn delete_runtime(&self, driver: &DriverKind) -> Result<bool, ProviderServiceError> {
        let result = sqlx::query("DELETE FROM provider_runtimes WHERE driver_kind = ?1")
            .bind(driver.as_str())
            .execute(&self.pool)
            .await?;
        Ok(result.rows_affected() > 0)
    }

    // ---- instances ------------------------------------------------------

    pub async fn insert_instance(
        &self,
        record: &ProviderInstanceRecord,
    ) -> Result<(), ProviderServiceError> {
        let config = &record.config;
        let result = sqlx::query(
            "INSERT INTO provider_instances \
             (instance_id, driver_kind, display_name, enabled, storage_layout, auth_method, \
              account_identifier, isolated_dir, shared_home_dir, binary_override_path, \
              launch_args_json, env_overrides_json, default_model, credential_ref, accent_color, \
              driver_config_json, role_notes, gateway_template_id, import_source, region, \
              plan_label, plan_label_source, created_at, updated_at) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, \
                     ?17, ?18, ?19, ?20, ?21, ?22, ?23, ?24)",
        )
        .bind(config.instance_id.as_str())
        .bind(config.driver.as_str())
        .bind(&config.display_name)
        .bind(i64::from(config.enabled))
        .bind(storage_layout_str(config.storage_layout))
        .bind(&config.auth_method)
        .bind(&config.account_identifier)
        .bind(portable_opt(&config.isolated_dir))
        .bind(portable_opt(&config.shared_home_dir))
        .bind(portable_opt(&config.binary_override_path))
        .bind(serde_json::to_string(&config.launch_args)?)
        .bind(serde_json::to_string(&config.env_overrides)?)
        .bind(&config.default_model)
        .bind(&config.credential_ref)
        .bind(&config.accent_color)
        .bind(
            config
                .driver_config
                .as_ref()
                .map(serde_json::to_string)
                .transpose()?,
        )
        .bind(&config.role_notes)
        .bind(&config.gateway_template_id)
        .bind(&config.import_source)
        .bind(&config.region)
        .bind(&config.plan_label)
        .bind(&config.plan_label_source)
        .bind(format_timestamp(record.created_at))
        .bind(format_timestamp(record.updated_at))
        .execute(&self.pool)
        .await;

        match result {
            Ok(_) => Ok(()),
            Err(error) if is_unique_violation(&error) => Err(ProviderServiceError::AlreadyExists {
                entity: "provider instance",
                id: config.instance_id.to_string(),
            }),
            Err(error) => Err(error.into()),
        }
    }

    pub async fn update_instance(
        &self,
        record: &ProviderInstanceRecord,
    ) -> Result<bool, ProviderServiceError> {
        let config = &record.config;
        let result = sqlx::query(
            "UPDATE provider_instances SET \
               driver_kind = ?2, display_name = ?3, enabled = ?4, storage_layout = ?5, \
               auth_method = ?6, account_identifier = ?7, isolated_dir = ?8, \
               shared_home_dir = ?9, binary_override_path = ?10, launch_args_json = ?11, \
               env_overrides_json = ?12, default_model = ?13, credential_ref = ?14, \
               accent_color = ?15, driver_config_json = ?16, role_notes = ?17, \
               gateway_template_id = ?18, import_source = ?19, region = ?20, \
               plan_label = ?21, plan_label_source = ?22, updated_at = ?23 \
             WHERE instance_id = ?1",
        )
        .bind(config.instance_id.as_str())
        .bind(config.driver.as_str())
        .bind(&config.display_name)
        .bind(i64::from(config.enabled))
        .bind(storage_layout_str(config.storage_layout))
        .bind(&config.auth_method)
        .bind(&config.account_identifier)
        .bind(portable_opt(&config.isolated_dir))
        .bind(portable_opt(&config.shared_home_dir))
        .bind(portable_opt(&config.binary_override_path))
        .bind(serde_json::to_string(&config.launch_args)?)
        .bind(serde_json::to_string(&config.env_overrides)?)
        .bind(&config.default_model)
        .bind(&config.credential_ref)
        .bind(&config.accent_color)
        .bind(
            config
                .driver_config
                .as_ref()
                .map(serde_json::to_string)
                .transpose()?,
        )
        .bind(&config.role_notes)
        .bind(&config.gateway_template_id)
        .bind(&config.import_source)
        .bind(&config.region)
        .bind(&config.plan_label)
        .bind(&config.plan_label_source)
        .bind(format_timestamp(record.updated_at))
        .execute(&self.pool)
        .await?;
        Ok(result.rows_affected() > 0)
    }

    pub async fn get_instance(
        &self,
        instance_id: &ProviderInstanceId,
    ) -> Result<Option<ProviderInstanceRecord>, ProviderServiceError> {
        let row = sqlx::query("SELECT * FROM provider_instances WHERE instance_id = ?1")
            .bind(instance_id.as_str())
            .fetch_optional(&self.pool)
            .await?;
        row.as_ref().map(instance_from_row).transpose()
    }

    pub async fn list_instances(
        &self,
    ) -> Result<Vec<ProviderInstanceRecord>, ProviderServiceError> {
        let rows = sqlx::query(
            "SELECT * FROM provider_instances ORDER BY driver_kind ASC, created_at ASC, instance_id ASC",
        )
        .fetch_all(&self.pool)
        .await?;
        rows.iter().map(instance_from_row).collect()
    }

    pub async fn delete_instance(
        &self,
        instance_id: &ProviderInstanceId,
    ) -> Result<bool, ProviderServiceError> {
        let result = sqlx::query("DELETE FROM provider_instances WHERE instance_id = ?1")
            .bind(instance_id.as_str())
            .execute(&self.pool)
            .await?;
        Ok(result.rows_affected() > 0)
    }

    pub async fn count_instances_for_driver(
        &self,
        driver: &DriverKind,
    ) -> Result<u64, ProviderServiceError> {
        let count: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM provider_instances WHERE driver_kind = ?1")
                .bind(driver.as_str())
                .fetch_one(&self.pool)
                .await?;
        Ok(u64::try_from(count).unwrap_or(0))
    }

    /// Id of the instance currently holding this driver's native-primary slot, if any.
    ///
    /// A driver may own many managed instances but only one `native_primary`: every managed
    /// layout points *at* the vendor's native home, so a second native-primary would claim the
    /// same directory twice.
    pub async fn find_native_primary_instance_id(
        &self,
        driver: &DriverKind,
    ) -> Result<Option<ProviderInstanceId>, ProviderServiceError> {
        let raw: Option<String> = sqlx::query_scalar(
            "SELECT instance_id FROM provider_instances \
             WHERE driver_kind = ?1 AND storage_layout = 'native_primary' \
             ORDER BY created_at ASC, instance_id ASC LIMIT 1",
        )
        .bind(driver.as_str())
        .fetch_optional(&self.pool)
        .await?;
        raw.map(|value| ProviderInstanceId::parse(value).map_err(Into::into))
            .transpose()
    }

    /// Enabled instance references to a driver. Only these block an uninstall;
    /// a disabled instance no longer holds an active runtime reference.
    ///
    /// Counts both direct `driver_kind == driver` references and
    /// `GenericAcp` instances whose `driver_config.agent` resolves to `driver`.
    pub async fn count_enabled_instances_for_driver(
        &self,
        driver: &DriverKind,
    ) -> Result<u64, ProviderServiceError> {
        let rows = sqlx::query(
            "SELECT driver_kind, driver_config_json FROM provider_instances WHERE enabled = 1",
        )
        .fetch_all(&self.pool)
        .await?;
        let mut count = 0u64;
        for row in rows {
            let row_driver = row.try_get::<String, _>("driver_kind")?;
            if row_driver == driver.as_str() {
                count += 1;
                continue;
            }
            if row_driver == DriverKind::GenericAcp.as_str() {
                let raw_config: Option<String> = row.try_get("driver_config_json")?;
                let parsed = raw_config
                    .as_deref()
                    .and_then(|raw| serde_json::from_str::<serde_json::Value>(raw).ok());
                if let Some(agent_id) =
                    crate::acp_market::extract_generic_acp_agent_id(parsed.as_ref())
                {
                    if crate::acp_market::runtime_driver_for_agent(agent_id) == *driver {
                        count += 1;
                    }
                }
            }
        }
        Ok(count)
    }

    // ---- status cache ---------------------------------------------------

    pub async fn upsert_status(
        &self,
        snapshot: &ProviderStatusSnapshot,
    ) -> Result<(), ProviderServiceError> {
        sqlx::query(
            "INSERT INTO provider_status_cache \
             (instance_id, snapshot_json, state, auth_status, account_identifier, version, \
              checked_at, error_code, error_message) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9) \
             ON CONFLICT(instance_id) DO UPDATE SET \
               snapshot_json = excluded.snapshot_json, state = excluded.state, \
               auth_status = excluded.auth_status, \
               account_identifier = excluded.account_identifier, version = excluded.version, \
               checked_at = excluded.checked_at, error_code = excluded.error_code, \
               error_message = excluded.error_message",
        )
        .bind(snapshot.instance_id.as_str())
        .bind(serde_json::to_string(snapshot)?)
        .bind(enum_wire(&snapshot.state)?)
        .bind(enum_wire(&snapshot.auth_status)?)
        .bind(&snapshot.account_identifier)
        .bind(&snapshot.version)
        .bind(format_timestamp(snapshot.checked_at))
        .bind(&snapshot.error_code)
        .bind(&snapshot.message)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn get_status(
        &self,
        instance_id: &ProviderInstanceId,
    ) -> Result<Option<ProviderStatusSnapshot>, ProviderServiceError> {
        let row =
            sqlx::query("SELECT snapshot_json FROM provider_status_cache WHERE instance_id = ?1")
                .bind(instance_id.as_str())
                .fetch_optional(&self.pool)
                .await?;
        row.as_ref().map(status_from_row).transpose()
    }

    pub async fn list_statuses(&self) -> Result<Vec<ProviderStatusSnapshot>, ProviderServiceError> {
        let rows =
            sqlx::query("SELECT snapshot_json FROM provider_status_cache ORDER BY instance_id ASC")
                .fetch_all(&self.pool)
                .await?;
        rows.iter().map(status_from_row).collect()
    }

    pub async fn delete_status(
        &self,
        instance_id: &ProviderInstanceId,
    ) -> Result<bool, ProviderServiceError> {
        let result = sqlx::query("DELETE FROM provider_status_cache WHERE instance_id = ?1")
            .bind(instance_id.as_str())
            .execute(&self.pool)
            .await?;
        Ok(result.rows_affected() > 0)
    }

    // ---- model preferences ----------------------------------------------

    pub async fn upsert_model_preferences(
        &self,
        instance_id: &ProviderInstanceId,
        preferences: &InstanceModelPreferences,
    ) -> Result<(), ProviderServiceError> {
        sqlx::query(
            "INSERT INTO provider_model_preferences (instance_id, preferences_json, updated_at) \
             VALUES (?1, ?2, ?3) \
             ON CONFLICT(instance_id) DO UPDATE SET \
               preferences_json = excluded.preferences_json, \
               updated_at = excluded.updated_at",
        )
        .bind(instance_id.as_str())
        .bind(serde_json::to_string(preferences)?)
        .bind(format_timestamp(Utc::now()))
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn get_model_preferences(
        &self,
        instance_id: &ProviderInstanceId,
    ) -> Result<InstanceModelPreferences, ProviderServiceError> {
        let row = sqlx::query(
            "SELECT preferences_json FROM provider_model_preferences WHERE instance_id = ?1",
        )
        .bind(instance_id.as_str())
        .fetch_optional(&self.pool)
        .await?;
        match row {
            Some(row) => {
                let raw = row.try_get::<String, _>("preferences_json")?;
                Ok(serde_json::from_str(&raw).unwrap_or_default())
            }
            None => Ok(InstanceModelPreferences::default()),
        }
    }

    /// Returns every persisted preference set, keyed by instance ID. Used by the
    /// execution bridge to project model selectors without N+1 round-trips.
    pub async fn list_model_preferences(
        &self,
    ) -> Result<Vec<(ProviderInstanceId, InstanceModelPreferences)>, ProviderServiceError> {
        let rows = sqlx::query(
            "SELECT instance_id, preferences_json FROM provider_model_preferences \
             ORDER BY instance_id ASC",
        )
        .fetch_all(&self.pool)
        .await?;
        rows.iter()
            .map(|row| {
                let instance_id =
                    ProviderInstanceId::parse(row.try_get::<String, _>("instance_id")?)?;
                let raw = row.try_get::<String, _>("preferences_json")?;
                Ok((instance_id, serde_json::from_str(&raw).unwrap_or_default()))
            })
            .collect()
    }

    // ---- quota sources --------------------------------------------------

    pub async fn upsert_quota_source(
        &self,
        source: &ProviderQuotaSource,
    ) -> Result<(), ProviderServiceError> {
        sqlx::query(
            "INSERT INTO provider_quota_sources (instance_id, endpoint, label, updated_at) \
             VALUES (?1, ?2, ?3, ?4) \
             ON CONFLICT(instance_id) DO UPDATE SET \
               endpoint = excluded.endpoint, label = excluded.label, \
               updated_at = excluded.updated_at",
        )
        .bind(source.instance_id.as_str())
        .bind(&source.endpoint)
        .bind(&source.label)
        .bind(format_timestamp(source.updated_at))
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn get_quota_source(
        &self,
        instance_id: &ProviderInstanceId,
    ) -> Result<Option<ProviderQuotaSource>, ProviderServiceError> {
        let row = sqlx::query("SELECT * FROM provider_quota_sources WHERE instance_id = ?1")
            .bind(instance_id.as_str())
            .fetch_optional(&self.pool)
            .await?;
        row.as_ref().map(quota_source_from_row).transpose()
    }

    pub async fn list_quota_sources(
        &self,
    ) -> Result<Vec<ProviderQuotaSource>, ProviderServiceError> {
        let rows = sqlx::query("SELECT * FROM provider_quota_sources ORDER BY instance_id ASC")
            .fetch_all(&self.pool)
            .await?;
        rows.iter().map(quota_source_from_row).collect()
    }

    pub async fn delete_quota_source(
        &self,
        instance_id: &ProviderInstanceId,
    ) -> Result<bool, ProviderServiceError> {
        let result = sqlx::query("DELETE FROM provider_quota_sources WHERE instance_id = ?1")
            .bind(instance_id.as_str())
            .execute(&self.pool)
            .await?;
        Ok(result.rows_affected() > 0)
    }

    // ---- standardized usage sources (M007) ------------------------------

    pub async fn upsert_usage_source(
        &self,
        source: &crate::usage_source::UsageSource,
    ) -> Result<(), ProviderServiceError> {
        sqlx::query(
            "INSERT INTO provider_usage_sources \
             (instance_id, quota_mode, refresh_policy, snapshot_json, checked_at, updated_at) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6) \
             ON CONFLICT(instance_id) DO UPDATE SET \
               quota_mode = excluded.quota_mode, \
               refresh_policy = excluded.refresh_policy, \
               snapshot_json = excluded.snapshot_json, \
               checked_at = excluded.checked_at, \
               updated_at = excluded.updated_at",
        )
        .bind(source.instance_id.as_str())
        .bind(enum_wire(&source.quota_mode)?)
        .bind(enum_wire(&source.refresh_policy)?)
        .bind(serde_json::to_string(source)?)
        .bind(source.checked_at.map(format_timestamp))
        .bind(format_timestamp(Utc::now()))
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn get_usage_source(
        &self,
        instance_id: &ProviderInstanceId,
    ) -> Result<Option<crate::usage_source::UsageSource>, ProviderServiceError> {
        let row =
            sqlx::query("SELECT snapshot_json FROM provider_usage_sources WHERE instance_id = ?1")
                .bind(instance_id.as_str())
                .fetch_optional(&self.pool)
                .await?;
        row.as_ref().map(usage_source_from_row).transpose()
    }

    pub async fn list_usage_sources(
        &self,
    ) -> Result<Vec<crate::usage_source::UsageSource>, ProviderServiceError> {
        let rows = sqlx::query(
            "SELECT snapshot_json FROM provider_usage_sources ORDER BY instance_id ASC",
        )
        .fetch_all(&self.pool)
        .await?;
        rows.iter().map(usage_source_from_row).collect()
    }

    // ---- control-plane settings (M004) ----------------------------------

    /// Reads one persisted setting, or `None` when it was never written.
    pub async fn get_setting(&self, key: &str) -> Result<Option<String>, ProviderServiceError> {
        let row = sqlx::query("SELECT value FROM control_plane_settings WHERE key = ?1")
            .bind(key)
            .fetch_optional(&self.pool)
            .await?;
        row.map(|row| row.try_get::<String, _>("value"))
            .transpose()
            .map_err(ProviderServiceError::from)
    }

    /// Upserts one setting, stamping `updated_at` with the current time.
    pub async fn put_setting(&self, key: &str, value: &str) -> Result<(), ProviderServiceError> {
        sqlx::query(
            "INSERT INTO control_plane_settings (key, value, updated_at) VALUES (?1, ?2, ?3) \
             ON CONFLICT(key) DO UPDATE SET value = excluded.value, \
               updated_at = excluded.updated_at",
        )
        .bind(key)
        .bind(value)
        .bind(format_timestamp(Utc::now()))
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Removes one setting, returning whether a row was actually deleted.
    pub async fn delete_setting(&self, key: &str) -> Result<bool, ProviderServiceError> {
        let result = sqlx::query("DELETE FROM control_plane_settings WHERE key = ?1")
            .bind(key)
            .execute(&self.pool)
            .await?;
        Ok(result.rows_affected() > 0)
    }

    // ---- per-driver default instances (M008) ----------------------------

    pub async fn get_driver_default_instance(
        &self,
        driver: &DriverKind,
    ) -> Result<Option<ProviderInstanceId>, ProviderServiceError> {
        let raw: Option<String> = sqlx::query_scalar(
            "SELECT instance_id FROM provider_driver_defaults WHERE driver_kind = ?1",
        )
        .bind(driver.as_str())
        .fetch_optional(&self.pool)
        .await?;
        raw.map(|value| ProviderInstanceId::parse(value).map_err(Into::into))
            .transpose()
    }

    pub async fn list_driver_default_instances(
        &self,
    ) -> Result<HashMap<DriverKind, ProviderInstanceId>, ProviderServiceError> {
        let rows = sqlx::query("SELECT driver_kind, instance_id FROM provider_driver_defaults")
            .fetch_all(&self.pool)
            .await?;
        let mut defaults = HashMap::with_capacity(rows.len());
        for row in rows {
            let driver = DriverKind::parse(row.try_get::<String, _>("driver_kind")?)?;
            let instance_id = ProviderInstanceId::parse(row.try_get::<String, _>("instance_id")?)?;
            defaults.insert(driver, instance_id);
        }
        Ok(defaults)
    }

    pub async fn set_driver_default_instance(
        &self,
        driver: &DriverKind,
        instance_id: &ProviderInstanceId,
    ) -> Result<(), ProviderServiceError> {
        sqlx::query(
            "INSERT INTO provider_driver_defaults (driver_kind, instance_id, updated_at) \
             VALUES (?1, ?2, ?3) \
             ON CONFLICT(driver_kind) DO UPDATE SET \
               instance_id = excluded.instance_id, \
               updated_at = excluded.updated_at",
        )
        .bind(driver.as_str())
        .bind(instance_id.as_str())
        .bind(format_timestamp(Utc::now()))
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn delete_driver_default_instance(
        &self,
        driver: &DriverKind,
    ) -> Result<bool, ProviderServiceError> {
        let result = sqlx::query("DELETE FROM provider_driver_defaults WHERE driver_kind = ?1")
            .bind(driver.as_str())
            .execute(&self.pool)
            .await?;
        Ok(result.rows_affected() > 0)
    }
}

fn runtime_from_row(
    row: &sqlx::sqlite::SqliteRow,
) -> Result<ProviderRuntimeRecord, ProviderServiceError> {
    let driver = DriverKind::parse(row.try_get::<String, _>("driver_kind")?)?;
    let source = RuntimeSource::parse(&row.try_get::<String, _>("source")?)
        .ok_or_else(|| ProviderServiceError::invalid("unknown runtime source"))?;
    let form = match row.try_get::<Option<String>, _>("runtime_form")? {
        Some(raw) => Some(
            RuntimeForm::parse(&raw)
                .ok_or_else(|| ProviderServiceError::invalid("unknown runtime form"))?,
        ),
        None => None,
    };
    Ok(ProviderRuntimeRecord {
        driver,
        source,
        form,
        binary_path: row.try_get("binary_path")?,
        managed_dir: row.try_get("managed_dir")?,
        version: row.try_get("version")?,
        launch_args: serde_json::from_str(&row.try_get::<String, _>("launch_args_json")?)?,
        env: serde_json::from_str(&row.try_get::<String, _>("env_json")?)?,
        updated_at: parse_timestamp(&row.try_get::<String, _>("updated_at")?)?,
    })
}

fn instance_from_row(
    row: &sqlx::sqlite::SqliteRow,
) -> Result<ProviderInstanceRecord, ProviderServiceError> {
    let instance_id = ProviderInstanceId::parse(row.try_get::<String, _>("instance_id")?)?;
    let driver = DriverKind::parse(row.try_get::<String, _>("driver_kind")?)?;
    let raw_layout = row.try_get::<String, _>("storage_layout")?;
    let storage_layout = StorageLayout::parse(&raw_layout).ok_or_else(|| {
        ProviderServiceError::invalid(format!("unknown storage_layout '{raw_layout}'"))
    })?;
    let launch_args: Vec<String> =
        serde_json::from_str(&row.try_get::<String, _>("launch_args_json")?)?;
    let env_overrides: Vec<ProviderEnvVar> =
        serde_json::from_str(&row.try_get::<String, _>("env_overrides_json")?)?;
    let driver_config = row
        .try_get::<Option<String>, _>("driver_config_json")?
        .map(|raw| serde_json::from_str(&raw))
        .transpose()?;

    let config = ProviderInstanceConfig {
        instance_id,
        driver,
        display_name: row.try_get("display_name")?,
        enabled: row.try_get::<i64, _>("enabled")? != 0,
        storage_layout,
        auth_method: row.try_get("auth_method")?,
        account_identifier: row.try_get("account_identifier")?,
        isolated_dir: parse_portable(row.try_get("isolated_dir")?)?,
        shared_home_dir: parse_portable(row.try_get("shared_home_dir")?)?,
        binary_override_path: parse_portable(row.try_get("binary_override_path")?)?,
        launch_args,
        env_overrides,
        default_model: row.try_get("default_model")?,
        credential_ref: row.try_get("credential_ref")?,
        accent_color: row.try_get("accent_color")?,
        driver_config,
        role_notes: row.try_get("role_notes")?,
        gateway_template_id: row.try_get("gateway_template_id")?,
        import_source: row.try_get("import_source")?,
        region: row.try_get("region")?,
        plan_label: row.try_get("plan_label")?,
        plan_label_source: row.try_get("plan_label_source")?,
    };
    Ok(ProviderInstanceRecord {
        config,
        created_at: parse_timestamp(&row.try_get::<String, _>("created_at")?)?,
        updated_at: parse_timestamp(&row.try_get::<String, _>("updated_at")?)?,
    })
}

fn status_from_row(
    row: &sqlx::sqlite::SqliteRow,
) -> Result<ProviderStatusSnapshot, ProviderServiceError> {
    Ok(serde_json::from_str(
        &row.try_get::<String, _>("snapshot_json")?,
    )?)
}

fn quota_source_from_row(
    row: &sqlx::sqlite::SqliteRow,
) -> Result<ProviderQuotaSource, ProviderServiceError> {
    Ok(ProviderQuotaSource {
        instance_id: ProviderInstanceId::parse(row.try_get::<String, _>("instance_id")?)?,
        endpoint: row.try_get("endpoint")?,
        label: row.try_get("label")?,
        updated_at: parse_timestamp(&row.try_get::<String, _>("updated_at")?)?,
    })
}

fn usage_source_from_row(
    row: &sqlx::sqlite::SqliteRow,
) -> Result<crate::usage_source::UsageSource, ProviderServiceError> {
    Ok(serde_json::from_str(
        &row.try_get::<String, _>("snapshot_json")?,
    )?)
}

fn portable_opt(value: &Option<PortablePath>) -> Option<String> {
    value.as_ref().map(|path| path.as_str().to_string())
}

fn parse_portable(raw: Option<String>) -> Result<Option<PortablePath>, ProviderServiceError> {
    raw.map(PortablePath::parse).transpose().map_err(Into::into)
}

fn storage_layout_str(layout: StorageLayout) -> &'static str {
    layout.as_str()
}

fn format_timestamp(value: DateTime<Utc>) -> String {
    value.to_rfc3339_opts(SecondsFormat::Millis, true)
}

fn parse_timestamp(raw: &str) -> Result<DateTime<Utc>, ProviderServiceError> {
    DateTime::parse_from_rfc3339(raw)
        .map(|value| value.with_timezone(&Utc))
        .map_err(|error| {
            ProviderServiceError::invalid(format!("invalid timestamp '{raw}': {error}"))
        })
}

fn enum_wire<T: serde::Serialize>(value: &T) -> Result<String, ProviderServiceError> {
    match serde_json::to_value(value)? {
        serde_json::Value::String(text) => Ok(text),
        other => Ok(other.to_string()),
    }
}

fn is_unique_violation(error: &sqlx::Error) -> bool {
    error
        .as_database_error()
        .is_some_and(|db_error| db_error.is_unique_violation())
}

#[cfg(test)]
#[path = "repository_tests.rs"]
mod tests;

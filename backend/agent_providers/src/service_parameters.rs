//! Patch-style write surface for the runtime detail panel.
//!
//! The detail panel holds only the subset of [`ProviderInstanceConfig`] it renders.
//! Handing that subset back to [`ProviderService::update_instance`] would replace
//! the whole row and silently null out `isolated_dir` / `account_identifier` /
//! `credential_ref` / `storage_layout`. Every writer here therefore performs an
//! explicit read-modify-write of *only* the fields the user touched.

use std::path::Path;

use agent_contracts::{
    is_valid_env_var_name, DriverKind, InstanceModelPreferences, ModelPreference, PortablePath,
    ProviderEnvVar, ProviderInstanceConfig, ProviderInstanceId, CLAUDE_AUTO_COMPACT_MAX_TOKENS,
    CLAUDE_AUTO_COMPACT_MIN_TOKENS, DISTRIBUTION_PREFERENCE_VALUES,
};
use chrono::Utc;

use crate::{
    domain::ProviderInstanceRecord, env_secrets, error::ProviderServiceError,
    service::ProviderService,
};

/// Fields the "运行参数" block writes. Anything left as `None` is preserved.
#[derive(Clone, Debug, Default)]
pub struct RuntimeParamsPatch {
    /// `Some(path)` sets the override, `None` clears it back to auto-detection.
    pub binary_override_path: Option<PortablePath>,
    /// Replaces the full extra-argument vector.
    pub launch_args: Vec<String>,
    /// `Some(slug)` pins a default model, `None` clears it.
    pub default_model: Option<String>,
    /// Shallow merge into `driver_config`; a JSON `null` value removes the key.
    pub driver_config_merge: Option<serde_json::Value>,
}

/// Result of a runtime-params write.
#[derive(Clone, Debug)]
pub struct RuntimeParamsOutcome {
    pub record: ProviderInstanceRecord,
    /// `true` when no override is set, or the resolved override path exists.
    /// A missing path is still persisted so the user can prepare it later.
    pub binary_override_path_exists: bool,
}

/// One environment-variable row submitted by the UI.
#[derive(Clone, Debug, Default)]
pub struct EnvVarInput {
    pub name: String,
    pub value: String,
    pub sensitive: bool,
}

impl ProviderService {
    /// Applies a runtime-parameter patch to an instance without touching identity,
    /// storage layout or credentials.
    pub async fn set_instance_runtime_params(
        &self,
        instance_id: &ProviderInstanceId,
        patch: RuntimeParamsPatch,
    ) -> Result<RuntimeParamsOutcome, ProviderServiceError> {
        let existing = self
            .repository
            .get_instance(instance_id)
            .await?
            .ok_or_else(|| ProviderServiceError::NotFound {
                entity: "provider instance",
                id: instance_id.to_string(),
            })?;
        let previous_fp = self.instance_config_fingerprint(&existing.config);
        let mut config = existing.config.clone();
        config.binary_override_path = patch.binary_override_path;
        config.launch_args = patch.launch_args;
        config.default_model = patch.default_model;
        if let Some(merge) = patch.driver_config_merge {
            config.driver_config = merge_driver_config(config.driver_config, &merge)?;
        }
        validate_driver_config(&config.driver, config.driver_config.as_ref())?;
        let record = self
            .update_instance_internal_preserving(config, &existing)
            .await?;
        let next_fp = self.instance_config_fingerprint(&record.config);
        let _ = self
            .invalidate_status_if_config_changed(instance_id, &previous_fp, &next_fp)
            .await;
        let exists = record
            .config
            .binary_override_path
            .as_ref()
            .map(|path| self.anchors.expand(path.as_str()))
            .map(|expanded| Path::new(&expanded).exists())
            .unwrap_or(true);
        Ok(RuntimeParamsOutcome {
            record,
            binary_override_path_exists: exists,
        })
    }

    /// Replaces the instance's environment overrides.
    ///
    /// Sensitive rows whose submitted value is empty keep the already-persisted
    /// secret, so re-saving an untouched form never destroys a stored value.
    pub async fn set_instance_env_vars(
        &self,
        instance_id: &ProviderInstanceId,
        inputs: Vec<EnvVarInput>,
    ) -> Result<ProviderInstanceRecord, ProviderServiceError> {
        let existing = self
            .repository
            .get_instance(instance_id)
            .await?
            .ok_or_else(|| ProviderServiceError::NotFound {
                entity: "provider instance",
                id: instance_id.to_string(),
            })?;
        let previous_fp = self.instance_config_fingerprint(&existing.config);
        let mut secrets =
            env_secrets::decode(self.credentials.read_env_secrets(instance_id)?.as_deref());
        let mut overrides: Vec<ProviderEnvVar> = Vec::with_capacity(inputs.len());
        let mut seen = std::collections::HashSet::new();

        for input in inputs {
            let name = input.name.trim();
            if name.is_empty() {
                continue;
            }
            validate_env_identifier(name)?;
            if !seen.insert(name.to_string()) {
                continue;
            }
            if input.sensitive {
                if !input.value.trim().is_empty() {
                    secrets.insert(name.to_string(), input.value.clone());
                }
                if secrets.get(name).is_none_or(String::is_empty) {
                    secrets.remove(name);
                }
                overrides.push(ProviderEnvVar {
                    name: name.to_string(),
                    value: String::new(),
                    sensitive: true,
                    secret_ref: Some(name.to_string()),
                });
            } else {
                secrets.remove(name);
                overrides.push(ProviderEnvVar {
                    name: name.to_string(),
                    value: input.value.clone(),
                    sensitive: false,
                    secret_ref: None,
                });
            }
        }

        // Drop secrets for names no longer declared as sensitive.
        secrets.retain(|key, _| {
            overrides
                .iter()
                .any(|v| v.secret_ref.as_deref() == Some(key))
        });
        if secrets.is_empty() {
            self.credentials.delete_env_secrets(instance_id)?;
        } else {
            self.credentials
                .write_env_secrets(instance_id, &env_secrets::encode(&secrets))?;
        }

        let mut config = existing.config.clone();
        config.env_overrides = overrides;
        let record = self
            .update_instance_internal_preserving(config, &existing)
            .await?;
        let next_fp = self.instance_config_fingerprint(&record.config);
        let _ = self
            .invalidate_status_if_config_changed(instance_id, &previous_fp, &next_fp)
            .await;
        Ok(record)
    }

    /// Reads the persisted model preferences for an instance (empty by default).
    pub async fn model_preferences(
        &self,
        instance_id: &ProviderInstanceId,
    ) -> Result<InstanceModelPreferences, ProviderServiceError> {
        self.repository.get_model_preferences(instance_id).await
    }

    /// Replaces the instance's model preference list.
    pub async fn set_model_preferences(
        &self,
        instance_id: &ProviderInstanceId,
        preferences: InstanceModelPreferences,
    ) -> Result<InstanceModelPreferences, ProviderServiceError> {
        self.repository
            .get_instance(instance_id)
            .await?
            .ok_or_else(|| ProviderServiceError::NotFound {
                entity: "provider instance",
                id: instance_id.to_string(),
            })?;
        let normalized = normalize_preferences(preferences);
        self.repository
            .upsert_model_preferences(instance_id, &normalized)
            .await?;
        Ok(normalized)
    }

    /// Reads only the names of the instance's stored sensitive env values.
    pub fn sensitive_env_names(
        &self,
        instance_id: &ProviderInstanceId,
    ) -> Result<std::collections::BTreeSet<String>, ProviderServiceError> {
        let secrets =
            env_secrets::decode(self.credentials.read_env_secrets(instance_id)?.as_deref());
        Ok(secrets.into_keys().collect())
    }

    /// Applies the sensitive env blob into an ephemeral (never persisted) config.
    ///
    /// This is the single seam the engine receives: `agent_engine` has no access
    /// to the credential store, so decryption has to happen here.
    pub(crate) fn inject_sensitive_env(
        &self,
        config: &mut ProviderInstanceConfig,
    ) -> Result<(), ProviderServiceError> {
        if !config.env_overrides.iter().any(|v| v.sensitive) {
            return Ok(());
        }
        let secrets = env_secrets::decode(
            self.credentials
                .read_env_secrets(&config.instance_id)?
                .as_deref(),
        );
        for variable in &mut config.env_overrides {
            if !variable.sensitive || !variable.value.is_empty() {
                continue;
            }
            let key = variable
                .secret_ref
                .as_deref()
                .unwrap_or(variable.name.as_str());
            if let Some(value) = secrets.get(key) {
                variable.value = value.clone();
            }
        }
        Ok(())
    }

    async fn update_instance_internal_preserving(
        &self,
        config: ProviderInstanceConfig,
        existing: &ProviderInstanceRecord,
    ) -> Result<ProviderInstanceRecord, ProviderServiceError> {
        config.validate()?;
        let record = ProviderInstanceRecord {
            config,
            created_at: existing.created_at,
            updated_at: Utc::now(),
        };
        match self.repository.update_instance(&record).await {
            Ok(true) => Ok(record),
            Ok(false) => Err(ProviderServiceError::NotFound {
                entity: "provider instance",
                id: record.config.instance_id.to_string(),
            }),
            Err(error) => Err(error),
        }
    }
}

/// Shallow merge: `null` removes a key, everything else replaces it.
fn merge_driver_config(
    current: Option<serde_json::Value>,
    patch: &serde_json::Value,
) -> Result<Option<serde_json::Value>, ProviderServiceError> {
    let Some(patch) = patch.as_object() else {
        return Err(ProviderServiceError::invalid(
            "driver_config patch must be a JSON object",
        ));
    };
    let mut merged = match current {
        Some(serde_json::Value::Object(map)) => map,
        Some(_) => {
            return Err(ProviderServiceError::invalid(
                "existing driver_config is not a JSON object",
            ))
        }
        None => serde_json::Map::new(),
    };
    for (key, value) in patch {
        if value.is_null() {
            merged.remove(key);
        } else {
            merged.insert(key.clone(), value.clone());
        }
    }
    if merged.is_empty() {
        Ok(None)
    } else {
        Ok(Some(serde_json::Value::Object(merged)))
    }
}

fn validate_env_identifier(name: &str) -> Result<(), ProviderServiceError> {
    if is_valid_env_var_name(name) {
        Ok(())
    } else {
        Err(ProviderServiceError::invalid(format!(
            "环境变量名 '{name}' 不是合法标识符（允许 [A-Za-z_][A-Za-z0-9_]*）"
        )))
    }
}

fn normalize_preferences(preferences: InstanceModelPreferences) -> InstanceModelPreferences {
    InstanceModelPreferences {
        models: preferences
            .normalized()
            .models
            .into_iter()
            .map(|entry| ModelPreference {
                slug: entry.slug.trim().to_string(),
                favorite: entry.favorite,
                hidden: entry.hidden,
            })
            .collect(),
    }
}

/// Driver-specific `driver_config` validation.
///
/// Naming convention (do not unify — it mirrors three existing parsers):
/// * generic ACP: `camelCase` (`distributionPreference`, `authMethod`), strict
///   `deny_unknown_fields` in `agent_engine::drivers::generic_acp::config`;
/// * Claude: `camelCase` (`autoCompactAfter`, `compactIdleThreads`), tolerant;
/// * Antigravity: hand-written `snake_case` (`gcp_project`, `gcp_location`).
pub fn validate_driver_config(
    driver: &DriverKind,
    config: Option<&serde_json::Value>,
) -> Result<(), ProviderServiceError> {
    let Some(config) = config else {
        return Ok(());
    };
    match driver {
        DriverKind::GenericAcp | DriverKind::Custom(_) => {
            if let Some(pref) = config.get("distributionPreference") {
                let value = pref.as_str().unwrap_or_default();
                if !DISTRIBUTION_PREFERENCE_VALUES.contains(&value) {
                    return Err(ProviderServiceError::invalid(
                        "分布偏好只能是 auto / binary / npx / uvx",
                    ));
                }
            }
            if let Some(agent) = config.get("agent") {
                let agent = agent.as_str().unwrap_or_default();
                if agent.trim().is_empty() || agent.contains('\0') {
                    return Err(ProviderServiceError::invalid("注册表 agent ID 不能为空"));
                }
            }
        }
        DriverKind::Claude => {
            if let Some(threshold) = config.get("autoCompactAfter") {
                let Some(tokens) = threshold.as_u64() else {
                    return Err(ProviderServiceError::invalid("自动压缩阈值必须是整数"));
                };
                if !(CLAUDE_AUTO_COMPACT_MIN_TOKENS..=CLAUDE_AUTO_COMPACT_MAX_TOKENS)
                    .contains(&tokens)
                {
                    return Err(ProviderServiceError::invalid(format!(
                        "自动压缩阈值必须在 {CLAUDE_AUTO_COMPACT_MIN_TOKENS} 到 {CLAUDE_AUTO_COMPACT_MAX_TOKENS} 之间"
                    )));
                }
            }
            if let Some(strategy) = config.get("compactIdleThreads") {
                let value = strategy.as_str().unwrap_or_default();
                if !matches!(value, "off" | "auto" | "aggressive") {
                    return Err(ProviderServiceError::invalid(
                        "空闲会话压缩策略只能是 off / auto / aggressive",
                    ));
                }
            }
        }
        DriverKind::Antigravity => {
            for key in ["gcp_project", "gcp_location"] {
                if let Some(value) = config.get(key) {
                    if value.as_str().is_none() {
                        return Err(ProviderServiceError::invalid(format!(
                            "driver_config.{key} 必须是字符串"
                        )));
                    }
                }
            }
        }
        DriverKind::DirectHttp => {
            let Some(obj) = config.as_object() else {
                return Err(ProviderServiceError::invalid(
                    "Direct HTTP driver_config 必须是 JSON 对象",
                ));
            };
            for (key, value) in obj {
                match key.as_str() {
                    "baseUrl" => {
                        let raw = value.as_str().unwrap_or_default().trim();
                        if raw.is_empty()
                            || (!raw.starts_with("http://") && !raw.starts_with("https://"))
                        {
                            return Err(ProviderServiceError::invalid(
                                "driver_config.baseUrl 必须是合法的 http:// 或 https:// 地址",
                            ));
                        }
                    }
                    "wireApi" => {
                        let raw = value.as_str().unwrap_or_default();
                        if !matches!(raw, "openai_chat" | "openai_responses") {
                            return Err(ProviderServiceError::invalid(
                                "driver_config.wireApi 只能是 openai_chat 或 openai_responses",
                            ));
                        }
                    }
                    "timeoutMs" => {
                        if value.as_u64().is_none_or(|ms| ms == 0) {
                            return Err(ProviderServiceError::invalid(
                                "driver_config.timeoutMs 必须是正整数",
                            ));
                        }
                    }
                    other => {
                        return Err(ProviderServiceError::invalid(format!(
                            "Direct HTTP driver_config 不支持字段 '{other}'"
                        )));
                    }
                }
            }
        }
        _ => {}
    }
    Ok(())
}

#[cfg(test)]
#[path = "service_parameters_tests.rs"]
mod tests;

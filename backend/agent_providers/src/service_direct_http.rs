//! Direct HTTP API (`DriverKind::DirectHttp`) instance creation helper.
//!
//! API keys **never** enter `control_plane.sqlite`: they are stored inside the instance's
//! `0600` `<instance>.env.json` blob via `ProviderCredentialStore::write_env_secrets` and
//! referenced solely by `secret_ref: Some("OPENAI_API_KEY")`.

use std::collections::BTreeMap;

use agent_contracts::{
    DriverKind, InferenceWireApi, ProviderEnvVar, ProviderInstanceConfig, ProviderInstanceId,
    StorageLayout,
};
use serde_json::json;

use crate::{
    domain::ProviderInstanceRecord, env_secrets, error::ProviderServiceError,
    service_parameters::validate_driver_config,
};

use super::ProviderService;

const DEFAULT_OPENAI_BASE_URL: &str = "https://api.openai.com/v1";
const OPENAI_API_KEY_ENV: &str = "OPENAI_API_KEY";

/// Input payload for creating one OpenAI-family Direct HTTP API instance.
#[derive(Clone, Debug)]
pub struct DirectHttpInstanceRequest {
    pub instance_id: ProviderInstanceId,
    pub display_name: Option<String>,
    pub base_url: Option<String>,
    pub wire_api: InferenceWireApi,
    pub api_key: Option<String>,
    pub default_model: Option<String>,
}

fn host_label(base_url: &str) -> Option<String> {
    let without_scheme = base_url
        .split_once("://")
        .map(|(_, rest)| rest)
        .unwrap_or(base_url);
    let authority = without_scheme.split('/').next().unwrap_or_default().trim();
    (!authority.is_empty()).then(|| authority.to_string())
}

impl ProviderService {
    /// Creates one first-class OpenAI-family Direct HTTP API account instance.
    pub async fn create_direct_http_instance(
        &self,
        request: DirectHttpInstanceRequest,
    ) -> Result<ProviderInstanceRecord, ProviderServiceError> {
        let base_url = request
            .base_url
            .as_deref()
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .unwrap_or(DEFAULT_OPENAI_BASE_URL)
            .trim_end_matches('/')
            .to_string();

        let driver_config = json!({
            "baseUrl": base_url,
            "wireApi": request.wire_api.as_str(),
        });
        validate_driver_config(&DriverKind::DirectHttp, Some(&driver_config))?;

        let api_key = request
            .api_key
            .as_deref()
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .map(str::to_string);
        let has_key = api_key.is_some();

        let mut config =
            ProviderInstanceConfig::new(request.instance_id.clone(), DriverKind::DirectHttp);
        config.storage_layout = StorageLayout::AuthOverlay;
        config.display_name = request
            .display_name
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty());
        config.auth_method = Some(if has_key { "api_key" } else { "none" }.to_string());
        config.account_identifier = host_label(&base_url);
        config.driver_config = Some(driver_config);
        config.default_model = request
            .default_model
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty());

        let previous_env_blob = self.credentials.read_env_secrets(&config.instance_id)?;
        if let Some(secret) = api_key {
            let mut map = BTreeMap::new();
            map.insert(OPENAI_API_KEY_ENV.to_string(), secret);
            let encoded = env_secrets::encode(&map);
            self.credentials
                .write_env_secrets(&config.instance_id, &encoded)?;
            config.env_overrides.push(ProviderEnvVar {
                name: OPENAI_API_KEY_ENV.to_string(),
                value: String::new(),
                sensitive: true,
                secret_ref: Some(OPENAI_API_KEY_ENV.to_string()),
            });
        }

        match self.create_instance(config, None).await {
            Ok(record) => Ok(record),
            Err(error) => {
                if has_key {
                    match previous_env_blob {
                        Some(prev) => {
                            let _ = self
                                .credentials
                                .write_env_secrets(&request.instance_id, &prev);
                        }
                        None => {
                            let _ = self.credentials.delete_env_secrets(&request.instance_id);
                        }
                    }
                }
                Err(error)
            }
        }
    }
}

#[cfg(test)]
#[path = "service_direct_http_tests.rs"]
mod tests;

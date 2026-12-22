//! Deterministic SHA-256 fingerprint over connection-critical instance configuration.
//!
//! Pure display or routing metadata (`display_name`, `accent_color`, `role_notes`, `plan_label`,
//! `plan_label_source`, `default_model`, `enabled`, `account_identifier`, `import_source`) is
//! intentionally excluded so renaming an account or changing its preferred default model never
//! invalidates a confirmed probe snapshot.

use std::collections::BTreeMap;

use agent_contracts::ProviderInstanceConfig;
use serde::Serialize;
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};

use crate::env_secrets;

const FINGERPRINT_VERSION_PREFIX: &str = "v1:";

#[derive(Serialize)]
struct FingerprintInput<'a> {
    driver: &'a str,
    storage_layout: &'a str,
    auth_method: Option<&'a str>,
    isolated_dir: Option<&'a str>,
    shared_home_dir: Option<&'a str>,
    binary_override_path: Option<&'a str>,
    launch_args: &'a [String],
    env_overrides: Vec<EnvEntry<'a>>,
    env_secrets: BTreeMap<String, String>,
    credential_ref: Option<&'a str>,
    credential_sha256: Option<String>,
    driver_config: Option<Value>,
    gateway_template_id: Option<&'a str>,
    region: Option<&'a str>,
}

#[derive(Serialize)]
struct EnvEntry<'a> {
    name: &'a str,
    value: &'a str,
    sensitive: bool,
    secret_ref: Option<&'a str>,
}

/// Computes a versioned SHA-256 fingerprint (`"v1:<hex>"`) covering every field that affects
/// runtime connectivity, authentication, or model catalog discovery.
pub fn compute_config_fingerprint(
    config: &ProviderInstanceConfig,
    env_secrets_raw: Option<&[u8]>,
    credential_blob: Option<&[u8]>,
) -> String {
    let mut env_overrides: Vec<EnvEntry<'_>> = config
        .env_overrides
        .iter()
        .map(|entry| EnvEntry {
            name: entry.name.as_str(),
            value: entry.value.as_str(),
            sensitive: entry.sensitive,
            secret_ref: entry.secret_ref.as_deref(),
        })
        .collect();
    env_overrides.sort_by(|left, right| {
        left.name
            .cmp(right.name)
            .then_with(|| left.secret_ref.cmp(&right.secret_ref))
            .then_with(|| left.sensitive.cmp(&right.sensitive))
            .then_with(|| left.value.cmp(right.value))
    });

    let secrets = env_secrets::decode(env_secrets_raw);
    let credential_sha256 = credential_blob.map(sha256_hex);
    let driver_config = config.driver_config.as_ref().map(canonicalize_json);

    let payload = FingerprintInput {
        driver: config.driver.as_str(),
        storage_layout: config.storage_layout.as_str(),
        auth_method: config.auth_method.as_deref(),
        isolated_dir: config.isolated_dir.as_ref().map(|path| path.as_str()),
        shared_home_dir: config.shared_home_dir.as_ref().map(|path| path.as_str()),
        binary_override_path: config
            .binary_override_path
            .as_ref()
            .map(|path| path.as_str()),
        launch_args: &config.launch_args,
        env_overrides,
        env_secrets: secrets,
        credential_ref: config.credential_ref.as_deref(),
        credential_sha256,
        driver_config,
        gateway_template_id: config.gateway_template_id.as_deref(),
        region: config.region.as_deref(),
    };

    let bytes = serde_json::to_vec(&payload).unwrap_or_default();
    format!("{FINGERPRINT_VERSION_PREFIX}{}", sha256_hex(&bytes))
}

fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(digest.len() * 2);
    for byte in digest {
        use std::fmt::Write;
        let _ = write!(&mut out, "{byte:02x}");
    }
    out
}

fn canonicalize_json(value: &Value) -> Value {
    match value {
        Value::Object(map) => {
            let mut entries: Vec<(&String, &Value)> = map.iter().collect();
            entries.sort_by_key(|(left, _)| *left);
            let mut sorted = Map::with_capacity(entries.len());
            for (key, item) in entries {
                sorted.insert(key.clone(), canonicalize_json(item));
            }
            Value::Object(sorted)
        }
        Value::Array(items) => Value::Array(items.iter().map(canonicalize_json).collect()),
        other => other.clone(),
    }
}

#[cfg(test)]
#[path = "config_fingerprint_tests.rs"]
mod tests;

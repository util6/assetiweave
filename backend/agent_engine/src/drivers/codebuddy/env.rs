//! CodeBuddy child-process environment policy.
//!
//! Three rules, in this order:
//!
//! 1. Every legacy **external token file-descriptor / token-file** variable is stripped. A
//!    managed instance authenticates from an in-memory token, never from a descriptor the host
//!    happens to hold open — a leaked descriptor would let one instance sign in as another.
//! 2. `CODEBUDDY_AUTH_TOKEN` is injected **from the instance's own decrypted override**, and only
//!    from there. A host value is never inherited.
//! 3. `CODEBUDDY_INTERNET_ENVIRONMENT=internal` is injected when the instance declares
//!    `region == "china"`, and **explicitly removed** otherwise, so a host export can never flip
//!    an international account onto the domestic endpoint.

use std::collections::BTreeMap;
use std::path::Path;

use agent_contracts::ProviderInstanceConfig;

use super::home::{CodeBuddyHomeLayout, CodeBuddyHomeMode};

/// In-memory token variable the child authenticates with.
pub const AUTH_TOKEN_VAR: &str = "CODEBUDDY_AUTH_TOKEN";

/// Region switch selecting the domestic endpoint.
pub const INTERNET_ENVIRONMENT_VAR: &str = "CODEBUDDY_INTERNET_ENVIRONMENT";

/// Directory variable pointing at the thin overlay.
pub const CONFIG_DIR_VAR: &str = "CODEBUDDY_CONFIG_DIR";

/// Value [`INTERNET_ENVIRONMENT_VAR`] takes for a China-region instance.
pub const INTERNAL_ENDPOINT: &str = "internal";

/// Prefixes of legacy external token file-descriptor / token-file variables.
///
/// Stripping is prefix-based rather than an exact list: the vendor has shipped several spellings
/// over time and an unlisted one must not survive into the child.
pub const LEGACY_TOKEN_FILE_DESCRIPTOR_PREFIXES: [&str; 4] = [
    "CODEBUDDY_AUTH_TOKEN_",
    "CODEBUDDY_TOKEN_",
    "CODEBUDDY_CREDENTIAL_",
    "CODEBUDDY_AUTH_FILE_",
];

/// Endpoint region declared by an instance.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CodeBuddyRegion {
    /// Mainland China endpoint.
    China,
    /// International endpoint (the default when nothing is declared).
    International,
}

impl CodeBuddyRegion {
    /// Reads top-level `config.region` first, falling back to `driver_config.region`. Anything
    /// that is not `china` is international.
    pub fn from_config(config: &ProviderInstanceConfig) -> Self {
        let declared = config
            .region
            .as_deref()
            .or_else(|| {
                config
                    .driver_config
                    .as_ref()
                    .and_then(|value| value.get("region"))
                    .and_then(serde_json::Value::as_str)
            })
            .map(str::trim)
            .unwrap_or_default();
        if declared.eq_ignore_ascii_case("china") {
            Self::China
        } else {
            Self::International
        }
    }
}

/// True when `name` is a legacy external token descriptor / token-file variable.
pub fn is_legacy_token_file_descriptor_var(name: &str) -> bool {
    let upper = name.to_ascii_uppercase();
    LEGACY_TOKEN_FILE_DESCRIPTOR_PREFIXES
        .iter()
        .any(|prefix| upper.starts_with(prefix))
}

/// Returns the instance's own in-memory token, if it declared one.
///
/// The control plane decrypts the `0600` credential store into `env_overrides` before the engine
/// sees the instance, so this never touches disk.
pub fn instance_auth_token(config: &ProviderInstanceConfig) -> Option<&str> {
    config
        .env_overrides
        .iter()
        .find(|variable| variable.name.eq_ignore_ascii_case(AUTH_TOKEN_VAR))
        .map(|variable| variable.value.as_str())
        .filter(|value| !value.trim().is_empty())
}

/// Reads an imported token from the overlay's private `auth.json` when no in-memory env
/// override was provided. Symlinks and non-regular files are rejected.
fn overlay_auth_json_token(overlay_dir: &Path) -> Option<String> {
    let auth_path = overlay_dir.join("auth.json");
    let metadata = std::fs::symlink_metadata(&auth_path).ok()?;
    if metadata.file_type().is_symlink() || !metadata.is_file() {
        return None;
    }
    let bytes = std::fs::read(&auth_path).ok()?;
    let value = serde_json::from_slice::<serde_json::Value>(&bytes).ok()?;
    ["access_token", "accessToken", "api_key", "apiKey"]
        .iter()
        .find_map(|key| value.get(*key).and_then(serde_json::Value::as_str))
        .map(str::trim)
        .filter(|token| !token.is_empty())
        .map(str::to_string)
}

/// Applies the full CodeBuddy environment policy in place.
pub fn apply_codebuddy_environment(
    env: &mut BTreeMap<String, String>,
    config: &ProviderInstanceConfig,
    layout: &CodeBuddyHomeLayout,
) {
    if layout.mode == CodeBuddyHomeMode::Direct {
        // Native-primary slot keeps the host's own sign-in untouched; only apply explicit region
        // switching or explicit instance token overrides.
        if let Some(token) = instance_auth_token(config) {
            env.insert(AUTH_TOKEN_VAR.to_string(), token.to_string());
        }
        if CodeBuddyRegion::from_config(config) == CodeBuddyRegion::China {
            env.insert(
                INTERNET_ENVIRONMENT_VAR.to_string(),
                INTERNAL_ENDPOINT.to_string(),
            );
        }
        return;
    }

    // 1. Strip legacy external token descriptors and the host's own token copy.
    let stale: Vec<String> = env
        .keys()
        .filter(|name| {
            is_legacy_token_file_descriptor_var(name)
                || name.eq_ignore_ascii_case(AUTH_TOKEN_VAR)
                || name.eq_ignore_ascii_case(INTERNET_ENVIRONMENT_VAR)
        })
        .cloned()
        .collect();
    for name in stale {
        env.remove(&name);
    }

    // 2. Inject the instance's own token (in-memory env override first, then private auth.json).
    let token = instance_auth_token(config)
        .map(str::to_string)
        .or_else(|| overlay_auth_json_token(&layout.overlay_dir));
    if let Some(token) = token {
        env.insert(AUTH_TOKEN_VAR.to_string(), token);
    }

    // 3. Region switch: injected for China, explicitly absent otherwise.
    if CodeBuddyRegion::from_config(config) == CodeBuddyRegion::China {
        env.insert(
            INTERNET_ENVIRONMENT_VAR.to_string(),
            INTERNAL_ENDPOINT.to_string(),
        );
    }

    // 4. Thin overlay, never the machine's default sign-in directory.
    env.insert(
        CONFIG_DIR_VAR.to_string(),
        layout.process_config_dir().to_string_lossy().into_owned(),
    );
}

#[cfg(test)]
#[path = "env_tests.rs"]
mod tests;

//! API-key Claude accounts: synthesis of the instance's **environment overlay**.
//!
//! The external stores hold third-party relay accounts (anyrouter / Xiaomi MiMo / DeepSeek
//! style) that authenticate with an API key against an Anthropic-compatible endpoint — not
//! with an Anthropic OAuth grant. Claude Code has no native credential *file* for that shape:
//! `agent_engine`'s `claude_auth_hint` reads `ANTHROPIC_AUTH_TOKEN` / `ANTHROPIC_API_KEY` out
//! of the process environment and only falls back to `<CLAUDE_CONFIG_DIR>/.credentials.json`
//! for an OAuth sign-in.
//!
//! An API-key account therefore materializes into the instance's environment overlay — the
//! same `0600` `<instance>.env.json` blob plus `secret_ref` rows a hand-created Coding Plan
//! instance gets — and never into a `.credentials.json` that would claim a grant it lacks.
//!
//! The synthesis is deliberately **not** invented here: it is [`plan_instance`] on the
//! `anthropic-compatible` template, so an imported relay account and a hand-created gateway
//! instance can never diverge.

use agent_contracts::{DriverKind, ProviderEnvVar, ProviderInstanceConfig, ProviderInstanceId};
use serde_json::Value;

use crate::{
    error::ProviderServiceError,
    gateway_templates::{plan_instance, template, GatewayInstancePlan},
};

/// Template synthesized for a third-party Anthropic-compatible endpoint.
const RELAY_TEMPLATE_ID: &str = "anthropic-compatible";

/// Template synthesized when the upstream declares no endpoint at all.
const NATIVE_TEMPLATE_ID: &str = "native-api-key";

/// Model-routing variables an upstream provider profile may contribute.
///
/// Deliberately an allow-list: the profile is untrusted input and the instance environment is
/// handed to a child process verbatim, so an arbitrary upstream name must never be able to
/// rewrite `PATH`, `HOME` or the credentials this module owns. Auth and endpoint variables are
/// owned by the template synthesis and are absent from this list on purpose.
const PASSTHROUGH_ENV_NAMES: [&str; 5] = [
    "ANTHROPIC_MODEL",
    "ANTHROPIC_SMALL_FAST_MODEL",
    "ANTHROPIC_DEFAULT_HAIKU_MODEL",
    "ANTHROPIC_DEFAULT_SONNET_MODEL",
    "ANTHROPIC_DEFAULT_OPUS_MODEL",
];

/// One API-key Claude account rendered into the instance shape the driver consumes.
#[derive(Clone, Debug)]
pub(crate) struct ClaudeApiKeyPlan {
    /// Built-in template the synthesis ran on.
    pub template_id: &'static str,
    /// The concrete instance shape.
    pub plan: GatewayInstancePlan,
}

/// The API key an upstream Claude record carries.
///
/// Both the flat spelling and the nested `claude_credentials_raw` shape the real store writes
/// are accepted, in that order.
pub(super) fn api_key(secret: &Value) -> Option<&str> {
    let nested = secret.get("claude_credentials_raw");
    [
        secret.get("api_key"),
        secret.get("apiKey"),
        nested.and_then(|raw| raw.get("anthropicApiKey")),
        nested.and_then(|raw| raw.get("apiKey")),
    ]
    .into_iter()
    .flatten()
    .filter_map(Value::as_str)
    .map(str::trim)
    .find(|value| !value.is_empty())
}

/// The Anthropic-compatible endpoint an upstream Claude record routes to.
fn base_url(secret: &Value) -> Option<&str> {
    let nested = secret.get("claude_credentials_raw");
    [
        secret.get("api_base_url"),
        secret.get("apiBaseUrl"),
        secret.get("base_url"),
        secret.get("baseUrl"),
        nested.and_then(|raw| raw.get("apiProvider").and_then(|p| p.get("baseUrl"))),
    ]
    .into_iter()
    .flatten()
    .filter_map(Value::as_str)
    .map(str::trim)
    .find(|value| !value.is_empty())
}

/// The upstream profile's own model-routing environment.
fn extra_env(secret: &Value) -> Option<&serde_json::Map<String, Value>> {
    let nested = secret.get("claude_credentials_raw");
    [
        secret.get("api_extra_env"),
        nested.and_then(|raw| raw.get("apiProvider").and_then(|p| p.get("extraEnv"))),
    ]
    .into_iter()
    .flatten()
    .find_map(Value::as_object)
}

/// True when `raw` can be handed to a child process as `ANTHROPIC_BASE_URL`.
///
/// The real store has shipped a record whose `api_base_url` is two endpoints concatenated
/// without a separator. Handing that to Claude Code produces an instance that imports cleanly
/// and then fails every turn with an opaque HTTP error, so it is refused up front rather than
/// imported as a silent dead account.
fn usable_base_url(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.chars().any(char::is_whitespace) {
        return false;
    }
    let Some((scheme, rest)) = trimmed.split_once("://") else {
        return false;
    };
    if !matches!(scheme.to_ascii_lowercase().as_str(), "http" | "https") {
        return false;
    }
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    !host.is_empty() && !rest[host.len()..].contains("://")
}

/// Synthesizes the instance shape for an API-key Claude account.
///
/// `Ok(None)` means "this secret is not an API-key Claude account" — an OAuth record, or one
/// that carries no key at all — which leaves the existing `.credentials.json` path untouched.
pub(crate) fn plan(
    secret: &Value,
    instance_id: &ProviderInstanceId,
) -> Result<Option<ClaudeApiKeyPlan>, ProviderServiceError> {
    let Some(api_key) = api_key(secret) else {
        return Ok(None);
    };
    let base_url = base_url(secret);
    if let Some(url) = base_url {
        if !usable_base_url(url) {
            return Err(ProviderServiceError::invalid(format!(
                "cannot materialize a native credential for driver 'claude': the upstream \
                 endpoint '{url}' is not a usable Anthropic base URL"
            )));
        }
    }
    let template_id = if base_url.is_some() {
        RELAY_TEMPLATE_ID
    } else {
        NATIVE_TEMPLATE_ID
    };
    let template = template(template_id).ok_or_else(|| {
        ProviderServiceError::invalid(format!("unknown gateway template '{template_id}'"))
    })?;
    let mut plan = plan_instance(
        template,
        &DriverKind::Claude,
        instance_id,
        base_url,
        api_key,
        None,
    )?;
    append_passthrough_env(&mut plan, secret);
    Ok(Some(ClaudeApiKeyPlan { template_id, plan }))
}

/// Layers the upstream profile's own model-routing variables over the template synthesis.
///
/// A name the template already owns is never overwritten, and anything outside
/// [`PASSTHROUGH_ENV_NAMES`] is dropped rather than trusted.
fn append_passthrough_env(plan: &mut GatewayInstancePlan, secret: &Value) {
    let Some(extra) = extra_env(secret) else {
        return;
    };
    for (name, value) in extra {
        if !PASSTHROUGH_ENV_NAMES.contains(&name.as_str()) {
            continue;
        }
        let Some(value) = value.as_str().map(str::trim).filter(|v| !v.is_empty()) else {
            continue;
        };
        if plan
            .env_overrides
            .iter()
            .any(|row| row.name.as_str() == name.as_str())
        {
            continue;
        }
        plan.env_overrides.push(ProviderEnvVar {
            name: name.clone(),
            value: value.to_string(),
            sensitive: false,
            secret_ref: None,
        });
    }
}

/// Folds one synthesis into the configuration an imported instance is created with.
///
/// Only the non-secret half lands here: the API key itself stays in `plan.env_secrets`, which
/// the caller writes into the instance's `0600` `<instance>.env.json` blob. The sensitive row
/// carries an empty value plus a `secret_ref`, exactly as a hand-created gateway instance does.
pub(crate) fn apply(config: &mut ProviderInstanceConfig, synthesis: &ClaudeApiKeyPlan) {
    config.auth_method = Some("api_key".to_string());
    config.gateway_template_id = Some(synthesis.template_id.to_string());
    config.env_overrides = synthesis.plan.env_overrides.clone();
    config.launch_args = synthesis.plan.launch_args.clone();
    config.driver_config = if synthesis.plan.driver_config.is_null() {
        None
    } else {
        Some(synthesis.plan.driver_config.clone())
    };
}

#[cfg(test)]
#[path = "claude_api_key_tests.rs"]
mod tests;

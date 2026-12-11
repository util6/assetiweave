//! Built-in declarative registry of Coding Plan and compatible-gateway templates.
//!
//! A template is **data**, not code: it names the host engine(s) it can be mounted on, the
//! base URL, the recommended default models, the quota/balance protocol and the auth
//! environment variable. [`plan_instance`] turns one template plus one host into the concrete
//! instance shape — environment overrides, launch arguments, `driver_config` and the
//! instance-owned overlay files.
//!
//! Two rules are absolute:
//!
//! * an API key **never** enters `control_plane.sqlite`; it is written to the instance's
//!   `0600` `<instance>.env.json` blob and referenced by `secret_ref`;
//! * a host's **native global configuration is never modified** — a Codex gateway instance gets
//!   its own `[model_providers."custom:<instance_id>"]` block inside its `AuthOverlay`, never
//!   an edit to `~/.codex/config.toml`.

use std::collections::BTreeMap;

use agent_contracts::{DriverKind, ProviderEnvVar, ProviderInstanceId};
use serde_json::{json, Value};

use crate::error::ProviderServiceError;

/// Wire protocol a template's endpoint speaks.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GatewayWireApi {
    /// Anthropic Messages API (`/v1/messages`), consumable by Claude Code.
    AnthropicMessages,
    /// OpenAI Responses API, consumable by Codex.
    OpenAiResponses,
    /// The vendor's own native API-key authentication (no compatible endpoint).
    NativeApiKey,
}

impl GatewayWireApi {
    /// Stable machine-readable identifier.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::AnthropicMessages => "anthropic_messages",
            Self::OpenAiResponses => "openai_responses",
            Self::NativeApiKey => "native_api_key",
        }
    }
}

/// How a template's remaining quota or balance can be read.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum QuotaProtocol {
    /// No machine-readable quota endpoint; the UI shows the vendor's console link instead.
    None,
    /// A flat-rate subscription plan whose window resets on a schedule.
    PlanWindow,
    /// A prepaid balance queried through a vendor HTTP endpoint.
    HttpBalance,
}

impl QuotaProtocol {
    /// Stable machine-readable identifier.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::PlanWindow => "plan_window",
            Self::HttpBalance => "http_balance",
        }
    }
}

/// One declarative template.
#[derive(Clone, Copy, Debug)]
pub struct GatewayTemplate {
    pub id: &'static str,
    pub label: &'static str,
    pub description: &'static str,
    /// Engines this template can be mounted on.
    pub hosts: &'static [DriverKind],
    /// Default base URL; empty means the operator must supply one.
    pub base_url: &'static str,
    /// Advisory default model slugs. Model names move fast; the UI always allows an override.
    pub default_models: &'static [&'static str],
    pub quota_protocol: QuotaProtocol,
    pub wire_api: GatewayWireApi,
    /// Environment variable the key is injected as.
    pub auth_env_key: &'static str,
}

/// Every template this release ships.
///
/// The base URLs are the vendors' documented Anthropic-compatible endpoints; they are defaults,
/// never requirements — [`plan_instance`] takes an override.
pub const BUILTIN_TEMPLATES: &[GatewayTemplate] = &[
    GatewayTemplate {
        id: "zhipu-glm-coding-plan",
        label: "智谱 GLM Coding Plan",
        description: "智谱国内站 Anthropic 兼容端点，Coding Plan 需使用控制台里的专属 Key。",
        hosts: &[DriverKind::Claude],
        base_url: "https://open.bigmodel.cn/api/anthropic",
        default_models: &["glm-5.3", "glm-5.3-flash"],
        quota_protocol: QuotaProtocol::PlanWindow,
        wire_api: GatewayWireApi::AnthropicMessages,
        auth_env_key: "ANTHROPIC_AUTH_TOKEN",
    },
    GatewayTemplate {
        id: "aliyun-bailian-qwen-coding-plan",
        label: "阿里百炼 Qwen Coding Plan",
        description: "阿里云百炼编程套餐专用 Anthropic 兼容端点。",
        hosts: &[DriverKind::Claude],
        base_url: "https://coding.dashscope.aliyuncs.com/apps/anthropic",
        default_models: &["qwen3-max", "qwen3-coder-plus"],
        quota_protocol: QuotaProtocol::PlanWindow,
        wire_api: GatewayWireApi::AnthropicMessages,
        auth_env_key: "ANTHROPIC_AUTH_TOKEN",
    },
    GatewayTemplate {
        id: "kimi-for-coding",
        label: "Kimi For Coding",
        description: "月之暗面 Kimi 的 Anthropic 兼容端点，长上下文场景表现好。",
        hosts: &[DriverKind::Claude],
        base_url: "https://api.moonshot.cn/anthropic",
        default_models: &["kimi-k3.1-pro", "kimi-k3"],
        quota_protocol: QuotaProtocol::PlanWindow,
        wire_api: GatewayWireApi::AnthropicMessages,
        auth_env_key: "ANTHROPIC_AUTH_TOKEN",
    },
    GatewayTemplate {
        id: "minimax",
        label: "MiniMax",
        description: "MiniMax 官方 Anthropic 兼容端点。",
        hosts: &[DriverKind::Claude],
        base_url: "https://api.minimax.io/anthropic",
        default_models: &["MiniMax-M4"],
        quota_protocol: QuotaProtocol::PlanWindow,
        wire_api: GatewayWireApi::AnthropicMessages,
        auth_env_key: "ANTHROPIC_AUTH_TOKEN",
    },
    GatewayTemplate {
        id: "deepseek",
        label: "DeepSeek",
        description: "DeepSeek 官方 Anthropic 兼容端点。",
        hosts: &[DriverKind::Claude],
        base_url: "https://api.deepseek.com/anthropic",
        default_models: &["deepseek-v4-pro", "deepseek-v4-flash"],
        quota_protocol: QuotaProtocol::HttpBalance,
        wire_api: GatewayWireApi::AnthropicMessages,
        auth_env_key: "ANTHROPIC_AUTH_TOKEN",
    },
    GatewayTemplate {
        id: "openrouter",
        label: "OpenRouter",
        description: "OpenRouter 聚合端点，一把 Key 覆盖多家模型。",
        hosts: &[DriverKind::Claude, DriverKind::Codex],
        base_url: "https://openrouter.ai/api",
        default_models: &["anthropic/claude-sonnet-4.5", "openai/gpt-5"],
        quota_protocol: QuotaProtocol::HttpBalance,
        wire_api: GatewayWireApi::AnthropicMessages,
        auth_env_key: "ANTHROPIC_AUTH_TOKEN",
    },
    GatewayTemplate {
        id: "anthropic-compatible",
        label: "通用 Anthropic 兼容端点",
        description: "自填 Base URL 的 Anthropic Messages 兼容网关。",
        hosts: &[DriverKind::Claude],
        base_url: "",
        default_models: &[],
        quota_protocol: QuotaProtocol::None,
        wire_api: GatewayWireApi::AnthropicMessages,
        auth_env_key: "ANTHROPIC_AUTH_TOKEN",
    },
    GatewayTemplate {
        id: "openai-responses-compatible",
        label: "通用 OpenAI Responses 兼容端点",
        description: "自填 Base URL 的 OpenAI Responses 兼容网关，挂载到 Codex。",
        hosts: &[DriverKind::Codex],
        base_url: "",
        default_models: &[],
        quota_protocol: QuotaProtocol::None,
        wire_api: GatewayWireApi::OpenAiResponses,
        auth_env_key: "ASSETIWEAVE_GATEWAY_API_KEY",
    },
    GatewayTemplate {
        id: "native-api-key",
        label: "官方原生 API Key",
        description: "直连厂商官方 API，只注入 Key，不改写任何端点。",
        hosts: &[
            DriverKind::Claude,
            DriverKind::Codex,
            DriverKind::Antigravity,
        ],
        base_url: "",
        default_models: &[],
        quota_protocol: QuotaProtocol::HttpBalance,
        wire_api: GatewayWireApi::NativeApiKey,
        auth_env_key: "ANTHROPIC_API_KEY",
    },
];

/// Request timeout injected for a Claude Code gateway instance.
///
/// Third-party gateways routinely think for minutes; Claude Code's default would cut a long
/// reasoning turn off mid-flight.
pub const CLAUDE_GATEWAY_TIMEOUT_MS: &str = "600000";

/// Environment variable Codex reads the gateway key from.
pub const CODEX_GATEWAY_ENV_KEY: &str = "ASSETIWEAVE_GATEWAY_API_KEY";

/// Looks a template up by id.
pub fn template(id: &str) -> Option<&'static GatewayTemplate> {
    BUILTIN_TEMPLATES.iter().find(|template| template.id == id)
}

/// The concrete shape one template produces on one host.
#[derive(Clone, Debug, Default)]
pub struct GatewayInstancePlan {
    /// Environment overrides persisted on the instance (sensitive rows carry no value).
    pub env_overrides: Vec<ProviderEnvVar>,
    /// Plaintext secrets to write into the instance's `0600` `<instance>.env.json`.
    pub env_secrets: BTreeMap<String, String>,
    /// Extra launch arguments.
    pub launch_args: Vec<String>,
    /// `driver_config` payload.
    pub driver_config: Value,
    /// Instance-owned files to write inside the `AuthOverlay`, as `(file name, contents)`.
    pub overlay_files: Vec<(String, String)>,
    /// Base URL actually used.
    pub base_url: String,
}

/// Builds the instance plan for `template` on `host`.
///
/// `base_url_override` wins over the template default; a template with no default and no
/// override is an error rather than an instance that silently points at the wrong endpoint.
pub fn plan_instance(
    template: &GatewayTemplate,
    host: &DriverKind,
    instance_id: &ProviderInstanceId,
    base_url_override: Option<&str>,
    api_key: &str,
    native_config_toml: Option<&str>,
) -> Result<GatewayInstancePlan, ProviderServiceError> {
    if !template.hosts.contains(host) {
        return Err(ProviderServiceError::invalid(format!(
            "gateway template '{}' cannot be mounted on driver '{}'",
            template.id,
            host.as_str()
        )));
    }
    if api_key.trim().is_empty() {
        return Err(ProviderServiceError::invalid(
            "an API key is required to create a gateway instance",
        ));
    }

    let base_url = base_url_override
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or(template.base_url)
        .trim_end_matches('/')
        .to_string();
    if base_url.is_empty() && template.wire_api != GatewayWireApi::NativeApiKey {
        return Err(ProviderServiceError::invalid(format!(
            "gateway template '{}' needs a base URL",
            template.id
        )));
    }

    let mut plan = GatewayInstancePlan {
        base_url: base_url.clone(),
        ..GatewayInstancePlan::default()
    };

    match host {
        DriverKind::Claude => plan_claude(template, &base_url, api_key, &mut plan),
        DriverKind::Codex => plan_codex(
            template,
            instance_id,
            &base_url,
            api_key,
            native_config_toml,
            &mut plan,
        )?,
        _ => plan_native(template, host, api_key, &mut plan),
    }
    Ok(plan)
}

fn sensitive(name: &str) -> ProviderEnvVar {
    ProviderEnvVar {
        name: name.to_string(),
        value: String::new(),
        sensitive: true,
        secret_ref: Some(name.to_string()),
    }
}

fn literal(name: &str, value: &str) -> ProviderEnvVar {
    ProviderEnvVar {
        name: name.to_string(),
        value: value.to_string(),
        sensitive: false,
        secret_ref: None,
    }
}

/// Claude Code host synthesis.
///
/// Beyond the endpoint and the token, a gateway instance must disable the Anthropic-official
/// only **server-side** `WebSearch`: a third-party endpoint answers that tool call with an
/// error, which surfaces as a broken turn rather than a missing feature.
fn plan_claude(
    template: &GatewayTemplate,
    base_url: &str,
    api_key: &str,
    plan: &mut GatewayInstancePlan,
) {
    let key_name = template.auth_env_key;
    plan.env_secrets
        .insert(key_name.to_string(), api_key.to_string());
    plan.env_overrides.push(sensitive(key_name));
    if !base_url.is_empty() {
        plan.env_overrides
            .push(literal("ANTHROPIC_BASE_URL", base_url));
        plan.env_overrides
            .push(literal("API_TIMEOUT_MS", CLAUDE_GATEWAY_TIMEOUT_MS));
        plan.env_overrides
            .push(literal("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC", "1"));
        plan.launch_args
            .extend(["--disallowedTools".to_string(), "WebSearch".to_string()]);
        plan.driver_config = json!({ "route": "local" });
    }
    if let Some(model) = template.default_models.first() {
        plan.env_overrides.push(literal("ANTHROPIC_MODEL", model));
    }
}

/// Codex host synthesis.
///
/// The provider declaration lives in the **instance overlay's** own `config.toml`, seeded from
/// (never written back to) the native one, and the provider is selected through a launch-arg
/// override so the instance keeps every global setting the user has.
fn plan_codex(
    template: &GatewayTemplate,
    instance_id: &ProviderInstanceId,
    base_url: &str,
    api_key: &str,
    native_config_toml: Option<&str>,
    plan: &mut GatewayInstancePlan,
) -> Result<(), ProviderServiceError> {
    let provider_id = format!("custom:{instance_id}");
    let env_key = if template.wire_api == GatewayWireApi::NativeApiKey {
        template.auth_env_key
    } else {
        CODEX_GATEWAY_ENV_KEY
    };
    plan.env_secrets
        .insert(env_key.to_string(), api_key.to_string());
    plan.env_overrides.push(sensitive(env_key));

    if template.wire_api == GatewayWireApi::NativeApiKey {
        return Ok(());
    }

    let block = format!(
        "\n[model_providers.\"{provider_id}\"]\n\
         name = \"{provider_id}\"\n\
         base_url = \"{base_url}\"\n\
         wire_api = \"responses\"\n\
         requires_openai_auth = false\n\
         env_key = \"{env_key}\"\n"
    );
    let seeded = strip_provider_block(native_config_toml.unwrap_or_default(), &provider_id);
    plan.overlay_files
        .push(("config.toml".to_string(), format!("{seeded}{block}")));
    plan.launch_args.extend([
        "-c".to_string(),
        format!("model_provider=\"{provider_id}\""),
    ]);
    Ok(())
}

/// Removes a previously generated `[model_providers."<id>"]` table so re-applying a template is
/// idempotent instead of appending a duplicate table.
fn strip_provider_block(source: &str, provider_id: &str) -> String {
    let header = format!("[model_providers.\"{provider_id}\"]");
    let mut out = String::with_capacity(source.len());
    let mut skipping = false;
    for line in source.lines() {
        let trimmed = line.trim();
        if trimmed == header {
            skipping = true;
            continue;
        }
        if skipping && trimmed.starts_with('[') {
            skipping = false;
        }
        if !skipping {
            out.push_str(line);
            out.push('\n');
        }
    }
    out
}

/// Any other host: inject the key only, never rewrite an endpoint.
fn plan_native(
    template: &GatewayTemplate,
    host: &DriverKind,
    api_key: &str,
    plan: &mut GatewayInstancePlan,
) {
    let name = match host {
        DriverKind::Antigravity => "GEMINI_API_KEY",
        _ => template.auth_env_key,
    };
    plan.env_secrets
        .insert(name.to_string(), api_key.to_string());
    plan.env_overrides.push(sensitive(name));
}

#[cfg(test)]
#[path = "gateway_templates_tests.rs"]
mod tests;

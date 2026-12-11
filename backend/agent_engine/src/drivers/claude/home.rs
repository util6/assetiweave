//! Per-instance `CLAUDE_CONFIG_DIR` resolution and process environment isolation.
//!
//! # Known gap (#416 Track A)
//!
//! Claude Code has **no** `AuthOverlay` here yet. `resolve_claude_home` picks a single
//! directory (`isolated_dir`, else `shared_home_dir`, else `~/.claude`) and points
//! `CLAUDE_CONFIG_DIR` straight at it, so a managed account gets a fully separate config root
//! rather than the thin "credentials private, sessions shared" overlay the Codex and CodeBuddy
//! drivers implement. Shared session / archive / skill / command directories are not projected
//! back to the native home through single-level symlinks, and a non-symlink copy at the target
//! is not detected as a conflict. Closing this needs the real `~/.claude` entry set, which is
//! deliberately not guessed at here.

use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
};

use agent_contracts::ProviderInstanceConfig;

use super::options::{compact_args, compact_env, compact_settings, ClaudeLaunchOptions};

/// Environment variables a host Claude Code session exports into its children.
const CLAUDE_HOST_SESSION_VARIABLES: [&str; 12] = [
    "CLAUDECODE",
    "CLAUDE_CODE_SESSION_ID",
    "CLAUDE_CODE_HOST_SESSION_ID",
    "CLAUDE_CODE_CHILD_SESSION",
    "CLAUDE_CODE_SESSION_ATTENDED",
    "CLAUDE_CODE_MESSAGING_SOCKET",
    "CLAUDE_CODE_MESSAGING_TOKEN",
    "CLAUDE_CODE_EXECPATH",
    "CLAUDE_CODE_DESKTOP_APP_VERSION",
    "CLAUDE_EFFORT",
    "CLAUDE_PID",
    "CLAUDE_AGENT_SDK_VERSION",
];

/// Anthropic variables that must never leak between account instances.
///
/// System proxy variables are deliberately absent: the host proxy is a legitimate part of
/// the environment and a provider CLI that cannot reach the network is worse than a shared
/// proxy setting.
const LEAKED_ENVIRONMENT_VARIABLES: [&str; 11] = [
    "ANTHROPIC_API_KEY",
    "ANTHROPIC_AUTH_TOKEN",
    "ANTHROPIC_BASE_URL",
    "ANTHROPIC_MODEL",
    "ANTHROPIC_SMALL_FAST_MODEL",
    "ANTHROPIC_DEFAULT_HAIKU_MODEL",
    "ANTHROPIC_DEFAULT_SONNET_MODEL",
    "ANTHROPIC_DEFAULT_OPUS_MODEL",
    "CLAUDE_CODE_USE_BEDROCK",
    "CLAUDE_CODE_USE_VERTEX",
    "ELECTRON_RUN_AS_NODE",
];

const OPENROUTER_BASE_URL: &str = "https://openrouter.ai/api";

/// Connection preset for an instance.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ClaudeRoutePreset {
    /// Anthropic subscription or API key using the CLI's native configuration.
    Direct,
    /// OpenRouter's Anthropic-compatible endpoint.
    OpenRouter,
    /// Any custom Anthropic-compatible endpoint supplied through env overrides.
    Local,
}

impl ClaudeRoutePreset {
    /// Reads `driver_config.route` from the instance.
    pub fn from_config(config: &ProviderInstanceConfig) -> Self {
        let route = config
            .driver_config
            .as_ref()
            .and_then(|value| value.get("route"))
            .and_then(serde_json::Value::as_str)
            .unwrap_or("direct");
        match route {
            "openrouter" => Self::OpenRouter,
            "local" => Self::Local,
            _ => Self::Direct,
        }
    }
}

/// Resolved Claude configuration directory.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ClaudeHomeLayout {
    pub config_dir: PathBuf,
    pub continuation_key: String,
    pub route: ClaudeRoutePreset,
}

impl ClaudeHomeLayout {
    /// True when two instances share one native Claude session store.
    pub fn is_in_place_compatible_with(&self, other: &Self) -> bool {
        self.continuation_key == other.continuation_key
    }
}

/// Expands ADR-0020 portable anchors without canonicalization.
pub fn expand_portable_path(value: &str, home: &Path) -> PathBuf {
    let trimmed = value.trim();
    if trimmed == "~" {
        return home.to_path_buf();
    }
    if let Some(rest) = trimmed.strip_prefix("~/") {
        return home.join(rest);
    }
    for (anchor, segment) in [
        ("@config", "config"),
        ("@local-data", "local-data"),
        ("@data", "data"),
        ("@cache", "cache"),
    ] {
        if let Some(rest) = trimmed.strip_prefix(anchor) {
            return home
                .join(".assetiweave")
                .join(segment)
                .join(rest.trim_start_matches('/'));
        }
    }
    PathBuf::from(trimmed)
}

/// Resolves the instance config directory: `isolated_dir`, then `shared_home_dir`, then `~/.claude`.
pub fn resolve_claude_home(config: &ProviderInstanceConfig, host_home: &Path) -> ClaudeHomeLayout {
    let configured = config
        .isolated_dir
        .as_ref()
        .or(config.shared_home_dir.as_ref())
        .map(|path| expand_portable_path(path.as_str(), host_home));
    let config_dir = configured.unwrap_or_else(|| host_home.join(".claude"));
    let canonical = fs::canonicalize(&config_dir).unwrap_or_else(|_| config_dir.clone());
    ClaudeHomeLayout {
        continuation_key: format!("claude:home:{}", canonical.display()),
        config_dir,
        route: ClaudeRoutePreset::from_config(config),
    }
}

/// Builds the fully isolated child environment.
pub fn claude_environment(
    config: &ProviderInstanceConfig,
    layout: &ClaudeHomeLayout,
    host_environment: &HashMap<String, String>,
) -> HashMap<String, String> {
    let mut env: HashMap<String, String> = host_environment
        .iter()
        .filter(|(name, _)| {
            crate::sandbox::environment::is_safe_inherited(name)
                && !CLAUDE_HOST_SESSION_VARIABLES.contains(&name.as_str())
                && !LEAKED_ENVIRONMENT_VARIABLES.contains(&name.as_str())
        })
        .map(|(name, value)| (name.clone(), value.clone()))
        .collect();

    for var in &config.env_overrides {
        // Sensitive rows arrive with an empty value unless the service already decrypted
        // them; never hand an empty string to the child process for a declared name.
        if var.sensitive && var.value.is_empty() {
            continue;
        }
        if !var.name.trim().is_empty() {
            env.insert(var.name.clone(), var.value.clone());
        }
    }

    for (name, value) in compact_env(&compact_settings(config)) {
        env.insert(name, value);
    }

    if layout.route == ClaudeRoutePreset::OpenRouter && !env.contains_key("ANTHROPIC_BASE_URL") {
        env.insert(
            "ANTHROPIC_BASE_URL".to_string(),
            OPENROUTER_BASE_URL.to_string(),
        );
    }
    env.insert(
        "CLAUDE_CONFIG_DIR".to_string(),
        layout.config_dir.to_string_lossy().to_string(),
    );
    env.insert(
        "CLAUDE_CODE_ENTRYPOINT".to_string(),
        "assetiweave".to_string(),
    );
    env
}

/// How an instance authenticates, inferred from its environment and config directory.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ClaudeAuthHint {
    ApiKey,
    CredentialFile,
    Unknown,
}

/// Detects obvious authentication sources without starting a Claude session.
pub fn claude_auth_hint(
    config: &ProviderInstanceConfig,
    layout: &ClaudeHomeLayout,
    env: &HashMap<String, String>,
) -> ClaudeAuthHint {
    let has_env_key = ["ANTHROPIC_API_KEY", "ANTHROPIC_AUTH_TOKEN"]
        .iter()
        .any(|name| env.get(*name).is_some_and(|value| !value.trim().is_empty()));
    if has_env_key || config.auth_method.as_deref() == Some("api_key") {
        return ClaudeAuthHint::ApiKey;
    }
    if layout.config_dir.join(".credentials.json").is_file() {
        return ClaudeAuthHint::CredentialFile;
    }
    ClaudeAuthHint::Unknown
}

/// Launch arguments derived from instance configuration and interaction mode.
pub fn claude_launch_args(options: ClaudeLaunchOptions<'_>) -> Vec<String> {
    let ClaudeLaunchOptions {
        config,
        model,
        resume_session,
        plan_mode,
        permission_mode,
        ephemeral,
    } = options;
    let mut args = vec![
        "-p".to_string(),
        "--input-format".to_string(),
        "stream-json".to_string(),
        "--output-format".to_string(),
        "stream-json".to_string(),
        "--verbose".to_string(),
        "--include-partial-messages".to_string(),
        "--permission-prompt-tool".to_string(),
        "stdio".to_string(),
    ];
    let native_permission = if plan_mode {
        "plan"
    } else {
        match permission_mode {
            agent_contracts::PermissionMode::Supervised => "default",
            agent_contracts::PermissionMode::AutoAcceptEdits
            | agent_contracts::PermissionMode::Auto => "acceptEdits",
            agent_contracts::PermissionMode::FullAccess => "bypassPermissions",
        }
    };
    args.push("--permission-mode".to_string());
    args.push(native_permission.to_string());
    if plan_mode {
        args.push("--append-system-prompt".to_string());
        args.push("Do not edit files while planning.".to_string());
    }
    // Compact settings contribute `--autocompact <tokens>` (real CLI flag).
    args.extend(compact_args(&compact_settings(config)));
    if let Some(model) = model.filter(|model| !model.trim().is_empty()) {
        if !agent_contracts::is_default_model_sentinel(model) {
            args.push("--model".to_string());
            args.push(model.to_string());
        }
    }
    if let Some(session) = resume_session.filter(|session| !session.trim().is_empty()) {
        args.push("--resume".to_string());
        args.push(session.to_string());
    }
    if ephemeral {
        // `claude --no-session-persistence` (Claude Code 2.1.x) keeps the turn off disk.
        args.push("--no-session-persistence".to_string());
    }
    args.extend(config.launch_args.iter().cloned());
    args
}

#[cfg(test)]
#[path = "home_tests.rs"]
mod tests;

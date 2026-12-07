//! Host-transparent child process environment construction.
//!
//! Provider CLIs are ordinary developer tools: they expect the real `HOME`, the real XDG
//! roots, the system proxy and the host toolchain (`NODE_*`, `LD_LIBRARY_PATH`,
//! `PYTHONPATH`, …). Rebuilding the environment from a tiny allowlist silently broke every
//! live handshake — the child could not read `~/.codex` or reach the network.
//!
//! The environment is therefore inherited from the host and only two narrow classes of
//! variables are removed:
//!
//! 1. **Cross-provider credentials** — a `OPENAI_API_KEY`, `GITHUB_TOKEN` or
//!    `AWS_SECRET_ACCESS_KEY` exported for another tool must never authenticate a provider
//!    child that did not ask for it.
//! 2. **Parent AI session recursion markers** — when AssetIWeave itself is launched from a
//!    Claude Code / Codex / T3 session, the parent exports session-internal variables that
//!    would make the child believe it is a nested tool call of that session.
//!
//! Final layering is always: host environment → runtime ledger / sandbox plan → the
//! instance's explicit `env_overrides`.

use std::collections::BTreeMap;
use std::path::Path;

use agent_contracts::ProviderEnvVar;
use agent_contracts::ProviderInstanceConfig;

use super::SandboxPlan;

/// Credential fragments that belong to another provider and must not leak.
///
/// Matching is substring-based on the upper-cased name, so `MY_VENDOR_API_KEY` is caught
/// without listing every vendor. Tightened from the previous list: proxy and toolchain
/// variables no longer match here at all.
const CROSS_PROVIDER_SECRET_FRAGMENTS: &[&str] = &[
    "API_KEY",
    "APIKEY",
    "TOKEN",
    "SECRET",
    "PASSWORD",
    "PASSWD",
    "CREDENTIAL",
    "AUTHORIZATION",
    "COOKIE",
    "SESSION_KEY",
    "PRIVATE_KEY",
    "ACCESS_KEY",
];

/// Host variables that stay even though their name looks credential-like.
///
/// These carry a *path* to a credential socket or agent, not a secret from another vendor,
/// and the provider CLIs need them to talk to the operating system's own credential store.
const PRESERVED_HOST_VARIABLES: &[&str] = &["SSH_AUTH_SOCK", "SSH_AGENT_PID", "GPG_AGENT_INFO"];

/// Exact names exported by a parent AI session that must not reach the child.
const PARENT_SESSION_MARKERS: &[&str] = &[
    "CLAUDECODE",
    "CLAUDE_EFFORT",
    "CLAUDE_PID",
    "CLAUDE_CODE_ENTRYPOINT",
    "CODEX_SANDBOX",
    "CODEX_SANDBOX_NETWORK_DISABLED",
    "CODEX_THREAD_ID",
    "T3_SESSION_ID",
    "AI_AGENT",
];

/// Prefixes of session-internal variables owned by a parent AI toolchain.
///
/// `CODEX_HOME` is deliberately absent: the real Codex home is exactly what a NativePrimary
/// instance must inherit. `CLAUDE_CONFIG_DIR` is absent for the same reason; the Claude
/// driver redirects it explicitly when an instance declares its own directory.
const PARENT_SESSION_PREFIXES: &[&str] = &[
    "CLAUDE_CODE_",
    "CLAUDE_AGENT_SDK_",
    "CODEX_SANDBOX_",
    "CODEX_INTERNAL_",
    "CODEX_THREAD_",
    "T3_SESSION_",
    "T3_AGENT_",
    "T3_ACP_",
    "T3CODE_",
    "ANTIGRAVITY_",
    "AGY_ACP_",
    "AGY_CLI_",
];

/// Builds the complete environment for one provider child process.
///
/// Layers: inherited host environment (minus cross-provider credentials and parent session
/// markers) → sandbox/plan values (HOME, XDG roots, TEMP under the instance layout) → the
/// instance's explicit `env_overrides`, which always win.
pub fn build_child_environment(
    host: &BTreeMap<String, String>,
    config: &ProviderInstanceConfig,
    plan: &SandboxPlan,
) -> BTreeMap<String, String> {
    let declared = declared_values(&config.env_overrides);
    let mut env = BTreeMap::new();

    for (name, value) in host {
        if declared.contains_key(&normalize_name(name)) {
            continue;
        }
        if is_safe_inherited(name) {
            env.insert(name.clone(), value.clone());
        }
    }

    for (name, value) in plan.environment() {
        env.insert(name, value);
    }
    env.insert(
        "ASSETIWEAVE_INSTANCE_ID".to_string(),
        config.instance_id.as_str().to_string(),
    );
    env.insert(
        "ASSETIWEAVE_STORAGE_LAYOUT".to_string(),
        match plan.layout() {
            agent_contracts::StorageLayout::T3Isolated => "t3_isolated",
            agent_contracts::StorageLayout::NativePrimary => "native_primary",
        }
        .to_string(),
    );

    for variable in &config.env_overrides {
        let Some(value) = resolve_declared_value(variable, plan.home()) else {
            continue;
        };
        remove_case_insensitive(&mut env, &variable.name);
        env.insert(variable.name.clone(), value);
    }
    env
}

/// Returns true when a variable name carries another vendor's credential or a parent
/// session's internal marker.
pub fn is_sensitive_name(name: &str) -> bool {
    let upper = name.to_ascii_uppercase();
    if PRESERVED_HOST_VARIABLES.iter().any(|kept| upper == *kept) {
        return false;
    }
    CROSS_PROVIDER_SECRET_FRAGMENTS
        .iter()
        .any(|fragment| upper.contains(fragment))
        || is_parent_session_marker(&upper)
}

/// Returns true when a host variable may be inherited without explicit declaration.
///
/// Host transparency is the default; only the two red-line classes above are withheld.
pub fn is_safe_inherited(name: &str) -> bool {
    !is_sensitive_name(name)
}

pub(crate) fn is_parent_session_marker(upper: &str) -> bool {
    PARENT_SESSION_MARKERS.contains(&upper)
        || PARENT_SESSION_PREFIXES
            .iter()
            .any(|prefix| upper.starts_with(prefix))
}

fn declared_values(variables: &[ProviderEnvVar]) -> BTreeMap<String, String> {
    variables
        .iter()
        .map(|variable| (normalize_name(&variable.name), variable.value.clone()))
        .collect()
}

fn resolve_declared_value(variable: &ProviderEnvVar, home: &Path) -> Option<String> {
    if variable.secret_ref.is_some() && variable.value.is_empty() {
        return None;
    }
    Some(expand_home(&variable.value, home))
}

fn expand_home(value: &str, home: &Path) -> String {
    if value == "~" {
        return home.to_string_lossy().into_owned();
    }
    if let Some(rest) = value.strip_prefix("~/") {
        return home.join(rest).to_string_lossy().into_owned();
    }
    value.to_string()
}

fn normalize_name(name: &str) -> String {
    name.to_ascii_uppercase()
}

fn remove_case_insensitive(env: &mut BTreeMap<String, String>, name: &str) {
    let normalized = normalize_name(name);
    let keys: Vec<String> = env
        .keys()
        .filter(|key| normalize_name(key) == normalized)
        .cloned()
        .collect();
    for key in keys {
        env.remove(&key);
    }
}

#[cfg(test)]
#[path = "environment_tests.rs"]
mod tests;

//! Zero-leak child process environment construction.
//!
//! Host processes frequently carry credentials (`OPENAI_API_KEY`, proxy settings, provider home
//! directories) that were meant for a different account. Children inherit them silently unless
//! the runtime rebuilds the environment from scratch. This module uses a strict allowlist and
//! only re-adds values that the instance explicitly declares.

use std::collections::BTreeMap;
use std::path::Path;

use agent_contracts::ProviderEnvVar;
use agent_contracts::ProviderInstanceConfig;

use super::SandboxPlan;

const SAFE_INHERITED: &[&str] = &[
    "PATH",
    "SHELL",
    "LANG",
    "TERM",
    "USER",
    "LOGNAME",
    "TZ",
    "SYSTEMROOT",
    "COMSPEC",
    "PATHEXT",
    "WINDIR",
];

const SENSITIVE_FRAGMENTS: &[&str] = &[
    "API_KEY",
    "APIKEY",
    "TOKEN",
    "SECRET",
    "PASSWORD",
    "PASSWD",
    "CREDENTIAL",
    "AUTHORIZATION",
    "AUTH_TOKEN",
    "COOKIE",
    "SESSION_KEY",
    "PRIVATE_KEY",
    "ACCESS_KEY",
];

const STRIPPED_CONFIG_POINTERS: &[&str] = &[
    "HOME",
    "XDG_CONFIG_HOME",
    "XDG_DATA_HOME",
    "XDG_CACHE_HOME",
    "TMPDIR",
    "CODEX_HOME",
    "CLAUDE_CONFIG_DIR",
    "GEMINI_HOME",
    "ANTIGRAVITY_HOME",
    "AGY_ACP_FORCE_FILE_STORAGE",
    "NODE_OPTIONS",
    "NODE_PATH",
    "LD_LIBRARY_PATH",
    "DYLD_LIBRARY_PATH",
    "PYTHONPATH",
    "HTTP_PROXY",
    "HTTPS_PROXY",
    "ALL_PROXY",
    "NO_PROXY",
    "http_proxy",
    "https_proxy",
    "all_proxy",
    "no_proxy",
];

/// Builds the complete, minimal environment for one provider child process.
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

/// Returns true when a variable name looks like a credential or proxy/config pointer.
pub fn is_sensitive_name(name: &str) -> bool {
    let upper = name.to_ascii_uppercase();
    SENSITIVE_FRAGMENTS
        .iter()
        .any(|fragment| upper.contains(fragment))
        || STRIPPED_CONFIG_POINTERS
            .iter()
            .any(|pointer| upper == pointer.to_ascii_uppercase())
}

/// Returns true when a host variable may be inherited without explicit declaration.
pub fn is_safe_inherited(name: &str) -> bool {
    let upper = name.to_ascii_uppercase();
    if is_sensitive_name(&upper) {
        return false;
    }
    SAFE_INHERITED.iter().any(|safe| upper == *safe) || upper.starts_with("LC_")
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

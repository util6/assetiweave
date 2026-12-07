//! Isolated Antigravity process environment and ACP launch arguments.

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

use agent_contracts::{ProviderEnvVar, ProviderError};

use super::{
    config::AntigravityAuthConfig, platform::AntigravityPlatform, profile::AntigravityProfile,
};

/// Session recovery strategy declared to the Antigravity ACP runtime.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum AntigravityResumeMode {
    /// Native `session/resume`: restores the thread without replaying historical tool calls.
    Resume,
    /// `session/load`: replays historical frames and is therefore never used by this driver.
    Load,
}

/// The resume strategy this driver always declares.
pub const ANTIGRAVITY_RESUME_MODE: AntigravityResumeMode = AntigravityResumeMode::Resume;

/// Nested application-data directory passed through `--app-data-dir`.
pub const ANTIGRAVITY_APP_DATA_DIR: &str = "antigravity-acp";

/// Host environment variables removed before an Antigravity process starts.
///
/// These carry credentials from other tools or redirect the runtime away from the isolated
/// profile; matching is case-insensitive because Windows treats environment keys that way.
pub const STRIPPED_ENVIRONMENT_KEYS: &[&str] = &[
    "GEMINI_API_KEY",
    "GOOGLE_API_KEY",
    "GOOGLE_APPLICATION_CREDENTIALS",
    "GOOGLE_CLOUD_PROJECT",
    "GOOGLE_CLOUD_LOCATION",
    "GOOGLE_CLOUD_QUOTA_PROJECT",
    "GOOGLE_GENAI_USE_VERTEXAI",
    "GCLOUD_PROJECT",
    "CLOUDSDK_CORE_PROJECT",
    "AGY_ACP_CCPA_PROJECT",
    "AGY_ACP_ENABLE_OAUTH",
    "AGY_ACP_FORCE_FILE_STORAGE",
    "AGY_CLI_DISABLE_AUTO_UPDATE",
    "AGY_CLI_FORCE_FILE_TOKEN_STORAGE",
    "GEMINI_HOME",
    "BROWSER",
    "PYTHONUNBUFFERED",
    "ELECTRON_RUN_AS_NODE",
    "CHROME_CRASHPAD_PIPE_NAME",
];

/// Complete process launch contract for one Antigravity session.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AntigravityLaunchPlan {
    pub command: PathBuf,
    pub args: Vec<String>,
    pub cwd: PathBuf,
    pub env: BTreeMap<String, String>,
    pub resume_mode: AntigravityResumeMode,
}

/// Inputs used to derive a launch plan from an instance profile.
pub struct AntigravityLaunchInput<'a> {
    pub executable: &'a Path,
    pub profile: &'a AntigravityProfile,
    pub cwd: &'a Path,
    pub base_env: &'a BTreeMap<String, String>,
    pub auth: &'a AntigravityAuthConfig,
    pub platform: AntigravityPlatform,
    pub runtime_temp_directory: Option<&'a Path>,
    pub extra_args: &'a [String],
    pub env_overrides: &'a [ProviderEnvVar],
    /// True when the profile *is* the developer's real Gemini home (NativePrimary).
    ///
    /// A native profile must keep the host's own auth story: forcing file-based token storage
    /// or pretending to run over SSH would hide the real keyring login and make every ACP
    /// handshake fail with `Authentication required`.
    pub native_profile: bool,
}

fn first_absolute_file(candidates: impl IntoIterator<Item = String>) -> Option<String> {
    candidates.into_iter().find(|candidate| {
        let path = Path::new(candidate);
        path.is_absolute() && path.is_file()
    })
}

fn resolve_ca_bundle(
    base_env: &BTreeMap<String, String>,
    platform: AntigravityPlatform,
) -> Option<String> {
    if base_env.contains_key("SSL_CERT_FILE") || base_env.contains_key("SSL_CERT_DIR") {
        return None;
    }
    let mut candidates = Vec::new();
    if let Some(nix_bundle) = base_env.get("NIX_SSL_CERT_FILE") {
        candidates.push(nix_bundle.clone());
    }
    candidates.extend(
        platform
            .ca_bundle_candidates()
            .iter()
            .map(|candidate| (*candidate).to_string()),
    );
    first_absolute_file(candidates)
}

/// Strips inherited provider credentials and antigravity-specific overrides.
pub fn strip_host_environment(base_env: &BTreeMap<String, String>) -> BTreeMap<String, String> {
    base_env
        .iter()
        .filter(|(key, _)| {
            let upper = key.to_ascii_uppercase();
            !crate::sandbox::environment::is_parent_session_marker(&upper)
                && !STRIPPED_ENVIRONMENT_KEYS
                    .iter()
                    .any(|removed| *removed == upper)
        })
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect()
}

/// Strips parent-session recursion and Electron/file-storage overrides from a native host env.
///
/// Unlike [`strip_host_environment`], this preserves the user's own `GEMINI_API_KEY`,
/// `GOOGLE_API_KEY`, `GOOGLE_APPLICATION_CREDENTIALS`, and `GOOGLE_CLOUD_*` ADC/Vertex vars,
/// while ensuring a parent T3/Antigravity ACP harness cannot inject `AGY_ACP_FORCE_FILE_STORAGE`,
/// `ANTIGRAVITY_APP_DATA_DIR`, `BROWSER`, or `ELECTRON_RUN_AS_NODE`.
fn strip_native_parent_session_environment(
    base_env: &BTreeMap<String, String>,
) -> BTreeMap<String, String> {
    const NATIVE_STRIPPED_KEYS: &[&str] = &[
        "AGY_ACP_CCPA_PROJECT",
        "AGY_ACP_ENABLE_OAUTH",
        "AGY_ACP_FORCE_FILE_STORAGE",
        "AGY_CLI_DISABLE_AUTO_UPDATE",
        "AGY_CLI_FORCE_FILE_TOKEN_STORAGE",
        "GEMINI_HOME",
        "BROWSER",
        "PYTHONUNBUFFERED",
        "ELECTRON_RUN_AS_NODE",
        "CHROME_CRASHPAD_PIPE_NAME",
    ];
    base_env
        .iter()
        .filter(|(key, _)| {
            let upper = key.to_ascii_uppercase();
            !crate::sandbox::environment::is_parent_session_marker(&upper)
                && !NATIVE_STRIPPED_KEYS.iter().any(|removed| *removed == upper)
        })
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect()
}

fn apply_gcp_environment(environment: &mut BTreeMap<String, String>, auth: &AntigravityAuthConfig) {
    if !auth.gcp_project.is_empty() {
        environment.insert("GOOGLE_CLOUD_PROJECT".to_string(), auth.gcp_project.clone());
    }
    if !auth.gcp_location.is_empty() {
        environment.insert(
            "GOOGLE_CLOUD_LOCATION".to_string(),
            auth.gcp_location.clone(),
        );
    }
}

fn apply_env_overrides(
    environment: &mut BTreeMap<String, String>,
    env_overrides: &[ProviderEnvVar],
) {
    for var in env_overrides {
        // Sensitive rows arrive with an empty value unless the service already decrypted
        // them; never hand an empty string to the child process for a declared name.
        if var.sensitive && var.value.is_empty() {
            continue;
        }
        let name = var.name.trim();
        if !name.is_empty() {
            environment.insert(name.to_string(), var.value.clone());
        }
    }
}

/// Builds the environment for an Antigravity process.
///
/// A native (`NativePrimary`) profile inherits the host environment untouched so the CLI keeps
/// its real sign-in; an isolated profile is stripped of foreign credentials and pinned to
/// file-based token storage. Both apply instance GCP settings and `env_overrides`.
pub fn build_instance_environment(
    profile: &AntigravityProfile,
    base_env: &BTreeMap<String, String>,
    auth: &AntigravityAuthConfig,
    platform: AntigravityPlatform,
    runtime_temp_directory: Option<&Path>,
    env_overrides: &[ProviderEnvVar],
    native_profile: bool,
) -> BTreeMap<String, String> {
    let mut environment = if native_profile {
        strip_native_parent_session_environment(base_env)
    } else {
        strip_host_environment(base_env)
    };
    if native_profile {
        // Exactly the host CLI configuration: same Gemini home, same auth, same network.
        environment.insert(
            "GEMINI_HOME".to_string(),
            profile.gemini_home.to_string_lossy().to_string(),
        );
        if let Some((name, value)) = auth.credential_env() {
            environment.insert(name.to_string(), value.to_string());
        }
        apply_gcp_environment(&mut environment, auth);
        apply_env_overrides(&mut environment, env_overrides);
        let temp_directory = runtime_temp_directory.unwrap_or(&profile.temp_directory);
        environment.insert(
            platform.temp_env_var().to_string(),
            temp_directory.to_string_lossy().to_string(),
        );
        if let Some(alias) = platform.temp_env_alias() {
            environment.insert(
                alias.to_string(),
                temp_directory.to_string_lossy().to_string(),
            );
        }
        return environment;
    }
    if let Some((name, value)) = auth.credential_env() {
        environment.insert(name.to_string(), value.to_string());
    }
    apply_gcp_environment(&mut environment, auth);
    if let Some(bundle) = resolve_ca_bundle(base_env, platform) {
        environment.insert("SSL_CERT_FILE".to_string(), bundle);
    }
    if auth.auth_method == super::config::AntigravityAuthMethod::OAuthPersonal {
        // The 1.5 CLI keeps every profile in one OS keyring entry unless it believes it runs
        // over SSH. Convincing it to use per-profile files keeps accounts fully isolated.
        environment.insert(
            "SSH_CONNECTION".to_string(),
            base_env
                .get("SSH_CONNECTION")
                .cloned()
                .unwrap_or_else(|| "127.0.0.1 0 127.0.0.1 0".to_string()),
        );
        environment.insert(
            "AGY_CLI_FORCE_FILE_TOKEN_STORAGE".to_string(),
            "1".to_string(),
        );
    }
    environment.insert(
        "GEMINI_HOME".to_string(),
        profile.gemini_home.to_string_lossy().to_string(),
    );
    environment.insert("AGY_ACP_FORCE_FILE_STORAGE".to_string(), "1".to_string());
    environment.insert(
        "AGY_CLI_DISABLE_AUTO_UPDATE".to_string(),
        "true".to_string(),
    );
    environment.insert(
        "BROWSER".to_string(),
        platform.browser_suppression_command().to_string(),
    );
    environment.insert("PYTHONUNBUFFERED".to_string(), "1".to_string());
    environment.insert("ELECTRON_RUN_AS_NODE".to_string(), "1".to_string());
    apply_env_overrides(&mut environment, env_overrides);
    let temp_directory = runtime_temp_directory.unwrap_or(&profile.temp_directory);
    environment.insert(
        platform.temp_env_var().to_string(),
        temp_directory.to_string_lossy().to_string(),
    );
    if let Some(alias) = platform.temp_env_alias() {
        environment.insert(
            alias.to_string(),
            temp_directory.to_string_lossy().to_string(),
        );
    }
    environment
}

/// Builds the command, arguments, environment, and resume contract for one process.
pub fn build_launch_plan(
    input: AntigravityLaunchInput<'_>,
) -> Result<AntigravityLaunchPlan, ProviderError> {
    if let Some(issue) = input.auth.config_issue() {
        return Err(ProviderError::Validation { message: issue });
    }
    let mut args = vec![
        "acp".to_string(),
        "--gemini-dir".to_string(),
        input.profile.gemini_home.to_string_lossy().to_string(),
        "--app-data-dir".to_string(),
        ANTIGRAVITY_APP_DATA_DIR.to_string(),
    ];
    args.extend(input.extra_args.iter().cloned());
    Ok(AntigravityLaunchPlan {
        command: input.executable.to_path_buf(),
        args,
        cwd: input.cwd.to_path_buf(),
        env: build_instance_environment(
            input.profile,
            input.base_env,
            input.auth,
            input.platform,
            input.runtime_temp_directory,
            input.env_overrides,
            input.native_profile,
        ),
        resume_mode: ANTIGRAVITY_RESUME_MODE,
    })
}

#[cfg(test)]
#[path = "spawn_tests.rs"]
mod tests;

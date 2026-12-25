//! Official OAuth isolated login for a **managed** account instance.
//!
//! This module owns the five things that make an official OAuth sign-in safe, and nothing else:
//! the vendor's own authorization handshake is delegated to an injected
//! [`OAuthLoginHost`] so every safety property below is provable with a fake.
//!
//! 1. **Materialize first.** The target instance's `AuthOverlay` directory is created by the
//!    host *before* any child process exists, so a login can never fall back to the machine's
//!    own vendor directory.
//! 2. **Strip inherited authentication.** The child environment is rebuilt from the host
//!    environment minus every authentication-shaped variable and minus every variable that
//!    points at the machine's native vendor home; the instance's own overlay variable is then
//!    pinned on top. A child therefore cannot inherit the `NativePrimary` login.
//! 3. **Launch the native authorization flow.** The host launches the target CLI's own
//!    authorization flow inside that overlay and surfaces the authorization URL.
//! 4. **Watch for the isolated credential.** Nothing is reported as signed in until one of the
//!    driver's private credential files actually exists inside the overlay.
//! 5. **Probe with zero pollution.** The two-stage probe (passive, then the zero-session
//!    `initialize` handshake) writes identity and protocol-capability truth into the
//!    control-plane cache; it never creates a session in the agent's own history.
//!
//! The `NativePrimary` account is untouchable here: an instance id that already holds the
//! machine's own slot is refused, and the overlay is refused when it would resolve onto the
//! native vendor home.

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    time::Duration,
};

use agent_contracts::{
    DriverKind, PortablePath, ProviderInstanceConfig, ProviderInstanceId, StorageLayout,
};
use async_trait::async_trait;

use crate::{
    account_import::{native_home_anchor, overlay_anchor},
    domain::ProviderInstanceRecord,
    error::ProviderServiceError,
};

/// How long the flow waits for the isolated credential to land before giving up.
pub const DEFAULT_CREDENTIAL_TIMEOUT: Duration = Duration::from_secs(300);

/// Poll interval while watching for the isolated credential.
const CREDENTIAL_POLL_INTERVAL: Duration = Duration::from_millis(250);

/// Name fragments that mark a variable as carrying an authentication secret.
///
/// Matching is substring-based on the upper-cased name so a vendor spelling this crate has
/// never seen is still withheld. Toolchain, proxy and path variables deliberately do not
/// match: a provider CLI that cannot reach the network is worse than a shared proxy setting.
const AUTHENTICATION_NAME_FRAGMENTS: [&str; 13] = [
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
    "OAUTH",
];

/// Host variables that stay even though their name looks credential-like.
///
/// These carry a *path* to an operating-system agent socket, not another vendor's secret.
const PRESERVED_HOST_VARIABLES: [&str; 3] = ["SSH_AUTH_SOCK", "SSH_AGENT_PID", "GPG_AGENT_INFO"];

/// Exact parent-session markers that must never reach the authorization child.
const PARENT_SESSION_MARKERS: [&str; 9] = [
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
const PARENT_SESSION_PREFIXES: [&str; 12] = [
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

/// What the add-account wizard submits for an official OAuth account.
#[derive(Clone, Debug)]
pub struct OAuthLoginRequest {
    pub instance_id: ProviderInstanceId,
    pub driver: DriverKind,
    pub display_name: Option<String>,
}

/// The materialized, environment-sanitized plan one authorization flow runs against.
///
/// Everything a child process could use to reach the machine's own login has already been
/// removed from [`Self::environment`] by the time this value exists.
#[derive(Clone, Debug)]
pub struct OAuthLoginPlan {
    pub instance_id: ProviderInstanceId,
    pub driver: DriverKind,
    pub config: ProviderInstanceConfig,
    /// App-owned directory the isolated credential must land in.
    pub overlay_dir: PathBuf,
    /// The vendor's own directory this instance projects from. Never written to by this flow.
    pub native_home: PathBuf,
    /// Host environment minus every inherited authentication variable, plus the overlay pin.
    pub environment: BTreeMap<String, String>,
}

/// What one official OAuth flow produced.
#[derive(Clone, Debug)]
pub struct OAuthLoginOutcome {
    pub instance_id: ProviderInstanceId,
    /// Authorization URL the vendor flow surfaced for a system browser, when it printed one.
    pub authorization_url: Option<String>,
    /// The isolated credential file that made the flow ready.
    pub credential_path: PathBuf,
    /// Identity the probe wrote into the control-plane cache.
    pub account_identifier: Option<String>,
    /// Plan label the guarded usage read wrote into the control-plane cache.
    pub plan_label: Option<String>,
    /// True once the zero-session capability handshake confirmed the snapshot.
    pub capabilities_confirmed: bool,
}

/// The host seam: everything this crate must not implement itself.
///
/// `agent_providers` never links `agent_engine`, so overlay materialization and the vendor's
/// own authorization handshake are injected by the composition root. That injection is also
/// what makes every safety property in this module provable with a fake.
#[async_trait]
pub trait OAuthLoginHost: Send + Sync {
    /// Materializes the instance's `AuthOverlay` directory and returns its path.
    ///
    /// Called **before** any child process exists. The engine drivers own the projection back
    /// to the native home; this crate never invents a second directory scheme.
    fn materialize_overlay(&self, config: &ProviderInstanceConfig) -> Result<PathBuf, String>;

    /// Launches the target CLI's native authorization flow inside `plan`.
    ///
    /// Returns the authorization URL to surface for a system browser, when the CLI printed
    /// one. The vendor's own loopback callback completes the handshake; this method must not
    /// block the caller past the point where the URL is known.
    async fn authorize(&self, plan: &OAuthLoginPlan) -> Result<Option<String>, String>;
}

/// The driver-specific variable that points a child at one directory.
fn overlay_directory_variable(driver: &DriverKind) -> Option<&'static str> {
    match driver {
        DriverKind::Codex => Some("CODEX_HOME"),
        DriverKind::Claude => Some("CLAUDE_CONFIG_DIR"),
        DriverKind::Antigravity => Some("GEMINI_HOME"),
        DriverKind::CodeBuddy => Some("CODEBUDDY_CONFIG_DIR"),
        _ => None,
    }
}

/// Private credential files whose appearance inside the overlay means "signed in".
///
/// These are exactly the files [`crate::account_import::materialize`] writes for an imported
/// account, so a hand-created OAuth account and an imported one are indistinguishable to the
/// engine driver.
fn isolated_credential_files(driver: &DriverKind) -> &'static [&'static str] {
    match driver {
        DriverKind::Codex => &["auth.json"],
        DriverKind::Claude => &[".credentials.json"],
        DriverKind::Antigravity => &[
            "antigravity-acp/acp_token.json",
            "antigravity-acp/antigravity-oauth-token",
        ],
        DriverKind::CodeBuddy => &["auth.json", ".credentials.json"],
        _ => &[],
    }
}

/// True when `name` carries an inherited authentication secret or a parent session marker.
fn is_withheld_name(name: &str) -> bool {
    let upper = name.to_ascii_uppercase();
    if PRESERVED_HOST_VARIABLES.contains(&upper.as_str()) {
        return false;
    }
    if PARENT_SESSION_MARKERS.contains(&upper.as_str())
        || PARENT_SESSION_PREFIXES
            .iter()
            .any(|prefix| upper.starts_with(prefix))
    {
        return true;
    }
    AUTHENTICATION_NAME_FRAGMENTS
        .iter()
        .any(|fragment| upper.contains(fragment))
}

/// Canonical top-level `auth_method` persisted for official OAuth accounts.
///
/// Antigravity's `AntigravityAuthMethod::parse` rejects the generic `"oauth"` identifier and
/// expects `"oauth-personal"`.
fn oauth_auth_method_for_driver(driver: &DriverKind) -> &'static str {
    match driver {
        DriverKind::Antigravity => "oauth-personal",
        _ => "oauth",
    }
}

/// Rebuilds the authorization child's environment.
///
/// The host environment is inherited (a provider CLI needs the real `HOME`, the real XDG roots,
/// the system proxy and the host toolchain), minus every authentication-shaped variable and
/// minus the vendor's own directory variable — which is then pinned to this instance's overlay
/// so the child cannot read the machine's `NativePrimary` login.
fn sanitized_environment(
    host: &BTreeMap<String, String>,
    driver: &DriverKind,
    overlay_dir: &Path,
) -> BTreeMap<String, String> {
    let mut env: BTreeMap<String, String> = host
        .iter()
        .filter(|(name, _)| !is_withheld_name(name))
        .map(|(name, value)| (name.clone(), value.clone()))
        .collect();
    if let Some(variable) = overlay_directory_variable(driver) {
        env.remove(variable);
        env.insert(
            variable.to_string(),
            overlay_dir.to_string_lossy().into_owned(),
        );
    }
    if *driver == DriverKind::Antigravity {
        // Force file-based storage so `agy acp --login` writes inside `GEMINI_HOME` instead of
        // overwriting the host OS Keychain entry. Intentionally do not fabricate
        // `SSH_CONNECTION`, so local loopback browser OAuth remains active.
        env.insert(
            "AGY_CLI_FORCE_FILE_TOKEN_STORAGE".to_string(),
            "1".to_string(),
        );
        env.insert("AGY_ACP_FORCE_FILE_STORAGE".to_string(), "1".to_string());
        env.insert(
            "AGY_CLI_DISABLE_AUTO_UPDATE".to_string(),
            "true".to_string(),
        );
    }
    env
}

/// Builds the persisted configuration for one official OAuth account.
///
/// The layout is set explicitly rather than inherited: an official OAuth account is always a
/// managed account, and the constructor default must never decide its directory policy.
fn build_config(
    request: &OAuthLoginRequest,
) -> Result<ProviderInstanceConfig, ProviderServiceError> {
    let mut config =
        ProviderInstanceConfig::new(request.instance_id.clone(), request.driver.clone());
    config.display_name = request.display_name.clone();
    config.auth_method = Some(oauth_auth_method_for_driver(&request.driver).to_string());
    config.storage_layout = StorageLayout::AuthOverlay;
    config.shared_home_dir = Some(
        native_home_anchor(&request.driver)
            .and_then(|home| PortablePath::parse(home).ok())
            .ok_or_else(|| {
                ProviderServiceError::invalid(format!(
                    "driver '{}' has no official OAuth isolated-login layout",
                    request.driver.as_str()
                ))
            })?,
    );
    config.isolated_dir = Some(
        overlay_anchor(&request.driver, &request.instance_id)
            .and_then(|path| PortablePath::parse(path).ok())
            .ok_or_else(|| {
                ProviderServiceError::invalid(format!(
                    "driver '{}' has no official OAuth isolated-login layout",
                    request.driver.as_str()
                ))
            })?,
    );
    Ok(config)
}

/// True when `overlay` would resolve onto the vendor's own directory.
fn overlaps_native_home(overlay: &Path, native_home: &Path) -> bool {
    overlay == native_home || native_home.starts_with(overlay)
}

/// True when one of the driver's private credential files exists inside the overlay.
fn isolated_credential(plan: &OAuthLoginPlan) -> Option<PathBuf> {
    isolated_credential_files(&plan.driver)
        .iter()
        .map(|name| plan.overlay_dir.join(name))
        .find(|path| path.is_file())
}

impl crate::service::ProviderService {
    /// Step 1 + 2: materialize the isolated directory and build the sanitized plan.
    ///
    /// The overlay is materialized **before** any child can exist, and the plan's environment
    /// has already had every inherited authentication variable removed.
    pub async fn prepare_official_oauth_login(
        &self,
        request: OAuthLoginRequest,
        host: &dyn OAuthLoginHost,
    ) -> Result<OAuthLoginPlan, ProviderServiceError> {
        let config = build_config(&request)?;
        if isolated_credential_files(&request.driver).is_empty() {
            return Err(ProviderServiceError::invalid(format!(
                "driver '{}' has no official OAuth isolated-login layout",
                request.driver.as_str()
            )));
        }
        // The machine's own slot is untouchable: refusing here is what keeps a sign-in from
        // ever writing into, or reading a login out of, the NativePrimary account.
        if let Some(existing) = self.repository.get_instance(&request.instance_id).await? {
            if existing.config.storage_layout == StorageLayout::NativePrimary {
                return Err(ProviderServiceError::NativePrimaryProtected {
                    instance_id: request.instance_id.to_string(),
                });
            }
        }

        let overlay_dir = host
            .materialize_overlay(&config)
            .map_err(ProviderServiceError::invalid)?;
        let native_home = self
            .anchors
            .expand_opt(config.shared_home_dir.as_ref())
            .ok_or_else(|| {
                ProviderServiceError::invalid("official OAuth instance has no shared vendor home")
            })?;
        if overlaps_native_home(&overlay_dir, &native_home) {
            return Err(ProviderServiceError::invalid(
                "the isolated overlay must never resolve onto the machine's own vendor directory",
            ));
        }

        let host_environment: BTreeMap<String, String> = std::env::vars().collect();
        let environment = sanitized_environment(&host_environment, &request.driver, &overlay_dir);
        Ok(OAuthLoginPlan {
            instance_id: request.instance_id,
            driver: request.driver,
            config,
            overlay_dir,
            native_home,
            environment,
        })
    }

    /// Step 3 + 4: run the native authorization flow and wait for the isolated credential.
    ///
    /// Nothing is reported as signed in until one of the driver's private credential files
    /// actually exists inside the overlay, so a flow that printed a URL and then failed can
    /// never be mistaken for a completed login.
    pub async fn authorize_official_oauth_login(
        &self,
        plan: &OAuthLoginPlan,
        host: &dyn OAuthLoginHost,
        timeout: Duration,
    ) -> Result<(Option<String>, PathBuf), ProviderServiceError> {
        let authorization_url = host
            .authorize(plan)
            .await
            .map_err(ProviderServiceError::invalid)?;

        let deadline = tokio::time::Instant::now() + timeout;
        loop {
            if let Some(path) = isolated_credential(plan) {
                return Ok((authorization_url, path));
            }
            if tokio::time::Instant::now() >= deadline {
                return Err(ProviderServiceError::invalid(format!(
                    "官方授权未在 {} 秒内落盘隔离凭证：{}",
                    timeout.as_secs(),
                    plan.overlay_dir.display()
                )));
            }
            tokio::time::sleep(CREDENTIAL_POLL_INTERVAL).await;
        }
    }

    /// Step 5: persist the instance and run the zero-pollution two-stage probe.
    ///
    /// The probe never creates a session in the agent's own history: stage one is the passive
    /// probe and stage two is the zero-session `initialize` handshake. Identity and
    /// protocol-capability truth land in the control-plane cache; the optional plan label read
    /// uses [`UsageRefreshTrigger::Auto`](agent_contracts::UsageRefreshTrigger::Auto) so a
    /// `ManualOnly` driver (such as Antigravity) performs zero upstream quota calls during login
    /// and waits for an explicit per-account user refresh.
    pub async fn probe_official_oauth_login(
        &self,
        plan: &OAuthLoginPlan,
        authorization_url: Option<String>,
        credential_path: PathBuf,
    ) -> Result<OAuthLoginOutcome, ProviderServiceError> {
        let record = self.upsert_official_oauth_instance(plan).await?;
        let instance_id = record.config.instance_id.clone();

        self.probe_passive(&instance_id).await?;
        let snapshot = self.handshake_capabilities(&instance_id).await?;
        let account_identifier = snapshot.account_identifier.clone();

        let plan_label = match self
            .refresh_usage_source(&instance_id, agent_contracts::UsageRefreshTrigger::Auto)
            .await
        {
            Ok(crate::usage_source::UsageRefreshOutcome::Refreshed(source)) => source.plan_label,
            _ => None,
        };

        Ok(OAuthLoginOutcome {
            instance_id,
            authorization_url,
            credential_path,
            account_identifier,
            plan_label,
            capabilities_confirmed: snapshot.capabilities.probe_state.is_confirmed(),
        })
    }

    /// Creates the managed instance, or patches the identity fields of an existing one.
    ///
    /// A re-login must never throw away what the user configured locally: model preferences,
    /// `role_notes` and business bindings are left exactly as they are.
    async fn upsert_official_oauth_instance(
        &self,
        plan: &OAuthLoginPlan,
    ) -> Result<ProviderInstanceRecord, ProviderServiceError> {
        let existing = self.repository.get_instance(&plan.instance_id).await?;
        match existing {
            None => self.create_instance(plan.config.clone(), None).await,
            Some(record) => {
                if record.config.storage_layout == StorageLayout::NativePrimary {
                    return Err(ProviderServiceError::NativePrimaryProtected {
                        instance_id: plan.instance_id.to_string(),
                    });
                }
                let mut config = record.config;
                config.auth_method = Some(oauth_auth_method_for_driver(&plan.driver).to_string());
                if config.display_name.is_none() {
                    config.display_name = plan.config.display_name.clone();
                }
                self.update_instance(config, None).await
            }
        }
    }
}

#[cfg(test)]
#[path = "oauth_login_tests.rs"]
mod tests;

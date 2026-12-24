use std::{
    collections::VecDeque,
    path::Path,
    sync::{
        atomic::{AtomicUsize, Ordering},
        Mutex,
    },
};

use agent_client_protocol::schema::v1::{ContentBlock, SessionConfigOption, StopReason};
use agent_contracts::{
    provider::InteractionMode, ModelSelection, OpenSessionRequest, PermissionMode, PortablePath,
    ProviderAdapter, ProviderAuthStatus, ProviderHealthState, ProviderInstanceId,
    ProviderSessionId, StorageLayout, ThreadId, UsageRefreshTrigger,
};
use async_trait::async_trait;
use serde_json::json;

use super::{
    super::{
        acp_flavor::AntigravityClientInfo,
        session::{
            AntigravityNativeSession, AntigravityPermissionResponse,
            AntigravityResumeSessionRequest, AntigravityUpdateSink,
        },
        spawn::{AntigravityResumeMode, ANTIGRAVITY_APP_DATA_DIR},
        usage::{AntigravityAccessToken, AntigravityOAuthClient, AntigravityUsageTransport},
    },
    *,
};

struct StubTransport {
    native: AntigravityNativeSession,
    handshake: AntigravityHandshake,
    closed: Mutex<Vec<String>>,
    deleted: Mutex<Vec<String>>,
}

impl StubTransport {
    fn new() -> Self {
        Self {
            native: native_session(),
            handshake: AntigravityHandshake::default(),
            closed: Mutex::new(Vec::new()),
            deleted: Mutex::new(Vec::new()),
        }
    }

    /// A handshake that starts but advertises no models (expired / plan-less account).
    fn without_models() -> Self {
        let mut native = native_session();
        native.config_options = Vec::new();
        Self {
            native,
            handshake: AntigravityHandshake::default(),
            closed: Mutex::new(Vec::new()),
            deleted: Mutex::new(Vec::new()),
        }
    }

    /// A release that declares `sessionCapabilities.delete` in its handshake.
    fn declaring_session_delete() -> Self {
        let mut transport = Self::new();
        transport.handshake = AntigravityHandshake {
            agent_capabilities: serde_json::from_value(json!({
                "loadSession": false,
                "sessionCapabilities": { "resume": {}, "close": {}, "delete": {} }
            }))
            .expect("agent capabilities"),
            agent_version: Some("1.6.0".to_string()),
            auth_method: Some("oauth".to_string()),
        };
        transport
    }

    fn deleted(&self) -> Vec<String> {
        self.deleted.lock().expect("deleted").clone()
    }
}

fn native_session() -> AntigravityNativeSession {
    let config_options: Vec<SessionConfigOption> = serde_json::from_value(json!([
        {
            "id": "model",
            "name": "Model",
            "category": "model",
            "type": "select",
            "currentValue": "gemini-3-flash",
            "options": [
                { "value": "gemini-3-flash", "name": "Gemini 3 Flash" },
                { "value": "claude-sonnet-4", "name": "Claude Sonnet 4" }
            ]
        }
    ]))
    .expect("config options");
    AntigravityNativeSession {
        session_id: "native-1".to_string(),
        config_options,
        available_modes: vec!["default".to_string()],
    }
}

#[async_trait]
impl AntigravityTransport for StubTransport {
    async fn initialize(
        &self,
        _client_info: AntigravityClientInfo,
    ) -> Result<AntigravityHandshake, agent_contracts::ProviderError> {
        Ok(self.handshake.clone())
    }

    async fn new_session(
        &self,
        _request: AntigravityNewSessionRequest,
    ) -> Result<AntigravityNativeSession, agent_contracts::ProviderError> {
        Ok(self.native.clone())
    }

    async fn resume_session(
        &self,
        _request: AntigravityResumeSessionRequest,
    ) -> Result<AntigravityNativeSession, agent_contracts::ProviderError> {
        Ok(self.native.clone())
    }

    async fn prompt(
        &self,
        _session_id: &str,
        _blocks: Vec<ContentBlock>,
        _updates: AntigravityUpdateSink,
    ) -> Result<StopReason, agent_contracts::ProviderError> {
        Ok(StopReason::EndTurn)
    }

    async fn cancel(&self, _session_id: &str) -> Result<(), agent_contracts::ProviderError> {
        Ok(())
    }

    async fn set_session_mode(
        &self,
        _session_id: &str,
        _mode: &str,
    ) -> Result<(), agent_contracts::ProviderError> {
        Ok(())
    }

    async fn set_config_option(
        &self,
        _session_id: &str,
        _config_id: &str,
        _value: &str,
    ) -> Result<(), agent_contracts::ProviderError> {
        Ok(())
    }

    async fn respond_permission(
        &self,
        _response: AntigravityPermissionResponse,
    ) -> Result<(), agent_contracts::ProviderError> {
        Ok(())
    }

    async fn close_session(&self, session_id: &str) -> Result<(), agent_contracts::ProviderError> {
        self.closed
            .lock()
            .expect("closed")
            .push(session_id.to_string());
        Ok(())
    }

    async fn delete_session(
        &self,
        session_id: &str,
        _timeout: std::time::Duration,
    ) -> Result<bool, agent_contracts::ProviderError> {
        if self
            .handshake
            .agent_capabilities
            .session_capabilities
            .delete
            .is_none()
        {
            return Ok(false);
        }
        self.deleted
            .lock()
            .expect("deleted")
            .push(session_id.to_string());
        Ok(true)
    }
}

#[derive(Default)]
struct FakeFactory {
    plans: Mutex<Vec<AntigravityLaunchPlan>>,
    transports: Mutex<VecDeque<std::sync::Arc<StubTransport>>>,
    spawns: AtomicUsize,
}

impl FakeFactory {
    fn push(&self, transport: std::sync::Arc<StubTransport>) {
        self.transports
            .lock()
            .expect("transports")
            .push_back(transport);
    }

    fn spawns(&self) -> usize {
        self.spawns.load(Ordering::SeqCst)
    }

    fn plans(&self) -> std::sync::MutexGuard<'_, Vec<AntigravityLaunchPlan>> {
        self.plans.lock().expect("plans")
    }
}

impl AntigravityTransportFactory for FakeFactory {
    fn spawn(
        &self,
        plan: &AntigravityLaunchPlan,
    ) -> Result<std::sync::Arc<dyn AntigravityTransport>, agent_contracts::ProviderError> {
        self.plans.lock().expect("plans").push(plan.clone());
        self.spawns.fetch_add(1, Ordering::SeqCst);
        let transport = self
            .transports
            .lock()
            .expect("transports")
            .pop_front()
            .unwrap_or_else(|| std::sync::Arc::new(StubTransport::new()));
        Ok(transport)
    }
}

fn executable_path(root: &Path) -> std::path::PathBuf {
    let path = root.join("agy");
    std::fs::write(&path, b"#!/bin/sh\n").expect("write executable");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))
            .expect("chmod executable");
    }
    path
}

fn config(root: &Path, instance: &str) -> ProviderInstanceConfig {
    let mut config = ProviderInstanceConfig::new(
        ProviderInstanceId::parse(instance).expect("instance"),
        DriverKind::Antigravity,
    );
    config.driver_config = Some(json!({ "auth_method": "oauth-personal" }));
    config.binary_override_path =
        Some(PortablePath::parse(executable_path(root).to_string_lossy()).expect("portable path"));
    config
}

fn driver(root: &Path, factory: std::sync::Arc<FakeFactory>) -> AntigravityDriver {
    AntigravityDriver::new(
        root.join("state"),
        root.join("accounts"),
        AntigravityInstallation::new(root.join("managed")),
        factory,
    )
    .with_native_home(root.join("native"))
    .with_platform(AntigravityPlatform::MacOs)
    .with_environment(BTreeMap::new())
}

#[tokio::test]
async fn passive_probe_never_spawns_a_transport_and_tracks_saved_sign_in() {
    let temp = tempfile::tempdir().expect("tempdir");
    let factory = std::sync::Arc::new(FakeFactory::default());
    let driver = driver(temp.path(), std::sync::Arc::clone(&factory));
    let config = config(temp.path(), "antigravity-work");
    let status = driver
        .probe_status(&config, ProbeMode::Passive)
        .await
        .expect("probe");
    assert!(status.installed);
    assert!(status.available);
    assert_eq!(status.state, ProviderHealthState::Warning);
    assert_eq!(status.auth_status, ProviderAuthStatus::Unauthenticated);
    assert_eq!(status.error_code.as_deref(), Some("auth_required"));
    assert_eq!(factory.spawns(), 0);

    let token = driver
        .instance_directories(&config)
        .expect("directories")
        .token_path();
    std::fs::create_dir_all(token.parent().expect("token parent")).expect("create token dir");
    std::fs::write(&token, b"{}").expect("write token");

    let status = driver
        .probe_status(&config, ProbeMode::Passive)
        .await
        .expect("probe");
    assert_eq!(status.state, ProviderHealthState::Warning);
    assert_eq!(status.auth_status, ProviderAuthStatus::Authenticated);
    assert!(!status.models_retained);
    assert!(status.error_code.is_none());
    assert_eq!(factory.spawns(), 0);
}

#[tokio::test]
async fn passive_probe_reports_a_missing_runtime_without_failing() {
    let temp = tempfile::tempdir().expect("tempdir");
    let factory = std::sync::Arc::new(FakeFactory::default());
    let driver = AntigravityDriver::new(
        temp.path().join("state"),
        temp.path().join("accounts"),
        AntigravityInstallation::new(temp.path().join("managed")),
        std::sync::Arc::clone(&factory) as std::sync::Arc<dyn AntigravityTransportFactory>,
    )
    .with_native_home(temp.path().join("native"))
    .with_platform(AntigravityPlatform::MacOs)
    .with_environment(BTreeMap::new());
    let mut config = ProviderInstanceConfig::new(
        ProviderInstanceId::parse("antigravity-work").expect("instance"),
        DriverKind::Antigravity,
    );
    config.driver_config = Some(json!({ "auth_method": "oauth-personal" }));
    let status = driver
        .probe_status(&config, ProbeMode::Passive)
        .await
        .expect("probe");
    assert!(!status.installed);
    assert!(!status.available);
    assert_eq!(status.state, ProviderHealthState::Error);
    assert_eq!(status.error_code.as_deref(), Some("runtime_unavailable"));
    assert!(status.message.unwrap().contains("not installed"));
    assert_eq!(factory.spawns(), 0);
}

#[tokio::test]
async fn disabled_instances_report_disabled_even_when_installed() {
    let temp = tempfile::tempdir().expect("tempdir");
    let factory = std::sync::Arc::new(FakeFactory::default());
    let driver = driver(temp.path(), std::sync::Arc::clone(&factory));
    let mut config = config(temp.path(), "antigravity-work");
    config.enabled = false;
    let status = driver
        .probe_status(&config, ProbeMode::Passive)
        .await
        .expect("probe");
    assert!(status.installed);
    assert!(!status.available);
    assert_eq!(status.state, ProviderHealthState::Disabled);
}

#[tokio::test]
async fn active_probe_marks_an_empty_model_catalog_as_error() {
    let temp = tempfile::tempdir().expect("tempdir");
    let factory = std::sync::Arc::new(FakeFactory::default());
    factory.push(std::sync::Arc::new(StubTransport::without_models()));
    let driver = driver(temp.path(), std::sync::Arc::clone(&factory));
    let config = config(temp.path(), "antigravity-work");
    // Signed in, so the probe reaches the handshake instead of stopping at `auth_required`.
    let token = driver
        .instance_directories(&config)
        .expect("directories")
        .token_path();
    std::fs::create_dir_all(token.parent().expect("token parent")).expect("token dir");
    std::fs::write(&token, b"{}").expect("token");

    let status = driver
        .probe_status(&config, ProbeMode::ActiveRefresh)
        .await
        .expect("probe");
    assert_eq!(status.state, ProviderHealthState::Error);
    assert!(!status.available);
    assert_eq!(status.error_code.as_deref(), Some("model_catalog_empty"));
    assert!(status
        .message
        .unwrap_or_default()
        .contains("advertised no models"));
    assert!(status.models.is_empty());

    // A passive probe never spawns the handshake, so it reports Warning (unverified) instead of Ready.
    let passive = driver
        .probe_status(&config, ProbeMode::Passive)
        .await
        .expect("passive probe");
    assert_eq!(passive.state, ProviderHealthState::Warning);
    assert!(!passive.models_retained);
}

#[tokio::test]
async fn discover_models_opens_and_closes_a_temporary_native_session() {
    let temp = tempfile::tempdir().expect("tempdir");
    let factory = std::sync::Arc::new(FakeFactory::default());
    let transport = std::sync::Arc::new(StubTransport::new());
    factory.push(std::sync::Arc::clone(&transport));
    let driver = driver(temp.path(), std::sync::Arc::clone(&factory));
    let config = config(temp.path(), "antigravity-work");
    let models = driver.discover_models(&config).await.expect("models");
    assert_eq!(models.len(), 2);
    assert_eq!(models[0].slug, "gemini-3-flash");
    assert!(models[0].is_default);
    assert_eq!(transport.closed.lock().expect("closed").len(), 1);
    assert_eq!(factory.spawns(), 1);
    let plan = &factory.plans()[0];
    assert_eq!(plan.resume_mode, AntigravityResumeMode::Resume);
    assert!(
        plan.env["GEMINI_HOME"].contains("disposable-profiles/antigravity-"),
        "active probe must run inside a disposable sandbox instead of the user profile: {}",
        plan.env["GEMINI_HOME"]
    );
    assert!(
        !std::path::Path::new(&plan.env["GEMINI_HOME"]).exists(),
        "disposable probe sandbox must be deleted once discovery finishes: {}",
        plan.env["GEMINI_HOME"]
    );
}

#[tokio::test]
async fn open_session_isolates_each_account_and_strips_host_credentials() {
    let temp = tempfile::tempdir().expect("tempdir");
    let factory = std::sync::Arc::new(FakeFactory::default());
    factory.push(std::sync::Arc::new(StubTransport::new()));
    factory.push(std::sync::Arc::new(StubTransport::new()));
    let mut environment = BTreeMap::new();
    environment.insert("GEMINI_API_KEY".to_string(), "host-secret".to_string());
    environment.insert("PATH".to_string(), "/usr/bin".to_string());
    let driver = AntigravityDriver::new(
        temp.path().join("state"),
        temp.path().join("accounts"),
        AntigravityInstallation::new(temp.path().join("managed")),
        std::sync::Arc::clone(&factory) as std::sync::Arc<dyn AntigravityTransportFactory>,
    )
    .with_native_home(temp.path().join("native"))
    .with_platform(AntigravityPlatform::MacOs)
    .with_environment(environment);
    let config_a = config(temp.path(), "antigravity-a");
    let config_b = config(temp.path(), "antigravity-b");
    for (config, thread) in [(config_a, "thread-a"), (config_b, "thread-b")] {
        driver
            .open_session(OpenSessionRequest {
                thread_id: ThreadId::parse(thread).expect("thread"),
                provider_session_id: ProviderSessionId::parse(format!("session-{thread}"))
                    .expect("session"),
                instance_config: config,
                storage_layout: StorageLayout::AuthOverlay,
                cwd: "/tmp/work".to_string(),
                extra_roots: vec!["/tmp/extra".to_string()],
                permission_mode: PermissionMode::Supervised,
                interaction_mode: InteractionMode::Default,
                model_selection: None,
                resume_native_thread_id: None,
                execution_mode: None,
            })
            .await
            .expect("open session");
    }
    let plans = factory.plans();
    assert_eq!(plans.len(), 2);
    assert_ne!(plans[0].env["GEMINI_HOME"], plans[1].env["GEMINI_HOME"]);
    assert!(
        plans[0].env["GEMINI_HOME"].contains("/accounts/"),
        "a managed profile lives under @local-data/provider-accounts/antigravity/<instance_id>: {}",
        plans[0].env["GEMINI_HOME"]
    );
    assert_eq!(plans[0].resume_mode, AntigravityResumeMode::Resume);
    assert_eq!(plans[0].args[0], "acp");
    assert_eq!(plans[0].args[1], "--gemini-dir");
    assert_eq!(plans[0].args[3], "--app-data-dir");
    assert_eq!(plans[0].args[4], ANTIGRAVITY_APP_DATA_DIR);
    for plan in plans.iter() {
        assert!(!plan.env.contains_key("GEMINI_API_KEY"));
        assert_eq!(plan.env["AGY_ACP_FORCE_FILE_STORAGE"], "1");
        assert_eq!(plan.env["AGY_CLI_FORCE_FILE_TOKEN_STORAGE"], "1");
        assert_eq!(plan.env["SSH_CONNECTION"], "127.0.0.1 0 127.0.0.1 0");
        assert_eq!(plan.env["BROWSER"], "/usr/bin/true");
        assert_eq!(plan.cwd, std::path::PathBuf::from("/tmp/work"));
    }
}

#[tokio::test]
async fn open_session_reuses_the_native_gemini_home() {
    let temp = tempfile::tempdir().expect("tempdir");
    let factory = std::sync::Arc::new(FakeFactory::default());
    let driver = driver(temp.path(), std::sync::Arc::clone(&factory));
    let mut config = config(temp.path(), "antigravity-work");
    config.storage_layout = StorageLayout::NativePrimary;

    let directories = driver
        .instance_directories(&config)
        .expect("native directories resolve");
    assert_eq!(
        directories.profile,
        temp.path().join("native"),
        "native primary points the profile at the injected native home"
    );
    assert!(
        directories.native_home.is_none(),
        "a native-primary profile is the native home, so nothing may be projected"
    );

    let session = driver
        .open_session(OpenSessionRequest {
            thread_id: ThreadId::parse("thread-1").expect("thread"),
            provider_session_id: ProviderSessionId::parse("session-1").expect("session"),
            instance_config: config,
            storage_layout: StorageLayout::AuthOverlay,
            cwd: "/tmp/work".to_string(),
            extra_roots: Vec::new(),
            permission_mode: PermissionMode::Supervised,
            interaction_mode: InteractionMode::Default,
            model_selection: None,
            resume_native_thread_id: None,
            execution_mode: None,
        })
        .await
        .expect("a native session opens over the host profile");
    assert_eq!(factory.spawns(), 1);
    drop(session);
}

#[tokio::test]
async fn capabilities_reflect_the_selected_auth_method() {
    let temp = tempfile::tempdir().expect("tempdir");
    let factory = std::sync::Arc::new(FakeFactory::default());
    let driver = driver(temp.path(), std::sync::Arc::clone(&factory));
    let personal = config(temp.path(), "antigravity-work");
    assert!(
        driver
            .capabilities(&personal)
            .await
            .expect("capabilities")
            .supports_usage_query
    );
    let mut api_key = config(temp.path(), "antigravity-key");
    api_key.driver_config = Some(json!({
        "auth_method": "gemini-api-key",
        "api_key": "key"
    }));
    assert!(
        !driver
            .capabilities(&api_key)
            .await
            .expect("capabilities")
            .supports_usage_query
    );
}

struct StubUsageTransport;

#[async_trait]
impl AntigravityUsageTransport for StubUsageTransport {
    async fn refresh_access_token(
        &self,
        _client: &AntigravityOAuthClient,
    ) -> Result<AntigravityAccessToken, agent_contracts::ProviderError> {
        Ok(AntigravityAccessToken {
            access_token: "access-token".to_string(),
            expires_in_seconds: 3600,
        })
    }

    async fn fetch_quota_summary(
        &self,
        _access_token: &str,
        _project_id: Option<&str>,
    ) -> Result<serde_json::Value, agent_contracts::ProviderError> {
        Ok(json!({
            "buckets": [
                {
                    "bucketId": "gemini-3-flash",
                    "window": "5h",
                    "remainingFraction": 0.25,
                    "resetTime": "2026-11-26T18:00:00Z"
                }
            ]
        }))
    }

    async fn fetch_available_models(
        &self,
        _access_token: &str,
        _project_id: Option<&str>,
    ) -> Result<serde_json::Value, agent_contracts::ProviderError> {
        Ok(json!({}))
    }
}

#[tokio::test]
async fn usage_limits_are_read_from_the_saved_profile_without_a_process() {
    let temp = tempfile::tempdir().expect("tempdir");
    let factory = std::sync::Arc::new(FakeFactory::default());
    let driver = driver(temp.path(), std::sync::Arc::clone(&factory)).with_usage_reader(
        AntigravityUsageReader::new(std::sync::Arc::new(StubUsageTransport)),
    );
    let config = config(temp.path(), "antigravity-work");
    let token = driver
        .instance_directories(&config)
        .expect("directories")
        .token_path();
    std::fs::create_dir_all(token.parent().expect("token parent")).expect("create token dir");
    std::fs::write(
        &token,
        br#"{"client_id":"id","client_secret":"secret","refresh_token":"refresh"}"#,
    )
    .expect("write token");
    let limits = driver
        .read_usage_limits_for(&config, UsageRefreshTrigger::Manual)
        .await
        .expect("limits")
        .expect("configured reader");
    assert_eq!(limits.windows.len(), 1);
    assert_eq!(limits.windows[0].id, "gemini-3-flash");
    assert!((limits.windows[0].used_percent - 75.0).abs() < f64::EPSILON);
    assert_eq!(factory.spawns(), 0);
}

#[tokio::test]
async fn sign_out_removes_only_the_saved_login_and_keeps_conversations() {
    let temp = tempfile::tempdir().expect("tempdir");
    let factory = std::sync::Arc::new(FakeFactory::default());
    let driver = driver(temp.path(), std::sync::Arc::clone(&factory));
    let config = config(temp.path(), "antigravity-work");
    let directories = driver.instance_directories(&config).expect("directories");
    std::fs::create_dir_all(directories.acp_directory()).expect("acp dir");
    std::fs::write(directories.token_path(), b"{}").expect("token");
    let conversation = directories.profile.join("conversations").join("chat.db");
    std::fs::create_dir_all(conversation.parent().expect("conversation parent"))
        .expect("conversation dir");
    std::fs::write(&conversation, b"history").expect("conversation");
    let outcome = driver.sign_out(&config, || 3).expect("sign out");
    assert_eq!(outcome.stopped_sessions, 3);
    assert!(!outcome.credentials_retained);
    assert_eq!(
        outcome.removed_sign_in_files,
        vec![directories.token_path()]
    );
    assert!(!directories.token_path().exists());
    assert!(conversation.exists());
    assert_eq!(factory.spawns(), 0);
}

#[test]
fn non_human_logout_prompts_are_rejected_before_dispatch() {
    let temp = tempfile::tempdir().expect("tempdir");
    let factory = std::sync::Arc::new(FakeFactory::default());
    let driver = driver(temp.path(), factory);
    assert!(matches!(
        driver.guard_prompt(AntigravityCommandOrigin::Agent, "/logout", false,),
        Err(agent_contracts::ProviderError::Validation { .. })
    ));
    assert!(matches!(
        driver.guard_prompt(AntigravityCommandOrigin::BackgroundTask, "/logout", false,),
        Err(agent_contracts::ProviderError::Validation { .. })
    ));
    driver
        .guard_prompt(AntigravityCommandOrigin::Human, "/logout", false)
        .expect("human logout");
    driver
        .guard_prompt(
            AntigravityCommandOrigin::Agent,
            "please /logout this account",
            false,
        )
        .expect("normal prompt");
}

#[tokio::test]
async fn usage_limits_without_a_reader_are_reported_as_unsupported() {
    let temp = tempfile::tempdir().expect("tempdir");
    let factory = std::sync::Arc::new(FakeFactory::default());
    let driver = driver(temp.path(), std::sync::Arc::clone(&factory));
    let config = config(temp.path(), "antigravity-work");
    assert!(driver
        .read_usage_limits_for(&config, UsageRefreshTrigger::Manual)
        .await
        .expect("limits")
        .is_none());
}

#[tokio::test]
async fn plan_selection_transition_requires_handoff_across_instances() {
    let temp = tempfile::tempdir().expect("tempdir");
    let factory = std::sync::Arc::new(FakeFactory::default());
    let driver = driver(temp.path(), std::sync::Arc::clone(&factory));
    let from = config(temp.path(), "antigravity-a");
    let to = config(temp.path(), "antigravity-b");
    let from_selection = model_selection(&from.instance_id);
    let to_selection = model_selection(&to.instance_id);
    let plan = driver
        .plan_selection_transition(agent_contracts::SelectionTransitionRequest {
            from_instance: from,
            to_instance: to,
            from_selection,
            to_selection,
        })
        .await
        .expect("transition");
    assert_eq!(
        plan.strategy,
        agent_contracts::SelectionTransitionStrategy::PortableHandoff
    );
}

fn model_selection(instance_id: &ProviderInstanceId) -> ModelSelection {
    ModelSelection {
        instance_id: instance_id.clone(),
        model: "Default".to_string(),
        options: Default::default(),
    }
}

#[tokio::test]
async fn native_primary_probe_passes_gcp_config_and_env_overrides_into_launch_plan() {
    let temp = tempfile::tempdir().expect("tempdir");
    let factory = std::sync::Arc::new(FakeFactory::default());
    factory.push(std::sync::Arc::new(StubTransport::new()));
    let driver = driver(temp.path(), std::sync::Arc::clone(&factory));
    let mut cfg = config(temp.path(), "antigravity-native");
    cfg.storage_layout = StorageLayout::NativePrimary;
    cfg.driver_config = Some(serde_json::json!({
        "auth_method": "oauth-business",
        "gcp_project": "proj-native",
        "gcp_location": "asia-east1",
    }));
    cfg.env_overrides.push(agent_contracts::ProviderEnvVar {
        name: "AGY_EXTRA_TOKEN".to_string(),
        value: "tok-123".to_string(),
        sensitive: true,
        secret_ref: Some("secret-1".to_string()),
    });
    let models = driver.discover_models(&cfg).await.expect("discover");
    assert!(!models.is_empty());
    let plans = factory.plans();
    assert_eq!(plans.len(), 1);
    assert_eq!(
        plans[0].env.get("GOOGLE_CLOUD_PROJECT").map(String::as_str),
        Some("proj-native")
    );
    assert_eq!(
        plans[0]
            .env
            .get("GOOGLE_CLOUD_LOCATION")
            .map(String::as_str),
        Some("asia-east1")
    );
    assert_eq!(
        plans[0].env.get("AGY_EXTRA_TOKEN").map(String::as_str),
        Some("tok-123")
    );
}

#[tokio::test]
async fn active_probe_honours_handshake_truth_and_deletes_the_probe_session() {
    let temp = tempfile::tempdir().expect("tempdir");
    let factory = std::sync::Arc::new(FakeFactory::default());
    let transport = std::sync::Arc::new(StubTransport::declaring_session_delete());
    factory.push(transport.clone());
    let driver = driver(temp.path(), std::sync::Arc::clone(&factory));
    let config = config(temp.path(), "antigravity-work");
    let token = driver
        .instance_directories(&config)
        .expect("directories")
        .token_path();
    std::fs::create_dir_all(token.parent().expect("token parent")).expect("create token dir");
    std::fs::write(&token, b"{}").expect("write token");

    let status = driver
        .probe_status(&config, ProbeMode::ActiveRefresh)
        .await
        .expect("probe");

    assert_eq!(
        status.capabilities.probe_state,
        agent_contracts::CapabilityProbeState::Confirmed
    );
    assert_eq!(status.probed_version.as_deref(), Some("1.6.0"));
    assert!(
        status.capabilities.supports_ephemeral_session,
        "a release that declares session/delete can run a traceless single turn"
    );
    assert!(status.capabilities.supports_native_session_delete);
    assert_eq!(transport.deleted(), vec!["native-1".to_string()]);
    let receipt = status.last_probe_session.expect("probe receipt");
    assert_eq!(receipt.origin, "active_probe");
    assert_eq!(receipt.native_session_id, "native-1");
    assert!(receipt.session_deleted);
}

#[tokio::test]
async fn active_probe_reports_no_traceless_execution_without_a_declared_delete() {
    let temp = tempfile::tempdir().expect("tempdir");
    let factory = std::sync::Arc::new(FakeFactory::default());
    let transport = std::sync::Arc::new(StubTransport::new());
    factory.push(transport.clone());
    let driver = driver(temp.path(), std::sync::Arc::clone(&factory));
    let config = config(temp.path(), "antigravity-work");
    let token = driver
        .instance_directories(&config)
        .expect("directories")
        .token_path();
    std::fs::create_dir_all(token.parent().expect("token parent")).expect("create token dir");
    std::fs::write(&token, b"{}").expect("write token");

    let status = driver
        .probe_status(&config, ProbeMode::ActiveRefresh)
        .await
        .expect("probe");

    assert!(!status.capabilities.supports_ephemeral_session);
    assert!(!status.capabilities.supports_native_session_delete);
    assert!(transport.deleted().is_empty());
    let receipt = status.last_probe_session.expect("probe receipt");
    assert_eq!(receipt.origin, "active_probe");
    assert_eq!(receipt.native_session_id, "native-1");
    assert!(!receipt.session_deleted);
}

#[tokio::test]
async fn passive_probe_claims_nothing_at_all() {
    let temp = tempfile::tempdir().expect("tempdir");
    let factory = std::sync::Arc::new(FakeFactory::default());
    let driver = driver(temp.path(), std::sync::Arc::clone(&factory));
    let config = config(temp.path(), "antigravity-work");
    let status = driver
        .probe_status(&config, ProbeMode::Passive)
        .await
        .expect("probe");

    assert_eq!(
        status.capabilities.probe_state,
        agent_contracts::CapabilityProbeState::Unprobed
    );
    assert_eq!(status.probed_version, None);
    assert_eq!(
        status.capabilities,
        agent_contracts::ProviderCapabilities::default(),
        "the version table is a declaration, not an observation"
    );
    assert!(!status.capabilities.supports_ephemeral_session);
    assert!(!status.capabilities.supports_mcp_tools);
}

/// A future Antigravity release that declares `sessionCapabilities.delete` must unlock the
/// stateless one-shot businesses with **zero application code change** (#404 User Story 3).
///
/// Text generation is a client-side protocol guarantee of any conformant ACP agent, so the
/// driver must never pin it off: doing so would keep card translation / prompt optimisation /
/// memory cognition permanently blocked even after the agent gains `session/delete`.
#[tokio::test]
async fn a_release_that_declares_session_delete_unlocks_stateless_businesses() {
    let temp = tempfile::tempdir().expect("tempdir");
    let factory = std::sync::Arc::new(FakeFactory::default());
    let transport = std::sync::Arc::new(StubTransport::declaring_session_delete());
    factory.push(transport.clone());
    let driver = driver(temp.path(), std::sync::Arc::clone(&factory));
    let config = config(temp.path(), "antigravity-work");
    let token = driver
        .instance_directories(&config)
        .expect("directories")
        .token_path();
    std::fs::create_dir_all(token.parent().expect("token parent")).expect("create token dir");
    std::fs::write(&token, b"{}").expect("write token");

    let status = driver
        .probe_status(&config, ProbeMode::ActiveRefresh)
        .await
        .expect("probe");

    assert!(
        status.capabilities.supports_text_generation,
        "text generation is an ACP client-side guarantee and must survive the handshake projection"
    );
    let admission = agent_contracts::admission_for_purpose(
        agent_contracts::AgentExecutionPurpose::Translation,
        &status.capabilities,
    );
    assert!(
        admission.allowed,
        "an upgraded Antigravity must be admitted without code change, missing: {:?}",
        admission.missing_ids()
    );
}

/// The upgrade unlock must not admit today's Antigravity prematurely: without a declared
/// `sessionCapabilities.delete` the stateless class stays blocked, and the blocking reason
/// must be the *missing ephemeral capability*, never a fabricated "no text generation".
#[tokio::test]
async fn a_release_without_session_delete_stays_blocked_for_the_ephemeral_reason_only() {
    let temp = tempfile::tempdir().expect("tempdir");
    let factory = std::sync::Arc::new(FakeFactory::default());
    let transport = std::sync::Arc::new(StubTransport::new());
    factory.push(transport.clone());
    let driver = driver(temp.path(), std::sync::Arc::clone(&factory));
    let config = config(temp.path(), "antigravity-work");
    let token = driver
        .instance_directories(&config)
        .expect("directories")
        .token_path();
    std::fs::create_dir_all(token.parent().expect("token parent")).expect("create token dir");
    std::fs::write(&token, b"{}").expect("write token");

    let status = driver
        .probe_status(&config, ProbeMode::ActiveRefresh)
        .await
        .expect("probe");

    assert!(status.capabilities.supports_text_generation);
    let admission = agent_contracts::admission_for_purpose(
        agent_contracts::AgentExecutionPurpose::Translation,
        &status.capabilities,
    );
    assert!(!admission.allowed);
    assert_eq!(
        admission.missing_ids(),
        vec!["ephemeral_session"],
        "the only honest blocker is the missing session/delete declaration"
    );
}

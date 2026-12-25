//! Behavioural coverage for the official OAuth isolated-login flow.
//!
//! The load-bearing test is
//! [`adding_a_secondary_account_leaves_the_native_primary_login_untouched`]: a simulated host
//! sandbox is built the way the engine's own `AuthOverlay` materializer tests build one, the
//! machine's own Claude login is snapshotted recursively, a secondary account is signed in
//! through the real engine materializer, and the two snapshots must be identical.

use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};

use agent_contracts::{DriverKind, ProviderInstanceId, StorageLayout};
use agent_engine::drivers::claude::{materialize_claude_overlay, resolve_claude_home};
use async_trait::async_trait;

use super::*;
use crate::{
    paths::{ControlPlanePaths, PathAnchors},
    service::{ProviderService, ProviderServiceOptions},
    test_support::FakeAdapter,
};

const NATIVE_CREDENTIAL: &str = r#"{"claudeAiOauth":{"accessToken":"native-primary-token"}}"#;
const ISOLATED_CREDENTIAL: &str = r#"{"claudeAiOauth":{"accessToken":"secondary-token"}}"#;

/// Production-shaped anchors: the four `@` roots resolve under `~/.assetiweave`, exactly as
/// `PathAnchors::current` and the engine's `expand_portable_path` both do.
fn host_anchors(root: &Path) -> PathAnchors {
    let home = root.join("user");
    let app_root = home.join(".assetiweave");
    PathAnchors::rooted(
        home,
        app_root.join("config"),
        app_root.join("local-data"),
        app_root.join("data"),
        app_root.join("cache"),
    )
}

async fn service_with(anchors: PathAnchors, root: &Path) -> ProviderService {
    ProviderService::open(ProviderServiceOptions {
        paths: Some(ControlPlanePaths::rooted_at(root.join("control-plane"))),
        anchors: Some(anchors),
        manifest_cache_path: Some(root.join("no-manifest-cache.json")),
        ..ProviderServiceOptions::default()
    })
    .await
    .expect("service opens")
}

/// Builds a simulated host sandbox whose `~/.claude` already holds a real native login.
fn simulated_host(root: &Path) -> PathBuf {
    let native = root.join("user").join(".claude");
    fs::create_dir_all(native.join("projects")).expect("projects");
    fs::create_dir_all(native.join("skills")).expect("skills");
    fs::write(native.join(".credentials.json"), NATIVE_CREDENTIAL).expect("native credential");
    fs::write(native.join("settings.json"), "{\"theme\":\"dark\"}").expect("settings");
    fs::write(native.join("projects").join("session.jsonl"), "{}").expect("session");
    native
}

/// Recursive `(relative path, kind, payload)` snapshot of one directory tree.
fn snapshot(root: &Path) -> BTreeMap<String, String> {
    let mut entries = BTreeMap::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(children) = fs::read_dir(&dir) else {
            continue;
        };
        for child in children.filter_map(Result::ok) {
            let path = child.path();
            let relative = path
                .strip_prefix(root)
                .expect("under root")
                .to_string_lossy()
                .into_owned();
            let metadata = fs::symlink_metadata(&path).expect("metadata");
            if metadata.file_type().is_symlink() {
                entries.insert(
                    relative,
                    format!("symlink:{}", fs::read_link(&path).expect("link").display()),
                );
            } else if metadata.is_dir() {
                entries.insert(relative, "dir".to_string());
                stack.push(path);
            } else {
                entries.insert(
                    relative,
                    format!("file:{}", fs::read_to_string(&path).unwrap_or_default()),
                );
            }
        }
    }
    entries
}

/// Host double that runs the **real** engine `AuthOverlay` materializer and then plays the
/// vendor's own authorization flow by landing the isolated credential.
struct SimulatedVendorHost {
    host_home: PathBuf,
    materialized: Mutex<Vec<PathBuf>>,
    authorize_calls: Mutex<usize>,
}

impl SimulatedVendorHost {
    fn new(host_home: PathBuf) -> Self {
        Self {
            host_home,
            materialized: Mutex::new(Vec::new()),
            authorize_calls: Mutex::new(0),
        }
    }
}

#[async_trait]
impl OAuthLoginHost for SimulatedVendorHost {
    fn materialize_overlay(&self, config: &ProviderInstanceConfig) -> Result<PathBuf, String> {
        let layout = resolve_claude_home(config, &self.host_home).map_err(|e| e.to_string())?;
        materialize_claude_overlay(&layout).map_err(|e| e.to_string())?;
        let overlay = layout.process_home().to_path_buf();
        self.materialized
            .lock()
            .expect("lock")
            .push(overlay.clone());
        Ok(overlay)
    }

    async fn authorize(&self, plan: &OAuthLoginPlan) -> Result<Option<String>, String> {
        *self.authorize_calls.lock().expect("lock") += 1;
        // The overlay must already exist before any child process could: this is the whole
        // point of materializing first.
        assert!(
            plan.overlay_dir.is_dir(),
            "the isolated overlay must be materialized before the authorization flow starts"
        );
        fs::write(
            plan.overlay_dir.join(".credentials.json"),
            ISOLATED_CREDENTIAL,
        )
        .map_err(|e| e.to_string())?;
        Ok(Some("https://vendor.example/authorize".to_string()))
    }
}

fn request(id: &str) -> OAuthLoginRequest {
    OAuthLoginRequest {
        instance_id: ProviderInstanceId::parse(id).expect("id"),
        driver: DriverKind::Claude,
        display_name: Some("工作号".to_string()),
    }
}

#[tokio::test]
async fn adding_a_secondary_account_leaves_the_native_primary_login_untouched() {
    let dir = tempfile::tempdir().expect("temp dir");
    let anchors = host_anchors(dir.path());
    let native = simulated_host(dir.path());
    let service = service_with(anchors.clone(), dir.path()).await;
    service.register_adapter(Arc::new(FakeAdapter::new(DriverKind::Claude)));

    // The machine's own slot, holding the native-primary login.
    let mut native_config = ProviderInstanceConfig::new(
        ProviderInstanceId::parse("claude").expect("id"),
        DriverKind::Claude,
    );
    native_config.storage_layout = StorageLayout::NativePrimary;
    let native_record = service
        .create_instance(native_config, None)
        .await
        .expect("native instance");

    let before = snapshot(&native);

    let host = SimulatedVendorHost::new(anchors.home.clone());
    let plan = service
        .prepare_official_oauth_login(request("claude-work"), &host)
        .await
        .expect("plan");
    let (url, credential) = service
        .authorize_official_oauth_login(&plan, &host, Duration::from_secs(5))
        .await
        .expect("authorized");
    let outcome = service
        .probe_official_oauth_login(&plan, url, credential)
        .await
        .expect("probed");

    let after = snapshot(&native);
    assert_eq!(
        before, after,
        "adding a secondary account must not write to, or disturb, the NativePrimary directory"
    );
    assert_eq!(
        fs::read_to_string(native.join(".credentials.json")).expect("read"),
        NATIVE_CREDENTIAL,
        "the machine's own login state must be byte-identical"
    );

    // The native-primary instance row is untouched, and the secondary account really landed
    // inside its own overlay.
    let reread = service
        .get_instance(&native_record.config.instance_id)
        .await
        .expect("native row");
    assert_eq!(reread.config, native_record.config);
    assert_eq!(outcome.instance_id.as_str(), "claude-work");
    assert!(plan.overlay_dir.join(".credentials.json").is_file());
    assert!(!native.join("claude-work").exists());
    assert_eq!(*host.authorize_calls.lock().expect("lock"), 1);
}

#[tokio::test]
async fn the_overlay_is_materialized_before_the_authorization_flow_starts() {
    let dir = tempfile::tempdir().expect("temp dir");
    let anchors = host_anchors(dir.path());
    simulated_host(dir.path());
    let service = service_with(anchors.clone(), dir.path()).await;

    let host = SimulatedVendorHost::new(anchors.home.clone());
    let plan = service
        .prepare_official_oauth_login(request("claude-work"), &host)
        .await
        .expect("plan");

    assert_eq!(
        host.materialized.lock().expect("lock").as_slice(),
        std::slice::from_ref(&plan.overlay_dir),
        "exactly one overlay is materialized, and it is this instance's own"
    );
    assert!(plan.overlay_dir.is_dir());
    assert_ne!(plan.overlay_dir, plan.native_home);
}

#[test]
fn the_authorization_child_cannot_inherit_the_native_primary_login() {
    let host = BTreeMap::from([
        ("PATH".to_string(), "/usr/bin".to_string()),
        ("HOME".to_string(), "/Users/example".to_string()),
        ("HTTPS_PROXY".to_string(), "http://proxy".to_string()),
        (
            "CLAUDE_CONFIG_DIR".to_string(),
            "/Users/example/.claude".to_string(),
        ),
        ("ANTHROPIC_API_KEY".to_string(), "host-key".to_string()),
        ("ANTHROPIC_AUTH_TOKEN".to_string(), "host-token".to_string()),
        ("OPENAI_API_KEY".to_string(), "other-vendor".to_string()),
        (
            "CLAUDE_CODE_SESSION_ID".to_string(),
            "host-session".to_string(),
        ),
        ("CLAUDECODE".to_string(), "1".to_string()),
        ("SSH_AUTH_SOCK".to_string(), "/tmp/agent.sock".to_string()),
    ]);

    let env = sanitized_environment(&host, &DriverKind::Claude, Path::new("/overlay"));

    assert_eq!(
        env.get("CLAUDE_CONFIG_DIR").map(String::as_str),
        Some("/overlay"),
        "the vendor directory variable is pinned to this instance's overlay"
    );
    for withheld in [
        "ANTHROPIC_API_KEY",
        "ANTHROPIC_AUTH_TOKEN",
        "OPENAI_API_KEY",
        "CLAUDE_CODE_SESSION_ID",
        "CLAUDECODE",
    ] {
        assert!(
            !env.contains_key(withheld),
            "{withheld} must never reach the authorization child"
        );
    }
    for kept in ["PATH", "HOME", "HTTPS_PROXY", "SSH_AUTH_SOCK"] {
        assert!(env.contains_key(kept), "{kept} must stay inherited");
    }
    assert!(
        env.keys().all(|name| !is_withheld_name(name)),
        "no withheld variable may survive into the child environment"
    );
}

#[tokio::test]
async fn a_flow_that_never_lands_an_isolated_credential_is_refused() {
    struct SilentHost(PathBuf);

    #[async_trait]
    impl OAuthLoginHost for SilentHost {
        fn materialize_overlay(&self, _config: &ProviderInstanceConfig) -> Result<PathBuf, String> {
            fs::create_dir_all(&self.0).map_err(|e| e.to_string())?;
            Ok(self.0.clone())
        }

        async fn authorize(&self, _plan: &OAuthLoginPlan) -> Result<Option<String>, String> {
            Ok(None)
        }
    }

    let dir = tempfile::tempdir().expect("temp dir");
    let anchors = host_anchors(dir.path());
    simulated_host(dir.path());
    let service = service_with(anchors.clone(), dir.path()).await;
    let overlay = dir.path().join("overlay");
    let host = SilentHost(overlay);

    let plan = service
        .prepare_official_oauth_login(request("claude-work"), &host)
        .await
        .expect("plan");
    let error = service
        .authorize_official_oauth_login(&plan, &host, Duration::from_millis(300))
        .await
        .expect_err("a flow with no isolated credential must be refused");
    assert!(error.to_string().contains("隔离凭证"));
}

#[tokio::test]
async fn the_native_primary_instance_id_can_never_be_signed_in_through_this_flow() {
    let dir = tempfile::tempdir().expect("temp dir");
    let anchors = host_anchors(dir.path());
    simulated_host(dir.path());
    let service = service_with(anchors.clone(), dir.path()).await;

    let mut native_config = ProviderInstanceConfig::new(
        ProviderInstanceId::parse("claude").expect("id"),
        DriverKind::Claude,
    );
    native_config.storage_layout = StorageLayout::NativePrimary;
    service
        .create_instance(native_config, None)
        .await
        .expect("native instance");

    let host = SimulatedVendorHost::new(anchors.home.clone());
    let error = service
        .prepare_official_oauth_login(request("claude"), &host)
        .await
        .expect_err("the machine's own slot must be refused");
    assert!(matches!(
        error,
        ProviderServiceError::NativePrimaryProtected { .. }
    ));
    assert!(
        host.materialized.lock().expect("lock").is_empty(),
        "nothing may be materialized for a refused native-primary target"
    );
}

#[tokio::test]
async fn a_driver_without_an_isolated_credential_format_is_refused() {
    let dir = tempfile::tempdir().expect("temp dir");
    let anchors = host_anchors(dir.path());
    let service = service_with(anchors.clone(), dir.path()).await;
    let host = SimulatedVendorHost::new(anchors.home.clone());

    let error = service
        .prepare_official_oauth_login(
            OAuthLoginRequest {
                instance_id: ProviderInstanceId::parse("opencode-work").expect("id"),
                driver: DriverKind::OpenCode,
                display_name: None,
            },
            &host,
        )
        .await
        .expect_err("an engine with no official OAuth overlay must be refused");
    assert!(error.to_string().contains("official OAuth"));
}

#[tokio::test]
async fn a_relogin_preserves_the_account_fields_the_user_configured() {
    let dir = tempfile::tempdir().expect("temp dir");
    let anchors = host_anchors(dir.path());
    simulated_host(dir.path());
    let service = service_with(anchors.clone(), dir.path()).await;
    service.register_adapter(Arc::new(FakeAdapter::new(DriverKind::Claude)));

    let host = SimulatedVendorHost::new(anchors.home.clone());
    let plan = service
        .prepare_official_oauth_login(request("claude-work"), &host)
        .await
        .expect("plan");
    let (url, credential) = service
        .authorize_official_oauth_login(&plan, &host, Duration::from_secs(5))
        .await
        .expect("authorized");
    service
        .probe_official_oauth_login(&plan, url, credential)
        .await
        .expect("first login");

    let mut edited = service
        .get_instance(&plan.instance_id)
        .await
        .expect("row")
        .config;
    edited.role_notes = Some("只跑重构".to_string());
    edited.default_model = Some("opus".to_string());
    service.update_instance(edited, None).await.expect("patch");

    let plan = service
        .prepare_official_oauth_login(request("claude-work"), &host)
        .await
        .expect("relogin plan");
    let (url, credential) = service
        .authorize_official_oauth_login(&plan, &host, Duration::from_secs(5))
        .await
        .expect("re-authorized");
    service
        .probe_official_oauth_login(&plan, url, credential)
        .await
        .expect("relogin probed");

    let reread = service.get_instance(&plan.instance_id).await.expect("row");
    assert_eq!(reread.config.role_notes.as_deref(), Some("只跑重构"));
    assert_eq!(reread.config.default_model.as_deref(), Some("opus"));
}

#[tokio::test]
async fn probe_official_oauth_login_skips_usage_refresh_for_manual_only_driver() {
    struct AntigravityOverlayHost(PathBuf);

    #[async_trait]
    impl OAuthLoginHost for AntigravityOverlayHost {
        fn materialize_overlay(&self, config: &ProviderInstanceConfig) -> Result<PathBuf, String> {
            let dir = self.0.join(config.instance_id.as_str());
            fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            Ok(dir)
        }

        async fn authorize(&self, plan: &OAuthLoginPlan) -> Result<Option<String>, String> {
            let token_path = plan.overlay_dir.join("antigravity-acp/acp_token.json");
            fs::create_dir_all(token_path.parent().expect("parent")).map_err(|e| e.to_string())?;
            fs::write(&token_path, br#"{"refresh_token":"ag-isolated"}"#)
                .map_err(|e| e.to_string())?;
            Ok(Some("https://vendor.example/antigravity".to_string()))
        }
    }

    let dir = tempfile::tempdir().expect("temp dir");
    let anchors = host_anchors(dir.path());
    let service = service_with(anchors.clone(), dir.path()).await;
    let adapter = Arc::new(FakeAdapter::new(DriverKind::Antigravity));
    adapter.set_usage(agent_contracts::UsageLimitsSnapshot {
        checked_at: chrono::Utc::now(),
        windows: Vec::new(),
        zero_spend_cap: None,
        unavailable_reason: None,
        unavailable_message: None,
        plan_label: None,
    });
    service.register_adapter(adapter.clone());

    let host = AntigravityOverlayHost(dir.path().join("overlays"));
    let plan = service
        .prepare_official_oauth_login(
            OAuthLoginRequest {
                instance_id: ProviderInstanceId::parse("ag-work").expect("id"),
                driver: DriverKind::Antigravity,
                display_name: Some("AG 工作号".to_string()),
            },
            &host,
        )
        .await
        .expect("plan");
    let (url, credential) = service
        .authorize_official_oauth_login(&plan, &host, Duration::from_secs(5))
        .await
        .expect("authorized");
    let outcome = service
        .probe_official_oauth_login(&plan, url, credential)
        .await
        .expect("probed");

    assert!(outcome.plan_label.is_none());
    assert_eq!(
        adapter.usage_reads(),
        0,
        "ManualOnly drivers must not be hit with an automatic usage read during OAuth login"
    );
}

#[test]
fn antigravity_oauth_login_pins_file_storage_and_oauth_personal_auth_method() {
    let host = BTreeMap::from([
        ("PATH".to_string(), "/usr/bin".to_string()),
        ("HOME".to_string(), "/Users/example".to_string()),
        ("GEMINI_API_KEY".to_string(), "host-gemini-key".to_string()),
        ("GOOGLE_API_KEY".to_string(), "host-google-key".to_string()),
        (
            "ANTIGRAVITY_CSRF_TOKEN".to_string(),
            "parent-csrf".to_string(),
        ),
        (
            "GEMINI_HOME".to_string(),
            "/Users/example/.gemini".to_string(),
        ),
    ]);

    let env = sanitized_environment(&host, &DriverKind::Antigravity, Path::new("/overlay/ag"));
    assert_eq!(
        env.get("GEMINI_HOME").map(String::as_str),
        Some("/overlay/ag")
    );
    assert_eq!(
        env.get("AGY_CLI_FORCE_FILE_TOKEN_STORAGE")
            .map(String::as_str),
        Some("1")
    );
    assert_eq!(
        env.get("AGY_ACP_FORCE_FILE_STORAGE").map(String::as_str),
        Some("1")
    );
    assert_eq!(
        env.get("AGY_CLI_DISABLE_AUTO_UPDATE").map(String::as_str),
        Some("true")
    );
    assert!(!env.contains_key("SSH_CONNECTION"));
    for withheld in ["GEMINI_API_KEY", "GOOGLE_API_KEY", "ANTIGRAVITY_CSRF_TOKEN"] {
        assert!(
            !env.contains_key(withheld),
            "{withheld} must be stripped from Antigravity login env"
        );
    }

    let config = build_config(&OAuthLoginRequest {
        instance_id: ProviderInstanceId::parse("ag-personal").expect("id"),
        driver: DriverKind::Antigravity,
        display_name: None,
    })
    .expect("build config");
    assert_eq!(config.auth_method.as_deref(), Some("oauth-personal"));
}

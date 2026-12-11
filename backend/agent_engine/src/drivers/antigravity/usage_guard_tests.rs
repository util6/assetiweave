//! The `ManualOnly` guard, proved at the driver seam.
//!
//! A real [`AntigravityDriver`] is wired to a counting [`AntigravityUsageTransport`] double, so
//! "zero upstream calls" is measured on the transport, not on a mock of the guard itself.

use std::{
    collections::BTreeMap,
    path::Path,
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    },
};

use agent_contracts::{
    DriverKind, PortablePath, ProviderAdapter, ProviderError, ProviderInstanceConfig,
    ProviderInstanceId, UsageRefreshTrigger,
};
use async_trait::async_trait;
use serde_json::json;

use super::{
    super::usage::{
        AntigravityAccessToken, AntigravityOAuthClient, AntigravityUsageReader,
        AntigravityUsageTransport,
    },
    *,
};

/// Counts every upstream touch. `total()` is the number the guard must keep at zero.
#[derive(Default)]
struct CountingUsageTransport {
    refreshes: AtomicUsize,
    summaries: AtomicUsize,
    models: AtomicUsize,
}

impl CountingUsageTransport {
    fn total(&self) -> usize {
        self.refreshes.load(Ordering::SeqCst)
            + self.summaries.load(Ordering::SeqCst)
            + self.models.load(Ordering::SeqCst)
    }
}

#[async_trait]
impl AntigravityUsageTransport for CountingUsageTransport {
    async fn refresh_access_token(
        &self,
        _client: &AntigravityOAuthClient,
    ) -> Result<AntigravityAccessToken, agent_contracts::ProviderError> {
        self.refreshes.fetch_add(1, Ordering::SeqCst);
        Ok(AntigravityAccessToken {
            access_token: "access-token".to_string(),
            expires_in_seconds: 3_600,
        })
    }

    async fn fetch_quota_summary(
        &self,
        _access_token: &str,
        _project_id: Option<&str>,
    ) -> Result<serde_json::Value, agent_contracts::ProviderError> {
        self.summaries.fetch_add(1, Ordering::SeqCst);
        Ok(json!({
            "buckets": [{
                "bucketId": "gemini-3-flash",
                "window": "5h",
                "remainingFraction": 0.25,
                "resetTime": "2026-11-26T18:00:00Z"
            }]
        }))
    }

    async fn fetch_available_models(
        &self,
        _access_token: &str,
        _project_id: Option<&str>,
    ) -> Result<serde_json::Value, agent_contracts::ProviderError> {
        self.models.fetch_add(1, Ordering::SeqCst);
        Ok(json!({}))
    }
}

struct NeverSpawnedFactory;

impl AntigravityTransportFactory for NeverSpawnedFactory {
    fn spawn(
        &self,
        _plan: &AntigravityLaunchPlan,
    ) -> Result<Arc<dyn AntigravityTransport>, ProviderError> {
        panic!("the quota guard must never reach a transport spawn");
    }
}

fn guard_config(root: &Path) -> ProviderInstanceConfig {
    let mut config = ProviderInstanceConfig::new(
        ProviderInstanceId::parse("antigravity-work").expect("instance"),
        DriverKind::Antigravity,
    );
    config.driver_config = Some(json!({ "auth_method": "oauth-personal" }));
    config.binary_override_path =
        Some(PortablePath::parse(root.join("agy").to_string_lossy()).expect("portable path"));
    config
}

fn guard_driver(root: &Path, transport: Arc<CountingUsageTransport>) -> AntigravityDriver {
    AntigravityDriver::new(
        root.join("state"),
        root.join("accounts"),
        AntigravityInstallation::new(root.join("managed")),
        Arc::new(NeverSpawnedFactory),
    )
    .with_native_home(root.join("native"))
    .with_platform(AntigravityPlatform::MacOs)
    .with_environment(BTreeMap::new())
    .with_usage_reader(AntigravityUsageReader::new(transport))
}

fn write_saved_sign_in(driver: &AntigravityDriver, config: &ProviderInstanceConfig) {
    let token = driver
        .instance_directories(config)
        .expect("directories")
        .token_path();
    std::fs::create_dir_all(token.parent().expect("token parent")).expect("create token dir");
    std::fs::write(
        &token,
        br#"{"client_id":"id","client_secret":"secret","refresh_token":"refresh"}"#,
    )
    .expect("write token");
}

#[tokio::test]
async fn automatic_refresh_performs_zero_antigravity_upstream_calls() {
    let temp = tempfile::tempdir().expect("tempdir");
    let transport = Arc::new(CountingUsageTransport::default());
    let driver = guard_driver(temp.path(), Arc::clone(&transport));
    let config = guard_config(temp.path());
    write_saved_sign_in(&driver, &config);

    let limits = driver
        .read_usage_limits_for(&config, UsageRefreshTrigger::Auto)
        .await
        .expect("guarded read");

    assert!(
        limits.is_none(),
        "an automatic flow must be refused, not answered from cache"
    );
    assert_eq!(
        transport.total(),
        0,
        "automatic refresh must make strictly zero upstream Antigravity calls"
    );
}

#[tokio::test]
async fn explicit_manual_refresh_performs_exactly_one_upstream_read() {
    let temp = tempfile::tempdir().expect("tempdir");
    let transport = Arc::new(CountingUsageTransport::default());
    let driver = guard_driver(temp.path(), Arc::clone(&transport));
    let config = guard_config(temp.path());
    write_saved_sign_in(&driver, &config);

    let limits = driver
        .read_usage_limits_for(&config, UsageRefreshTrigger::Manual)
        .await
        .expect("manual read")
        .expect("manual read returns a snapshot");

    assert_eq!(limits.windows.len(), 1);
    assert_eq!(transport.summaries.load(Ordering::SeqCst), 1);
    assert_eq!(transport.refreshes.load(Ordering::SeqCst), 1);
    assert_eq!(
        transport.models.load(Ordering::SeqCst),
        0,
        "a non-empty summary must not fall through to the model catalog"
    );
}

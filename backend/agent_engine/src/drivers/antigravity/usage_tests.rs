use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};

use agent_contracts::{ProviderInstanceId, StorageLayout};
use chrono::TimeZone as _;
use serde_json::json;

use super::{
    super::{
        config::{AntigravityAuthConfig, AntigravityAuthMethod},
        platform::AntigravityPlatform,
        profile::prepare_profile,
        storage::resolve_instance_directories,
    },
    *,
};

fn now() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 11, 26, 12, 0, 0)
        .single()
        .expect("time")
}

fn profile(root: &std::path::Path) -> AntigravityProfile {
    let directories = resolve_instance_directories(
        root,
        &root.join("accounts"),
        &root.join("native"),
        &ProviderInstanceId::parse("usage").expect("id"),
        StorageLayout::AuthOverlay,
    )
    .expect("directories");
    prepare_profile(
        &directories,
        &AntigravityAuthConfig::personal(),
        AntigravityPlatform::MacOs,
    )
    .expect("profile")
}

#[derive(Default)]
struct FakeTransport {
    refresh_calls: AtomicUsize,
    summary: Option<serde_json::Value>,
    models: Option<serde_json::Value>,
    refresh_fails: bool,
}

#[async_trait]
impl AntigravityUsageTransport for FakeTransport {
    async fn refresh_access_token(
        &self,
        _client: &AntigravityOAuthClient,
    ) -> Result<AntigravityAccessToken, ProviderError> {
        self.refresh_calls.fetch_add(1, Ordering::SeqCst);
        if self.refresh_fails {
            return Err(ProviderError::AuthRequired {
                message: "refresh failed".to_string(),
                requires_sign_in: true,
            });
        }
        Ok(AntigravityAccessToken {
            access_token: "access".to_string(),
            expires_in_seconds: 3_600,
        })
    }

    async fn fetch_quota_summary(
        &self,
        _access_token: &str,
        _project_id: Option<&str>,
    ) -> Result<serde_json::Value, ProviderError> {
        self.summary.clone().ok_or_else(|| ProviderError::Other {
            message: "summary failed".to_string(),
            retryable: true,
        })
    }

    async fn fetch_available_models(
        &self,
        _access_token: &str,
        _project_id: Option<&str>,
    ) -> Result<serde_json::Value, ProviderError> {
        self.models.clone().ok_or_else(|| ProviderError::Other {
            message: "models failed".to_string(),
            retryable: true,
        })
    }
}

#[test]
fn summary_buckets_become_typed_windows_and_skip_disabled_and_untouched_resets() {
    let requested_at = now();
    let untouched_reset = (requested_at + Duration::minutes(7 * 24 * 60)).to_rfc3339();
    let response = json!({
        "groups": [
            { "buckets": [
                { "bucketId": "gemini-5h", "remainingFraction": 0.25, "resetTime": "2026-11-26T18:00:00Z", "window": "5h" },
                { "bucketId": "gemini-weekly", "remainingFraction": 1.0, "resetTime": untouched_reset, "window": "weekly" },
                { "bucketId": "gemini-argon-5h", "remainingFraction": 0.5, "window": "5h" },
                { "bucketId": "gemini-carbon-weekly", "remainingFraction": 0.9, "window": "weekly" },
                { "bucketId": "3p-5h", "remainingFraction": 0.0, "window": "5h", "disabled": true }
            ] }
        ]
    });
    let windows = summary_windows(&response, requested_at);
    assert_eq!(windows.len(), 4);
    let session = windows
        .iter()
        .find(|window| window.id == "gemini-5h")
        .expect("session");
    assert_eq!(session.kind, UsageWindowKind::Session);
    assert_eq!(session.label, "Gemini · 5-hour");
    assert!((session.used_percent - 75.0).abs() < f64::EPSILON);
    assert_eq!(
        session.resets_at,
        Some(
            Utc.with_ymd_and_hms(2026, 11, 26, 18, 0, 0)
                .single()
                .expect("reset")
        )
    );
    assert_eq!(session.window_duration_mins, Some(300));

    let weekly = windows
        .iter()
        .find(|window| window.id == "gemini-weekly")
        .expect("weekly");
    assert_eq!(weekly.kind, UsageWindowKind::Weekly);
    assert_eq!(weekly.resets_at, None);
    assert_eq!(weekly.window_duration_mins, Some(10_080));

    assert!(windows
        .iter()
        .any(|window| window.id == "gemini-argon-5h" && window.label.starts_with("Gemini Argon")));
    assert!(windows.iter().any(|window| {
        window.id == "gemini-carbon-weekly" && window.label.starts_with("Gemini Carbon")
    }));
    assert!(!windows.iter().any(|window| window.id == "3p-5h"));
}

#[test]
fn root_buckets_and_three_p_buckets_use_their_families() {
    let response = json!({
        "buckets": [
            { "bucketId": "3p-5h", "remainingFraction": 0.4, "window": "5h" },
            { "bucketId": "custom-bucket", "remainingFraction": 0.1, "displayName": "Custom" }
        ]
    });
    let windows = summary_windows(&response, now());
    assert_eq!(windows.len(), 2);
    assert!(windows
        .iter()
        .any(|window| window.id == "3p-5h" && window.label.starts_with("Claude & GPT")));
    assert!(windows
        .iter()
        .any(|window| window.id == "custom-bucket" && window.kind == UsageWindowKind::Other));
}

#[test]
fn model_quotas_fall_back_and_keep_the_most_used_window() {
    let response = json!({
        "models": {
            "gemini-3-pro": {
                "modelProvider": "MODEL_PROVIDER_GOOGLE",
                "quotaInfo": { "remainingFraction": 0.8, "resetTime": "2026-11-26T18:00:00Z" },
                "weeklyQuotaInfo": { "remainingFraction": 0.6 }
            },
            "gemini-3-flash": { "quotaInfo": { "remainingFraction": 0.9 } },
            "claude-sonnet": {
                "modelProvider": "MODEL_PROVIDER_ANTHROPIC",
                "quotaInfo": { "remainingFraction": 0.3 }
            },
            "gpt-5": {
                "modelProvider": "MODEL_PROVIDER_OPENAI",
                "weeklyQuotaInfo": { "remainingFraction": 0.5 }
            },
            "custom": {
                "modelProvider": "MODEL_PROVIDER_OTHER",
                "quotaInfo": { "remainingFraction": 0.1 }
            }
        }
    });
    let windows = model_windows(&response);
    assert_eq!(windows.len(), 4);
    let gemini = windows
        .iter()
        .find(|window| window.id == "gemini-quota")
        .expect("gemini");
    assert!((gemini.used_percent - 20.0).abs() < 1e-9);
    assert_eq!(gemini.kind, UsageWindowKind::Other);
    assert!(
        (windows
            .iter()
            .find(|window| window.id == "gemini-weekly")
            .expect("weekly")
            .used_percent
            - 40.0)
            .abs()
            < 1e-9
    );
    assert!(
        (windows
            .iter()
            .find(|window| window.id == "claude-quota")
            .expect("claude")
            .used_percent
            - 70.0)
            .abs()
            < 1e-9
    );
    assert_eq!(
        windows
            .iter()
            .find(|window| window.id == "gpt-weekly")
            .expect("gpt")
            .kind,
        UsageWindowKind::Weekly
    );
    assert!(!windows.iter().any(|window| window.id.starts_with("custom")));
}

#[tokio::test]
async fn oauth_token_refreshes_and_reads_the_summary() {
    let root = tempfile::tempdir().expect("tempdir");
    let profile = profile(root.path());
    std::fs::write(
        &profile.token_path,
        serde_json::to_vec(&json!({
            "client_id": "client",
            "client_secret": "secret",
            "refresh_token": "refresh",
            "project_id": "project"
        }))
        .expect("token"),
    )
    .expect("write token");
    let transport = Arc::new(FakeTransport {
        summary: Some(json!({
            "buckets": [{ "bucketId": "gemini-5h", "remainingFraction": 0.5, "window": "5h" }]
        })),
        ..FakeTransport::default()
    });
    let reader = AntigravityUsageReader::new(transport.clone());
    let snapshot = reader
        .read(&profile, AntigravityAuthMethod::OAuthPersonal, now())
        .await;
    assert_eq!(transport.refresh_calls.load(Ordering::SeqCst), 1);
    assert_eq!(snapshot.checked_at, now());
    assert_eq!(snapshot.unavailable_reason, None);
    assert_eq!(snapshot.windows.len(), 1);
    assert_eq!(snapshot.windows[0].id, "gemini-5h");
}

#[tokio::test]
async fn cli_token_is_used_without_a_refresh() {
    let root = tempfile::tempdir().expect("tempdir");
    let profile = profile(root.path());
    std::fs::write(
        &profile.cli_token_path,
        serde_json::to_vec(&json!({
            "token": {
                "access_token": "cli-access",
                "refresh_token": "cli-refresh",
                "expiry": "2026-11-26T13:00:00Z"
            }
        }))
        .expect("token"),
    )
    .expect("write token");
    let transport = Arc::new(FakeTransport {
        models: Some(json!({
            "models": { "gemini-3-pro": { "quotaInfo": { "remainingFraction": 0.7 } } }
        })),
        ..FakeTransport::default()
    });
    let reader = AntigravityUsageReader::new(transport.clone());
    let snapshot = reader
        .read(&profile, AntigravityAuthMethod::OAuthPersonal, now())
        .await;
    assert_eq!(transport.refresh_calls.load(Ordering::SeqCst), 0);
    assert_eq!(snapshot.windows.len(), 1);
    assert_eq!(snapshot.windows[0].id, "gemini-quota");
}

#[tokio::test]
async fn missing_or_unsupported_sign_in_reports_a_clear_reason() {
    let root = tempfile::tempdir().expect("tempdir");
    let profile = profile(root.path());
    let reader = AntigravityUsageReader::new(Arc::new(FakeTransport::default()));
    let snapshot = reader
        .read(&profile, AntigravityAuthMethod::OAuthPersonal, now())
        .await;
    assert_eq!(
        snapshot.unavailable_reason,
        Some(UsageUnavailableReason::Unsupported)
    );
    assert!(snapshot
        .unavailable_message
        .as_deref()
        .is_some_and(|message| message.contains("Sign in with Google")));

    let unsupported = reader
        .read(&profile, AntigravityAuthMethod::GeminiApiKey, now())
        .await;
    assert_eq!(
        unsupported.unavailable_reason,
        Some(UsageUnavailableReason::Unsupported)
    );
}

#[tokio::test]
async fn expired_cli_tokens_and_refresh_failures_are_probe_failures() {
    let root = tempfile::tempdir().expect("tempdir");
    let profile = profile(root.path());
    std::fs::write(
        &profile.cli_token_path,
        serde_json::to_vec(&json!({
            "token": { "access_token": "old", "expiry": "2026-11-26T12:00:00Z" }
        }))
        .expect("token"),
    )
    .expect("write token");
    let reader = AntigravityUsageReader::new(Arc::new(FakeTransport::default()));
    let snapshot = reader
        .read(&profile, AntigravityAuthMethod::OAuthPersonal, now())
        .await;
    assert_eq!(
        snapshot.unavailable_reason,
        Some(UsageUnavailableReason::ProbeFailed)
    );
    assert!(snapshot
        .unavailable_message
        .as_deref()
        .is_some_and(|message| message.contains("expired")));

    std::fs::remove_file(&profile.cli_token_path).expect("remove cli");
    std::fs::write(
        &profile.token_path,
        serde_json::to_vec(&json!({
            "client_id": "client",
            "client_secret": "secret",
            "refresh_token": "refresh"
        }))
        .expect("token"),
    )
    .expect("write token");
    let reader = AntigravityUsageReader::new(Arc::new(FakeTransport {
        refresh_fails: true,
        ..FakeTransport::default()
    }));
    let snapshot = reader
        .read(&profile, AntigravityAuthMethod::OAuthPersonal, now())
        .await;
    assert_eq!(
        snapshot.unavailable_reason,
        Some(UsageUnavailableReason::ProbeFailed)
    );
    assert!(snapshot
        .unavailable_message
        .as_deref()
        .is_some_and(|message| message.contains("refresh")));
}

#[tokio::test]
async fn a_transport_without_quota_data_reports_a_probe_failure() {
    let root = tempfile::tempdir().expect("tempdir");
    let profile = profile(root.path());
    std::fs::write(
        &profile.token_path,
        serde_json::to_vec(&json!({
            "client_id": "client",
            "client_secret": "secret",
            "refresh_token": "refresh"
        }))
        .expect("token"),
    )
    .expect("write token");
    let reader = AntigravityUsageReader::new(Arc::new(FakeTransport::default()));
    let snapshot = reader
        .read(&profile, AntigravityAuthMethod::OAuthPersonal, now())
        .await;
    assert_eq!(
        snapshot.unavailable_reason,
        Some(UsageUnavailableReason::ProbeFailed)
    );
    assert!(snapshot
        .unavailable_message
        .as_deref()
        .is_some_and(|message| message.contains("usable quota")));
}

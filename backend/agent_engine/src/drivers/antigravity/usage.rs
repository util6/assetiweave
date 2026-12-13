//! Antigravity usage-limit reader.
//!
//! The driver owns parsing and classification; HTTP/token refresh stays behind
//! [`AntigravityUsageTransport`] so the engine remains free of network dependencies. Every
//! failure still produces a structured [`UsageLimitsSnapshot`] instead of an error, matching the
//! control-plane's "status is always readable" contract.

use std::{collections::BTreeMap, path::Path, sync::Arc};

use agent_contracts::ProviderError;
use agent_contracts::{
    UsageLimitWindow, UsageLimitsSnapshot, UsageUnavailableReason, UsageWindowKind,
};
use async_trait::async_trait;
use chrono::{DateTime, Duration, Utc};
use serde::Deserialize;

use super::{config::AntigravityAuthMethod, profile::AntigravityProfile};

/// OAuth client stored by the ACP runtime in `acp_token.json`.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq)]
pub struct AntigravityOAuthClient {
    pub client_id: String,
    pub client_secret: String,
    pub refresh_token: String,
    #[serde(default)]
    pub project_id: Option<String>,
}

/// File-based token written by the 1.5 CLI when the keyring is bypassed.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq)]
pub struct AntigravityCliTokenFile {
    pub token: AntigravityCliToken,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq)]
pub struct AntigravityCliToken {
    pub access_token: String,
    #[serde(default)]
    pub refresh_token: Option<String>,
    #[serde(default)]
    pub expiry: Option<String>,
}

/// Short-lived access token returned by a refresh.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AntigravityAccessToken {
    pub access_token: String,
    pub expires_in_seconds: u64,
}

/// Network seam used by the usage reader.
#[async_trait]
pub trait AntigravityUsageTransport: Send + Sync {
    /// Exchanges a stored refresh token for a fresh access token.
    async fn refresh_access_token(
        &self,
        client: &AntigravityOAuthClient,
    ) -> Result<AntigravityAccessToken, ProviderError>;

    /// Calls `retrieveUserQuotaSummary`.
    async fn fetch_quota_summary(
        &self,
        access_token: &str,
        project_id: Option<&str>,
    ) -> Result<serde_json::Value, ProviderError>;

    /// Calls `fetchAvailableModels`, used when the summary is empty on older accounts.
    async fn fetch_available_models(
        &self,
        access_token: &str,
        project_id: Option<&str>,
    ) -> Result<serde_json::Value, ProviderError>;
}

/// Reads and structures per-account usage limits.
#[derive(Clone)]
pub struct AntigravityUsageReader {
    transport: Arc<dyn AntigravityUsageTransport>,
}

impl std::fmt::Debug for AntigravityUsageReader {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("AntigravityUsageReader")
            .finish_non_exhaustive()
    }
}

fn unavailable(
    reason: UsageUnavailableReason,
    message: Option<impl Into<String>>,
    checked_at: DateTime<Utc>,
) -> UsageLimitsSnapshot {
    UsageLimitsSnapshot {
        checked_at,
        windows: Vec::new(),
        zero_spend_cap: None,
        unavailable_reason: Some(reason),
        unavailable_message: message.map(Into::into),
        plan_label: None,
    }
}

fn read_json_file<T: for<'de> Deserialize<'de>>(path: &Path) -> Option<T> {
    let bytes = std::fs::read(path).ok()?;
    serde_json::from_slice(&bytes).ok()
}

#[derive(Clone, Debug)]
enum LoadedToken {
    OAuth(AntigravityOAuthClient),
    Cli(AntigravityCliToken),
}

fn load_token(
    profile: &AntigravityProfile,
    auth_method: AntigravityAuthMethod,
    now: DateTime<Utc>,
) -> Result<LoadedToken, UsageLimitsSnapshot> {
    if !auth_method.supports_usage_query() {
        return Err(unavailable(
            UsageUnavailableReason::Unsupported,
            Some("Usage limits are available only for Google sign-in accounts."),
            now,
        ));
    }
    if profile.token_path.is_file() {
        return read_json_file::<AntigravityOAuthClient>(&profile.token_path)
            .map(LoadedToken::OAuth)
            .ok_or_else(|| {
                unavailable(
                    UsageUnavailableReason::ProbeFailed,
                    Some("Antigravity's saved OAuth client could not be read."),
                    now,
                )
            });
    }
    if profile.cli_token_path.is_file() {
        let token = read_json_file::<AntigravityCliTokenFile>(&profile.cli_token_path)
            .map(|file| file.token)
            .ok_or_else(|| {
                unavailable(
                    UsageUnavailableReason::ProbeFailed,
                    Some("Antigravity's saved sign-in could not be read."),
                    now,
                )
            })?;
        let expired = token
            .expiry
            .as_deref()
            .and_then(|expiry| DateTime::parse_from_rfc3339(expiry).ok())
            .is_none_or(|expiry| expiry.with_timezone(&Utc) <= now + Duration::seconds(60));
        if expired {
            return Err(unavailable(
                UsageUnavailableReason::ProbeFailed,
                Some(
                    "Antigravity's saved sign-in has expired. Start an Antigravity turn to renew it, then refresh limits.",
                ),
                now,
            ));
        }
        return Ok(LoadedToken::Cli(token));
    }
    Err(unavailable(
        UsageUnavailableReason::Unsupported,
        Some("Sign in with Google to see Antigravity limits."),
        now,
    ))
}

impl AntigravityUsageReader {
    /// Creates a reader over a network transport.
    pub fn new(transport: Arc<dyn AntigravityUsageTransport>) -> Self {
        Self { transport }
    }

    /// Reads usage limits for a profile, returning an unavailable snapshot on any failure.
    pub async fn read(
        &self,
        profile: &AntigravityProfile,
        auth_method: AntigravityAuthMethod,
        now: DateTime<Utc>,
    ) -> UsageLimitsSnapshot {
        let token = match load_token(profile, auth_method, now) {
            Ok(token) => token,
            Err(snapshot) => return snapshot,
        };
        let (access_token, project_id) = match token {
            LoadedToken::Cli(token) => (token.access_token, None),
            LoadedToken::OAuth(client) => {
                match self.transport.refresh_access_token(&client).await {
                    Ok(token) => (token.access_token, client.project_id),
                    Err(_) => {
                        return unavailable(
                            UsageUnavailableReason::ProbeFailed,
                            Some("Could not refresh the Antigravity sign-in. Sign in again."),
                            now,
                        );
                    }
                }
            }
        };
        let requested_at = now;
        let summary = self
            .transport
            .fetch_quota_summary(&access_token, project_id.as_deref())
            .await;
        let windows = summary
            .as_ref()
            .map(|response| summary_windows(response, requested_at))
            .unwrap_or_default();
        let windows = if windows.is_empty() {
            self.transport
                .fetch_available_models(&access_token, project_id.as_deref())
                .await
                .map(|response| model_windows(&response))
                .unwrap_or_default()
        } else {
            windows
        };
        if windows.is_empty() {
            return unavailable(
                UsageUnavailableReason::ProbeFailed,
                Some("Antigravity did not return usable quota information."),
                now,
            );
        }
        UsageLimitsSnapshot {
            checked_at: now,
            windows,
            zero_spend_cap: None,
            unavailable_reason: None,
            unavailable_message: None,
            plan_label: None,
        }
    }
}

fn number(value: Option<&serde_json::Value>) -> Option<f64> {
    value
        .and_then(|value| value.as_f64())
        .filter(|value| value.is_finite())
}

fn text(value: Option<&serde_json::Value>) -> Option<String> {
    value
        .and_then(|value| value.as_str())
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
}

fn reset_at(value: Option<&serde_json::Value>) -> Option<DateTime<Utc>> {
    let raw = value?.as_str()?;
    DateTime::parse_from_rfc3339(raw)
        .ok()
        .map(|parsed| parsed.with_timezone(&Utc))
}

fn quota_window(
    id: &str,
    label: String,
    quota: &serde_json::Value,
    kind: UsageWindowKind,
    window_duration_mins: Option<u32>,
    reset_time: Option<DateTime<Utc>>,
) -> Option<UsageLimitWindow> {
    let remaining = number(quota.get("remainingFraction"))?.clamp(0.0, 1.0);
    if id.trim().is_empty() {
        return None;
    }
    Some(UsageLimitWindow {
        id: id.to_string(),
        kind,
        label,
        model_ids: Vec::new(),
        used_percent: (1.0 - remaining) * 100.0,
        resets_at: reset_time,
        window_duration_mins,
    })
}

const SUMMARY_WINDOWS: &[(&str, u32)] = &[("5h", 5 * 60), ("weekly", 7 * 24 * 60)];

fn summary_window_minutes(window: Option<&str>) -> Option<u32> {
    SUMMARY_WINDOWS
        .iter()
        .find(|(name, _)| Some(*name) == window)
        .map(|(_, minutes)| *minutes)
}

/// Returns true when an untouched bucket reports a rolling full-window reset.
fn untouched_summary_reset(
    quota: &serde_json::Value,
    window_minutes: Option<u32>,
    requested_at: DateTime<Utc>,
) -> bool {
    let Some(window_minutes) = window_minutes else {
        return false;
    };
    let Some(reset) = reset_at(quota.get("resetTime")) else {
        return false;
    };
    let expected = requested_at + Duration::minutes(i64::from(window_minutes));
    number(quota.get("remainingFraction")) == Some(1.0)
        && quota.get("description").is_none()
        && (reset - expected).num_seconds().abs() <= 60
}

fn bucket_family(bucket_id: &str, group_name: Option<&str>) -> String {
    if bucket_id.starts_with("gemini-argon-") {
        group_name.unwrap_or("Gemini Argon").to_string()
    } else if bucket_id.starts_with("gemini-carbon-") {
        group_name.unwrap_or("Gemini Carbon").to_string()
    } else if bucket_id.starts_with("gemini-") {
        "Gemini".to_string()
    } else if bucket_id.starts_with("3p-") {
        "Claude & GPT (shared)".to_string()
    } else {
        group_name.unwrap_or(bucket_id).to_string()
    }
}

/// Parses `retrieveUserQuotaSummary` buckets into quota windows.
pub fn summary_windows(
    response: &serde_json::Value,
    requested_at: DateTime<Utc>,
) -> Vec<UsageLimitWindow> {
    let mut windows: BTreeMap<String, UsageLimitWindow> = BTreeMap::new();
    let groups_have_buckets = response
        .get("groups")
        .and_then(|groups| groups.as_array())
        .is_some_and(|groups| {
            groups.iter().any(|group| {
                group
                    .get("buckets")
                    .and_then(|buckets| buckets.as_array())
                    .is_some_and(|buckets| !buckets.is_empty())
            })
        });
    let groups: Vec<Option<&serde_json::Value>> = if groups_have_buckets {
        response
            .get("groups")
            .and_then(|groups| groups.as_array())
            .map(|groups| groups.iter().map(Some).collect())
            .unwrap_or_default()
    } else {
        vec![None]
    };
    for group in groups {
        let group_name = group.and_then(|group| text(group.get("displayName")));
        let buckets = group
            .and_then(|group| group.get("buckets"))
            .or_else(|| response.get("buckets"))
            .and_then(|buckets| buckets.as_array());
        let Some(buckets) = buckets else {
            continue;
        };
        for bucket in buckets {
            if bucket.get("disabled").and_then(|value| value.as_bool()) == Some(true) {
                continue;
            }
            let Some(bucket_id) = text(bucket.get("bucketId")) else {
                continue;
            };
            let window_name = text(bucket.get("window"));
            let window_minutes = summary_window_minutes(window_name.as_deref());
            let (kind, suffix) = match window_name.as_deref() {
                Some("weekly") => (UsageWindowKind::Weekly, "Weekly"),
                Some("5h") => (UsageWindowKind::Session, "5-hour"),
                _ => (
                    UsageWindowKind::Other,
                    bucket
                        .get("displayName")
                        .and_then(|value| value.as_str())
                        .unwrap_or("Quota"),
                ),
            };
            let family = bucket_family(&bucket_id, group_name.as_deref());
            let resets_at = if untouched_summary_reset(bucket, window_minutes, requested_at) {
                None
            } else {
                reset_at(bucket.get("resetTime"))
            };
            if let Some(window) = quota_window(
                &bucket_id,
                format!("{family} · {suffix}"),
                bucket,
                kind,
                window_minutes,
                resets_at,
            ) {
                windows.entry(window.id.clone()).or_insert(window);
            }
        }
    }
    windows.into_values().collect()
}

fn model_family(model_id: &str, provider: Option<&str>) -> Option<&'static str> {
    if provider == Some("MODEL_PROVIDER_GOOGLE") || model_id.starts_with("gemini-") {
        Some("Gemini")
    } else if provider == Some("MODEL_PROVIDER_ANTHROPIC") || model_id.starts_with("claude-") {
        Some("Claude")
    } else if provider == Some("MODEL_PROVIDER_OPENAI") || model_id.starts_with("gpt-") {
        Some("GPT")
    } else {
        None
    }
}

/// Parses `fetchAvailableModels` quotas, used for older accounts without a summary.
pub fn model_windows(response: &serde_json::Value) -> Vec<UsageLimitWindow> {
    let mut windows: BTreeMap<String, UsageLimitWindow> = BTreeMap::new();
    let Some(models) = response.get("models").and_then(|models| models.as_object()) else {
        return Vec::new();
    };
    for (model_id, model) in models {
        let Some(family) = model_family(model_id, text(model.get("modelProvider")).as_deref())
        else {
            continue;
        };
        for (suffix, field, kind, minutes) in [
            ("quota", "quotaInfo", UsageWindowKind::Other, None),
            (
                "weekly",
                "weeklyQuotaInfo",
                UsageWindowKind::Weekly,
                Some(7 * 24 * 60),
            ),
        ] {
            let Some(quota) = model.get(field) else {
                continue;
            };
            let id = format!("{}-{suffix}", family.to_lowercase());
            let label = format!(
                "{family} · {}",
                if suffix == "weekly" {
                    "Weekly"
                } else {
                    "Reported quota"
                }
            );
            let Some(window) = quota_window(
                &id,
                label,
                quota,
                kind,
                minutes,
                reset_at(quota.get("resetTime")),
            ) else {
                continue;
            };
            match windows.get(&id) {
                Some(previous) if previous.used_percent >= window.used_percent => {}
                _ => {
                    windows.insert(id, window);
                }
            }
        }
    }
    windows.into_values().collect()
}

#[cfg(test)]
#[path = "usage_tests.rs"]
mod tests;

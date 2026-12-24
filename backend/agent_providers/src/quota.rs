//! HTTP quota sources and multi-account usage aggregation.

use agent_contracts::{
    DriverKind, ProviderInstanceId, UsageLimitWindow, UsageLimitsSnapshot, UsageWindowKind,
};
use chrono::{DateTime, Utc};
use serde::Deserialize;

use crate::{domain::ProviderQuotaSource, error::ProviderServiceError};

/// One account's cached usage snapshot, optionally labelled with a plan type.
#[derive(Clone, Debug)]
pub struct UsageAccount {
    pub instance_id: ProviderInstanceId,
    pub display_name: Option<String>,
    pub driver: DriverKind,
    pub plan: Option<String>,
    pub limits: UsageLimitsSnapshot,
}

#[derive(Clone, Debug)]
pub struct ProviderUsagePoolMember {
    pub instance_id: ProviderInstanceId,
    pub display_name: Option<String>,
    pub used_percent: f64,
    pub remaining_percent: f64,
    pub resets_at: Option<DateTime<Utc>>,
    pub refill_percent: f64,
}

#[derive(Clone, Debug)]
pub struct ProviderUsagePool {
    pub id: String,
    pub kind: UsageWindowKind,
    pub label: String,
    pub used_percent: u8,
    pub remaining_percent: u8,
    pub members: Vec<ProviderUsagePoolMember>,
}

#[derive(Clone, Debug)]
pub struct ProviderUsageAggregate {
    pub accounts: Vec<UsageAccount>,
    pub pools: Vec<ProviderUsagePool>,
}

/// Fetches user-configured HTTP quota endpoints and normalizes the payload.
#[derive(Clone, Debug)]
pub struct HttpQuotaClient {
    client: reqwest::Client,
}

impl Default for HttpQuotaClient {
    fn default() -> Self {
        Self::new()
    }
}

impl HttpQuotaClient {
    pub fn new() -> Self {
        Self {
            client: reqwest::Client::builder()
                .timeout(std::time::Duration::from_secs(10))
                .build()
                .unwrap_or_default(),
        }
    }

    pub async fn fetch(
        &self,
        source: &ProviderQuotaSource,
    ) -> Result<UsageLimitsSnapshot, ProviderServiceError> {
        let url = reqwest::Url::parse(source.endpoint.trim()).map_err(|error| {
            ProviderServiceError::invalid(format!("invalid HTTP quota endpoint: {error}"))
        })?;
        if !matches!(url.scheme(), "http" | "https") {
            return Err(ProviderServiceError::invalid(
                "HTTP quota endpoint must use http or https",
            ));
        }

        let response = self.client.get(url).send().await?;
        let status = response.status();
        let body = response.text().await?;
        if !status.is_success() {
            return Err(ProviderServiceError::QuotaHttpStatus {
                status: status.as_u16(),
                message: truncate(&body, 512),
            });
        }

        let payload: QuotaResponse = serde_json::from_str(&body).map_err(|error| {
            ProviderServiceError::invalid(format!("invalid HTTP quota payload: {error}"))
        })?;
        let mut snapshot = payload.into_snapshot();
        for window in &snapshot.windows {
            window.validate()?;
        }
        if snapshot.checked_at == DateTime::<Utc>::UNIX_EPOCH {
            snapshot.checked_at = Utc::now();
        }
        Ok(snapshot)
    }
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum QuotaResponse {
    Snapshot(UsageLimitsSnapshot),
    Windows {
        #[serde(default)]
        checked_at: Option<DateTime<Utc>>,
        #[serde(default)]
        windows: Vec<UsageLimitWindow>,
        #[serde(default)]
        zero_spend_cap: Option<bool>,
    },
}

impl QuotaResponse {
    fn into_snapshot(self) -> UsageLimitsSnapshot {
        match self {
            Self::Snapshot(snapshot) => snapshot,
            Self::Windows {
                checked_at,
                windows,
                zero_spend_cap,
            } => UsageLimitsSnapshot {
                checked_at: checked_at.unwrap_or_else(Utc::now),
                windows,
                zero_spend_cap,
                unavailable_reason: None,
                unavailable_message: None,
                plan_label: None,
            },
        }
    }
}

fn truncate(raw: &str, max: usize) -> String {
    if raw.len() <= max {
        raw.to_string()
    } else {
        raw.chars().take(max).collect()
    }
}

/// Aggregates account quotas using T3-compatible pooling rules.
#[derive(Clone, Copy, Debug, Default)]
pub struct UsageAggregator;

impl UsageAggregator {
    pub fn aggregate(
        &self,
        mut accounts: Vec<UsageAccount>,
        now: DateTime<Utc>,
    ) -> ProviderUsageAggregate {
        accounts.sort_by(|left, right| {
            driver_rank(&left.driver)
                .cmp(&driver_rank(&right.driver))
                .then_with(|| account_name(left).cmp(&account_name(right)))
                .then_with(|| left.instance_id.cmp(&right.instance_id))
        });

        let mut groups: Vec<(String, Vec<PoolMember>)> = Vec::new();
        for account in &accounts {
            for reported in &account.limits.windows {
                let member = pool_member(account, reported, now);
                let mut key = pool_key(&account.driver, &member.window);
                let already_member = groups
                    .iter()
                    .find(|(group_key, _)| group_key == &key)
                    .is_some_and(|(_, members)| {
                        members
                            .iter()
                            .any(|existing| existing.account_id == account.instance_id)
                    });
                if already_member {
                    key = format!("{}:{}", kind_wire(member.window.kind), member.window.id);
                }
                match groups.iter_mut().find(|(group_key, _)| group_key == &key) {
                    Some((_, members)) => members.push(member),
                    None => groups.push((key, vec![member])),
                }
            }
        }

        let mut pools: Vec<ProviderUsagePool> = groups
            .into_iter()
            .map(|(key, members)| build_pool(key, members))
            .collect();
        pools.sort_by(|left, right| {
            kind_rank(left.kind)
                .cmp(&kind_rank(right.kind))
                .then_with(|| left.id.cmp(&right.id))
        });

        ProviderUsageAggregate { accounts, pools }
    }
}

#[derive(Clone, Debug)]
struct PoolMember {
    account_id: ProviderInstanceId,
    display_name: Option<String>,
    driver: DriverKind,
    plan: Option<String>,
    window: UsageLimitWindow,
    refill_percent: f64,
}

fn pool_member(
    account: &UsageAccount,
    reported: &UsageLimitWindow,
    now: DateTime<Utc>,
) -> PoolMember {
    let spent_weekly = if reported.kind == UsageWindowKind::Session {
        account.limits.windows.iter().find(|window| {
            window.used_percent >= 100.0
                && match account.driver {
                    DriverKind::Claude => window.id == "seven_day",
                    DriverKind::Codex => window.kind == UsageWindowKind::Weekly,
                    _ => window.kind == UsageWindowKind::Weekly,
                }
        })
    } else {
        None
    };

    if let Some(spent_weekly) = spent_weekly {
        let cutoff = now.max(account.limits.checked_at);
        let mut resets_at = None;
        let mut refill_percent = 0.0;
        if let (Some(weekly_reset), Some(session_reset)) =
            (spent_weekly.resets_at, reported.resets_at)
        {
            if weekly_reset > cutoff && session_reset > cutoff {
                if session_reset <= weekly_reset {
                    resets_at = Some(weekly_reset);
                    refill_percent = 100.0;
                } else if reported.used_percent >= 100.0 {
                    resets_at = Some(session_reset);
                    refill_percent = 100.0;
                } else {
                    resets_at = Some(weekly_reset);
                    refill_percent = 100.0 - reported.used_percent.clamp(0.0, 100.0);
                }
            }
        }
        let mut window = reported.clone();
        window.used_percent = 100.0;
        window.resets_at = resets_at;
        window.window_duration_mins = None;
        return PoolMember {
            account_id: account.instance_id.clone(),
            display_name: account.display_name.clone(),
            driver: account.driver.clone(),
            plan: account.plan.clone(),
            window,
            refill_percent,
        };
    }

    PoolMember {
        account_id: account.instance_id.clone(),
        display_name: account.display_name.clone(),
        driver: account.driver.clone(),
        plan: account.plan.clone(),
        window: reported.clone(),
        refill_percent: reported.used_percent,
    }
}

fn build_pool(key: String, members: Vec<PoolMember>) -> ProviderUsagePool {
    let capacities: Vec<Option<f64>> = members.iter().map(plan_capacity).collect();
    let weights: Vec<f64> = if capacities.iter().all(Option::is_some) {
        capacities.iter().filter_map(|value| *value).collect()
    } else {
        vec![1.0; members.len()]
    };
    let total_weight: f64 = weights.iter().sum::<f64>().max(f64::EPSILON);
    let used: f64 = members
        .iter()
        .zip(weights.iter())
        .map(|(member, weight)| member.window.used_percent * weight)
        .sum::<f64>()
        / total_weight;
    let first = members
        .first()
        .map(|member| member.window.clone())
        .unwrap_or_else(|| UsageLimitWindow {
            id: key.clone(),
            kind: UsageWindowKind::Other,
            label: key.clone(),
            model_ids: Vec::new(),
            used_percent: 0.0,
            resets_at: None,
            window_duration_mins: None,
        });
    let used_rounded = used.round().clamp(0.0, 100.0) as u8;
    let pool_id = match members.first().map(|member| &member.driver) {
        Some(DriverKind::Codex) => key,
        _ => first.id.clone(),
    };
    ProviderUsagePool {
        id: pool_id,
        kind: first.kind,
        label: first.label,
        used_percent: used_rounded,
        remaining_percent: 100u8.saturating_sub(used_rounded),
        members: members
            .into_iter()
            .map(|member| ProviderUsagePoolMember {
                instance_id: member.account_id,
                display_name: member.display_name,
                used_percent: member.window.used_percent,
                remaining_percent: (100.0 - member.window.used_percent).clamp(0.0, 100.0),
                resets_at: member.window.resets_at,
                refill_percent: member.refill_percent,
            })
            .collect(),
    }
}

fn plan_capacity(member: &PoolMember) -> Option<f64> {
    let plan = member.plan.as_deref()?;
    match member.driver {
        DriverKind::Codex
            if matches!(
                member.window.kind,
                UsageWindowKind::Session | UsageWindowKind::Weekly
            ) =>
        {
            match plan {
                "ChatGPT Plus Subscription" => Some(1.0),
                "ChatGPT Pro 100 Subscription" => Some(5.0),
                "ChatGPT Pro 200 Subscription" => Some(20.0),
                _ => None,
            }
        }
        DriverKind::Claude if member.window.kind == UsageWindowKind::Session => match plan {
            "Pro" => Some(1.0),
            "Max" => Some(5.0),
            "Ultra" => Some(20.0),
            _ => None,
        },
        _ => None,
    }
}

fn pool_key(driver: &DriverKind, window: &UsageLimitWindow) -> String {
    match driver {
        DriverKind::Codex => kind_wire(window.kind).to_string(),
        _ => format!("{}:{}", kind_wire(window.kind), window.id),
    }
}

fn kind_wire(kind: UsageWindowKind) -> &'static str {
    match kind {
        UsageWindowKind::Session => "session",
        UsageWindowKind::Weekly => "weekly",
        UsageWindowKind::Monthly => "monthly",
        UsageWindowKind::Other => "other",
    }
}

fn kind_rank(kind: UsageWindowKind) -> u8 {
    match kind {
        UsageWindowKind::Session => 0,
        UsageWindowKind::Weekly => 1,
        UsageWindowKind::Monthly => 2,
        UsageWindowKind::Other => 3,
    }
}

fn driver_rank(driver: &DriverKind) -> u8 {
    match driver {
        DriverKind::Codex => 0,
        DriverKind::Claude => 1,
        DriverKind::Antigravity => 2,
        DriverKind::OpenCode => 3,
        DriverKind::CodeBuddy => 4,
        DriverKind::DirectHttp => 5,
        DriverKind::GenericAcp => 6,
        DriverKind::Custom(_) => 7,
    }
}

fn account_name(account: &UsageAccount) -> String {
    account
        .display_name
        .clone()
        .unwrap_or_else(|| account.instance_id.to_string())
        .to_lowercase()
}

#[cfg(test)]
#[path = "quota_tests.rs"]
mod tests;

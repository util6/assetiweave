//! Quota sources, standardized usage snapshots and the guarded refresh paths.
//!
//! Split out of `service.rs` purely for file size. These are inherent
//! [`ProviderService`] methods living in a child module of `service`.
//!
//! ## The refresh guard
//!
//! Every quota read in this module goes through
//! [`ProviderAdapter::read_usage_limits_for`] with an explicit
//! [`UsageRefreshTrigger`]. An account whose driver is bound to
//! [`RefreshPolicy::ManualOnly`] is skipped *before* any adapter call, and the adapter seam
//! refuses it a second time, so no automatic flow can reach the upstream platform.

use std::collections::HashMap;

use agent_contracts::{
    refresh_policy_for, ProviderInstanceId, RefreshPolicy, UsageLimitsSnapshot, UsageRefreshTrigger,
};
use chrono::{DateTime, Duration, Utc};

use crate::{
    domain::ProviderQuotaSource,
    error::ProviderServiceError,
    quota::{ProviderUsageAggregate, UsageAccount},
    usage_source::{
        UsageRefreshOutcome, UsageRefreshReport, UsageSource, DEFAULT_USAGE_REFRESH_COOLDOWN_MINS,
    },
};

use super::ProviderService;

/// Cooldown used when a host does not pass an explicit one.
pub const DEFAULT_USAGE_COOLDOWN: Duration = Duration::minutes(DEFAULT_USAGE_REFRESH_COOLDOWN_MINS);

impl ProviderService {
    // ---- quota ----------------------------------------------------------

    pub async fn upsert_quota_source(
        &self,
        instance_id: &ProviderInstanceId,
        endpoint: &str,
        label: &str,
    ) -> Result<ProviderQuotaSource, ProviderServiceError> {
        self.get_instance(instance_id).await?;
        let url = reqwest::Url::parse(endpoint.trim()).map_err(|error| {
            ProviderServiceError::invalid(format!("invalid HTTP quota endpoint: {error}"))
        })?;
        if !matches!(url.scheme(), "http" | "https") {
            return Err(ProviderServiceError::invalid(
                "HTTP quota endpoint must use http or https",
            ));
        }
        let source = ProviderQuotaSource {
            instance_id: instance_id.clone(),
            endpoint: endpoint.trim().to_string(),
            label: label.trim().to_string(),
            updated_at: Utc::now(),
        };
        self.repository.upsert_quota_source(&source).await?;
        Ok(source)
    }

    pub async fn list_quota_sources(
        &self,
    ) -> Result<Vec<ProviderQuotaSource>, ProviderServiceError> {
        self.repository.list_quota_sources().await
    }

    pub async fn delete_quota_source(
        &self,
        instance_id: &ProviderInstanceId,
    ) -> Result<bool, ProviderServiceError> {
        self.repository.delete_quota_source(instance_id).await
    }

    /// Reads the persisted plan label an instance declares on the instance row or in `driver_config`.
    fn plan_label(record: &crate::domain::ProviderInstanceRecord) -> Option<String> {
        crate::service::normalize_plan_label(record.config.plan_label.as_deref()).or_else(|| {
            record
                .config
                .driver_config
                .as_ref()
                .and_then(|config| {
                    config
                        .get("plan")
                        .or_else(|| config.get("planType"))
                        .and_then(serde_json::Value::as_str)
                })
                .and_then(|value| crate::service::normalize_plan_label(Some(value)))
        })
    }

    /// Every account's cached quota snapshot.
    ///
    /// Pure cache read: it never touches a driver, a network endpoint or a child process,
    /// which is what makes opening the accounts workspace free.
    pub async fn usage_sources(&self) -> Result<Vec<UsageSource>, ProviderServiceError> {
        let instances = self.repository.list_instances().await?;
        let persisted: HashMap<_, _> = self
            .repository
            .list_usage_sources()
            .await?
            .into_iter()
            .map(|source| (source.instance_id.clone(), source))
            .collect();
        let statuses: HashMap<_, _> = self
            .repository
            .list_statuses()
            .await?
            .into_iter()
            .map(|snapshot| (snapshot.instance_id.clone(), snapshot))
            .collect();

        Ok(instances
            .into_iter()
            .map(|record| {
                let instance_id = record.config.instance_id.clone();
                if let Some(mut source) = persisted.get(&instance_id).cloned() {
                    if let Some(label) = Self::plan_label(&record) {
                        source.plan_label = Some(label);
                    }
                    return source;
                }
                let cached = statuses
                    .get(&instance_id)
                    .and_then(|snapshot| snapshot.usage_limits.clone());
                UsageSource::from_reported(
                    instance_id,
                    record.config.driver.clone(),
                    record.config.display_name.clone(),
                    Self::plan_label(&record),
                    cached.as_ref(),
                    Vec::new(),
                    None,
                )
            })
            .collect())
    }

    /// Reads one account's quota on behalf of `trigger` and persists the snapshot.
    ///
    /// A [`UsageRefreshTrigger::Auto`] request for a [`RefreshPolicy::ManualOnly`] account
    /// returns [`UsageRefreshOutcome::SkippedManualOnly`] **without** calling the adapter.
    pub async fn refresh_usage_source(
        &self,
        instance_id: &ProviderInstanceId,
        trigger: UsageRefreshTrigger,
    ) -> Result<UsageRefreshOutcome, ProviderServiceError> {
        let record = self.get_instance(instance_id).await?;
        let driver = record.config.driver.clone();
        if !trigger.allows(&driver) {
            return Ok(UsageRefreshOutcome::SkippedManualOnly);
        }
        let config = self.effective_instance_config(&record).await?;

        let mut snapshot: Option<UsageLimitsSnapshot> = None;
        if let Some(adapter) = self.registry.get(&driver) {
            if let Ok(Some(limits)) = adapter.read_usage_limits_for(&config, trigger).await {
                snapshot = Some(limits);
            }
        }
        // A user-configured HTTP quota endpoint is an explicit opt-in, so it is read on the
        // same guarded path and never on a plain workspace read.
        if let Some(source) = self.repository.get_quota_source(instance_id).await? {
            if let Ok(limits) = self.http_quota.fetch(&source).await {
                snapshot = Some(limits);
            }
        }

        let probed_plan = snapshot
            .as_ref()
            .and_then(|limits| limits.plan_label.as_deref())
            .and_then(|value| crate::service::normalize_plan_label(Some(value)));
        if let Some(label) = probed_plan.as_deref() {
            let _ = self.sync_probed_plan_label(instance_id, Some(label)).await;
        }
        let effective_plan = probed_plan.or_else(|| Self::plan_label(&record));

        let source = UsageSource::from_reported(
            record.config.instance_id.clone(),
            driver,
            record.config.display_name.clone(),
            effective_plan,
            snapshot.as_ref(),
            Vec::new(),
            Some(Utc::now()),
        );
        self.repository.upsert_usage_source(&source).await?;
        Ok(UsageRefreshOutcome::Refreshed(source))
    }

    /// Refreshes every account whose cache is older than `cooldown`.
    ///
    /// [`RefreshPolicy::ManualOnly`] accounts are skipped unconditionally: the loop never
    /// asks their adapter for quota, so the upstream call count for them is strictly zero.
    pub async fn refresh_usage_sources_auto(
        &self,
        cooldown: Option<Duration>,
    ) -> Result<UsageRefreshReport, ProviderServiceError> {
        let cooldown = cooldown.unwrap_or(DEFAULT_USAGE_COOLDOWN);
        let now = Utc::now();
        let cached: HashMap<_, _> = self
            .repository
            .list_usage_sources()
            .await?
            .into_iter()
            .map(|source| (source.instance_id.clone(), source))
            .collect();
        let instances = self.repository.list_instances().await?;
        let mut report = UsageRefreshReport::default();

        for record in instances {
            let instance_id = record.config.instance_id.clone();
            if refresh_policy_for(&record.config.driver) == RefreshPolicy::ManualOnly {
                report.skipped_manual_only.push(instance_id.to_string());
                continue;
            }
            if cached
                .get(&instance_id)
                .is_some_and(|source| source.is_fresh(now, cooldown))
            {
                report.skipped_cooldown.push(instance_id.to_string());
                continue;
            }
            match self
                .refresh_usage_source(&instance_id, UsageRefreshTrigger::Auto)
                .await
            {
                Ok(UsageRefreshOutcome::Refreshed(_)) => {
                    report.refreshed.push(instance_id.to_string())
                }
                Ok(UsageRefreshOutcome::SkippedManualOnly) => {
                    report.skipped_manual_only.push(instance_id.to_string())
                }
                Ok(UsageRefreshOutcome::SkippedCooldown) => {
                    report.skipped_cooldown.push(instance_id.to_string())
                }
                Err(_) => report.failed.push(instance_id.to_string()),
            }
        }
        Ok(report)
    }

    /// Aggregates cached usage across every account. Pure cache read, no upstream calls.
    pub async fn usage_aggregate(
        &self,
        now: DateTime<Utc>,
    ) -> Result<ProviderUsageAggregate, ProviderServiceError> {
        let sources = self.usage_sources().await?;
        let accounts = sources
            .iter()
            .filter_map(|source| {
                let limits = source.as_limits_snapshot()?;
                Some(UsageAccount {
                    instance_id: source.instance_id.clone(),
                    display_name: source.display_name.clone(),
                    driver: source.driver.clone(),
                    plan: source.plan_label.clone(),
                    limits,
                })
            })
            .collect();
        Ok(self.usage_aggregator.aggregate(accounts, now))
    }
}

#[cfg(test)]
#[path = "service_usage_tests.rs"]
mod tests;

//! Quota sources and usage aggregation.
//!
//! Split out of `service.rs` purely for file size. These are inherent
//! [`ProviderService`] methods living in a child module of `service`.

use std::collections::HashMap;

use agent_contracts::ProviderInstanceId;
use chrono::{DateTime, Utc};

use crate::{
    domain::ProviderQuotaSource,
    error::ProviderServiceError,
    quota::{ProviderUsageAggregate, UsageAccount},
};

use super::ProviderService;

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

    /// Aggregates built-in driver usage snapshots plus configured HTTP quota sources.
    pub async fn usage_aggregate(
        &self,
        now: DateTime<Utc>,
    ) -> Result<ProviderUsageAggregate, ProviderServiceError> {
        let instances = self.repository.list_instances().await?;
        let statuses: HashMap<_, _> = self
            .repository
            .list_statuses()
            .await?
            .into_iter()
            .map(|snapshot| (snapshot.instance_id.clone(), snapshot))
            .collect();
        let sources: HashMap<_, _> = self
            .repository
            .list_quota_sources()
            .await?
            .into_iter()
            .map(|source| (source.instance_id.clone(), source))
            .collect();

        let mut accounts = Vec::new();
        for record in instances {
            let cached = statuses
                .get(record.instance_id())
                .and_then(|snapshot| snapshot.usage_limits.clone());
            let limits = if let Some(source) = sources.get(record.instance_id()) {
                match self.http_quota.fetch(source).await {
                    Ok(snapshot) => Some(snapshot),
                    Err(_) => cached,
                }
            } else {
                cached
            };
            if let Some(limits) = limits {
                let plan = record
                    .config
                    .driver_config
                    .as_ref()
                    .and_then(|config| {
                        config
                            .get("plan")
                            .or_else(|| config.get("planType"))
                            .and_then(serde_json::Value::as_str)
                    })
                    .map(str::to_string);
                accounts.push(UsageAccount {
                    instance_id: record.config.instance_id.clone(),
                    display_name: record.config.display_name.clone(),
                    driver: record.config.driver.clone(),
                    plan,
                    limits,
                });
            }
        }
        Ok(self.usage_aggregator.aggregate(accounts, now))
    }
}

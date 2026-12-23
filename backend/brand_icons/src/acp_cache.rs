//! Offline SVG caching for ACP marketplace entries (#392).
//!
//! Strictly adheres to ADR-0024 double-DB isolation: desktop host bridges
//! project `(id, name, icon_url)` tuples from `agent_providers` into
//! `AppService` without `asset_core` ever opening the control-plane database.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use chrono::Utc;
use tokio::sync::Semaphore;
use tokio::task::JoinSet;

use crate::service::BrandIconsService;
use crate::{
    domain::{monogram_for, normalize_brand_key, BrandIconCatalogEntry, BrandIconSource},
    store::{load_brand_icon_catalog_sqlx, upsert_brand_icon_catalog_batch_sqlx},
    svg_sanitizer::{sanitize_svg, svg_content_hash, MAX_SVG_BYTES},
};
use asset_core::contracts::AppResult;
use asset_core::runtime::app_registry::accent_color_for;
use asset_core::runtime::app_registry::builtin_brand_icon_seeds;
use asset_core::tasks::stages;
use asset_core::tasks::ConflictPolicy;
use asset_core::tasks::PipelineDescriptor;
use asset_core::tasks::TaskAdmission;
use asset_core::tasks::TaskKind;
use asset_core::tasks::TaskOutput;
use asset_core::tasks::TaskSpec;

/// Official ACP CDN URL prefix allowed to serve marketplace SVG icons.
pub const ACP_OFFICIAL_ICON_PREFIX: &str = "https://cdn.agentclientprotocol.com/";

const MAX_ICON_URL_BYTES: usize = 2048;
const MAX_FETCH_BYTES: usize = MAX_SVG_BYTES * 2;
const FETCH_TIMEOUT: Duration = Duration::from_secs(8);
const FETCH_CONCURRENCY: usize = 8;

/// Lightweight candidate projected from `agent_providers` for offline SVG caching.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AcpMarketIconCandidate {
    pub id: String,
    pub display_name: String,
    pub icon_url: Option<String>,
}

#[derive(Debug, Clone)]
struct PendingIconFetch {
    brand_key: String,
    display_name: String,
    icon_url: String,
}

impl BrandIconsService {
    /// Fetch, sanitize, and persist uncached ACP market SVG icons into
    /// `brand_icon_catalog (source = 'acp_market')`.
    ///
    /// Builtin and remote entries (including declared aliases) are never
    /// overwritten. Entries without a trusted URL or whose SVG fails the
    /// security sanitizer (e.g. containing `<text>`) are silently skipped so
    /// the UI cleanly falls back to the unified monogram badge.
    pub async fn cache_acp_market_icons(
        &self,
        candidates: &[AcpMarketIconCandidate],
        allowed_prefixes: &[String],
    ) -> AppResult<usize> {
        let pending = self
            .filter_uncached_acp_icons(candidates, allowed_prefixes)
            .await?;
        if pending.is_empty() {
            return Ok(0);
        }
        let entries = fetch_and_sanitize_candidates(pending).await;
        if entries.is_empty() {
            return Ok(0);
        }
        Ok(upsert_brand_icon_catalog_batch_sqlx(self.kernel.pool(), &entries, true).await?)
    }

    /// Cold-start background hook for passive ACP market reads: checks DB first
    /// and returns immediately; only spawns a coalesced `Shadow` pipeline task
    /// when uncached trusted entries exist.
    pub async fn spawn_acp_market_icon_cache_if_needed(
        &self,
        candidates: Vec<AcpMarketIconCandidate>,
        allowed_prefixes: Vec<String>,
    ) -> AppResult<bool> {
        let pending = self
            .filter_uncached_acp_icons(&candidates, &allowed_prefixes)
            .await?;
        if pending.is_empty() {
            return Ok(false);
        }

        let pipeline = PipelineDescriptor::builder()
            .stage(stages::ICON_REGISTRY_FETCH, "拉取 ACP 市场图标")
            .stage(stages::ICON_REGISTRY_PERSIST, "校验并写入图标缓存")
            .build();
        let spec = TaskSpec::new(
            TaskKind::BrandIconSync,
            Some("brand_icon_cache:acp_market".to_string()),
        )
        .with_title("离线缓存 ACP 市场品牌图标")
        .with_conflict_policy(ConflictPolicy::Coalesce)
        .with_admission(TaskAdmission::Shadow)
        .with_pipeline(pipeline);

        let pool = self.kernel.pool().clone();
        self.kernel
            .spawn_pipeline_task(spec, move |cx| async move {
                let entries = {
                    let mut stage = cx.enter_stage(stages::ICON_REGISTRY_FETCH);
                    stage.progress(
                        0,
                        Some(pending.len() as u64),
                        Some("正在缓存 ACP 市场 SVG 图标".to_string()),
                    );
                    let entries = fetch_and_sanitize_candidates(pending).await;
                    stage.record_metric("fetched_valid_svgs", entries.len() as u64);
                    stage.progress(
                        entries.len() as u64,
                        Some(entries.len().max(1) as u64),
                        Some("图标拉取与消毒完成".to_string()),
                    );
                    entries
                };

                let written = {
                    let mut stage = cx.enter_stage(stages::ICON_REGISTRY_PERSIST);
                    let written = if entries.is_empty() {
                        0
                    } else {
                        upsert_brand_icon_catalog_batch_sqlx(&pool, &entries, true)
                            .await
                            .map_err(|err| {
                                asset_core::tasks::InfraError::External(err.to_string())
                            })?
                    };
                    stage.record_metric("persisted_icons", written as u64);
                    stage.progress(1, Some(1), Some("图标缓存已更新".to_string()));
                    written
                };

                Ok(TaskOutput::with_summary(
                    serde_json::json!({ "cachedCount": written }),
                    "ACP 市场图标离线缓存完成",
                ))
            })
            .map_err(asset_core::contracts::AppError::from)?;

        Ok(true)
    }

    async fn filter_uncached_acp_icons(
        &self,
        candidates: &[AcpMarketIconCandidate],
        allowed_prefixes: &[String],
    ) -> AppResult<Vec<PendingIconFetch>> {
        if candidates.is_empty() {
            return Ok(Vec::new());
        }
        let catalog = load_brand_icon_catalog_sqlx(self.kernel.pool()).await?;

        let mut covered_by_higher_layer: HashSet<String> = HashSet::new();
        for seed in builtin_brand_icon_seeds() {
            covered_by_higher_layer.insert(normalize_brand_key(&seed.id));
            for alias in seed.aliases {
                covered_by_higher_layer.insert(normalize_brand_key(&alias));
            }
        }
        let mut cached_acp_market: HashMap<String, Option<String>> = HashMap::new();
        for row in catalog {
            if row.source.catalog_rank() > BrandIconSource::AcpMarket.catalog_rank() {
                covered_by_higher_layer.insert(normalize_brand_key(&row.brand_key));
                for alias in row.aliases {
                    covered_by_higher_layer.insert(normalize_brand_key(&alias));
                }
            } else if !row.svg_content.is_empty() {
                cached_acp_market.insert(normalize_brand_key(&row.brand_key), row.source_url);
            }
        }

        let mut seen = HashSet::new();
        let mut pending = Vec::new();
        for candidate in candidates {
            let brand_key = normalize_brand_key(&candidate.id);
            if brand_key.is_empty()
                || covered_by_higher_layer.contains(&brand_key)
                || !seen.insert(brand_key.clone())
            {
                continue;
            }
            let Some(icon_url) =
                trusted_acp_icon_url(candidate.icon_url.as_deref(), allowed_prefixes)
            else {
                continue;
            };
            if cached_acp_market
                .get(&brand_key)
                .and_then(|url| url.as_deref())
                == Some(icon_url.as_str())
            {
                continue;
            }
            let display_name = if candidate.display_name.trim().is_empty() {
                brand_key.clone()
            } else {
                candidate.display_name.trim().to_string()
            };
            pending.push(PendingIconFetch {
                brand_key,
                display_name,
                icon_url,
            });
        }
        Ok(pending)
    }
}

/// Validates that `raw` uses the official ACP CDN prefix or an explicitly
/// allowed controlled registry prefix (e.g. a configured mirror or localhost
/// test stub).
pub(crate) fn trusted_acp_icon_url(
    raw: Option<&str>,
    allowed_prefixes: &[String],
) -> Option<String> {
    let trimmed = raw?.trim();
    if trimmed.is_empty()
        || trimmed.len() > MAX_ICON_URL_BYTES
        || trimmed.chars().any(char::is_control)
    {
        return None;
    }
    let trusted = trimmed.starts_with(ACP_OFFICIAL_ICON_PREFIX)
        || allowed_prefixes
            .iter()
            .any(|prefix| !prefix.is_empty() && trimmed.starts_with(prefix.as_str()));
    trusted.then(|| trimmed.to_string())
}

async fn fetch_and_sanitize_candidates(
    pending: Vec<PendingIconFetch>,
) -> Vec<BrandIconCatalogEntry> {
    let Ok(client) = reqwest::Client::builder().timeout(FETCH_TIMEOUT).build() else {
        return Vec::new();
    };
    let semaphore = Arc::new(Semaphore::new(FETCH_CONCURRENCY));
    let mut join_set = JoinSet::new();

    for item in pending {
        let client = client.clone();
        let semaphore = Arc::clone(&semaphore);
        join_set.spawn(async move {
            let Ok(_permit) = semaphore.acquire_owned().await else {
                return None;
            };
            fetch_one_candidate(&client, item).await
        });
    }

    let mut entries = Vec::new();
    while let Some(result) = join_set.join_next().await {
        if let Ok(Some(entry)) = result {
            entries.push(entry);
        }
    }
    entries.sort_by(|left, right| left.brand_key.cmp(&right.brand_key));
    entries
}

async fn fetch_one_candidate(
    client: &reqwest::Client,
    item: PendingIconFetch,
) -> Option<BrandIconCatalogEntry> {
    let response = match client.get(&item.icon_url).send().await {
        Ok(resp) if resp.status().is_success() => resp,
        Ok(resp) => {
            tracing::debug!(
                action = "brand_icon.acp_cache.http_status",
                brand_key = %item.brand_key,
                status = %resp.status(),
                "skipped non-success ACP market icon response"
            );
            return None;
        }
        Err(error) => {
            tracing::debug!(
                action = "brand_icon.acp_cache.fetch_error",
                brand_key = %item.brand_key,
                %error,
                "failed to fetch ACP market icon"
            );
            return None;
        }
    };

    if let Some(len) = response.content_length() {
        if len > MAX_FETCH_BYTES as u64 {
            return None;
        }
    }

    let bytes = response.bytes().await.ok()?;
    if bytes.len() > MAX_FETCH_BYTES {
        return None;
    }
    let raw_svg = std::str::from_utf8(&bytes).ok()?;
    let sanitized = match sanitize_svg(raw_svg) {
        Ok(svg) if !svg.is_empty() => svg,
        Ok(_) => return None,
        Err(error) => {
            tracing::debug!(
                action = "brand_icon.acp_cache.sanitize_skip",
                brand_key = %item.brand_key,
                %error,
                "skipped unsupported or unsafe ACP market SVG"
            );
            return None;
        }
    };

    let content_hash = svg_content_hash(&sanitized);
    Some(BrandIconCatalogEntry {
        legacy_icon: monogram_for(&item.display_name),
        accent_color: accent_color_for(&item.brand_key).map(str::to_string),
        brand_key: item.brand_key,
        display_name: item.display_name,
        aliases: Vec::new(),
        svg_content: sanitized,
        source: BrandIconSource::AcpMarket,
        source_url: Some(item.icon_url),
        content_hash,
        updated_at: Utc::now().to_rfc3339(),
    })
}

#[cfg(test)]
#[path = "acp_cache_tests.rs"]
mod tests;

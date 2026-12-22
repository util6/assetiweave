//! Application Service: Model Pricing Status, Catalog Queries & Mutations
//!
//! All mutations operate on the two converged local tables (`local_model_pricing` /
//! `local_model_bindings`). None of them trigger a historical cost recalculation:
//! the dashboard recomputes prices in memory at query time.

use crate::backend::application::conversations::service::ConversationsService;
#[path = "conversation_pricing_lookup.rs"]
mod lookup;
#[path = "conversation_pricing_view.rs"]
mod view;

use crate::backend::application::prelude::*;
use crate::backend::application::{AppError, AppResult};
use crate::backend::domain::conversations::local_pricing::{normalize_raw_model, LocalPricingRow};
use crate::backend::domain::conversations::model_tags::{
    normalize_model_tag_name, validate_and_dedup_tag_ids, ModelTagDefinitionDto,
    ModelTagUpsertInputDto, MAX_MODEL_TAGS_PER_TENANT,
};
use crate::backend::domain::conversations::pricing::{
    canonical_base_model, cny_multiplier, PriceCatalog, DEFAULT_USD_TO_CNY_RATE,
};
use crate::backend::domain::conversations::usage::{
    ModelPriceEntryDto, ModelPricingCatalogDto, ModelPricingSourceDto, ModelPricingStatusDto,
};
use crate::backend::infrastructure::conversations::pricing_cache::PricingCache;
use crate::backend::infrastructure::conversations::pricing_fetcher::{
    fetch_pricing_catalog_for_source, fetch_usd_to_cny_rate, TieredFetchOutcome,
    LITELLM_PRIMARY_URL,
};
use crate::backend::infrastructure::conversations::pricing_source::{
    validate_pricing_catalog_source, PricingCatalogSource, MODEL_PRICING_SOURCE_ENV,
    PRICING_CATALOG_SOURCE_SETTING_KEY,
};
use crate::backend::infrastructure::tasks::{
    stages, ConflictPolicy, InfraError, PipelineDescriptor, TaskCapabilities, TaskHandle, TaskKind,
    TaskOutput, TaskSpec,
};
use crate::backend::store::conversations::local_model_binding_repo::{
    load_local_model_bindings_sqlx, revert_local_model_binding_to_auto_sqlx,
    upsert_local_model_binding_sqlx, LocalBindingAction, LocalModelBinding,
};
use crate::backend::store::conversations::local_pricing_repo::{
    get_local_model_pricing_sqlx, load_local_model_pricing_sqlx, load_local_pricing_resolver_sqlx,
    set_local_model_price_locked_sqlx, upsert_local_model_tag_ids_sqlx,
    upsert_local_override_price_sqlx, LocalOverridePrice,
};
use crate::backend::store::conversations::model_tag_repo::{
    delete_model_tag_sqlx, load_model_tags_sqlx, save_model_tags_sqlx,
};
use crate::backend::store::conversations::pricing_repo::{
    delete_pricing_metadata_with_revision_sqlx, get_pricing_metadata_sqlx,
    load_usd_to_cny_rate_sqlx, set_pricing_metadata_with_revision_sqlx,
};
use crate::backend::store::conversations::usage_turn_repo::load_distinct_observed_provider_models_sqlx;
use view::{build_pricing_catalog_views, ActivePricingContext};

impl ConversationsService {
    async fn load_active_pricing_context(&self) -> AppResult<ActivePricingContext> {
        let pool = self.kernel.pool();

        let rate = load_usd_to_cny_rate_sqlx(pool)
            .await
            .unwrap_or(DEFAULT_USD_TO_CNY_RATE);
        let channel = get_pricing_metadata_sqlx(pool, "active_source_channel")
            .await
            .ok()
            .flatten()
            .unwrap_or_else(|| "bundled".to_string());
        let version = get_pricing_metadata_sqlx(pool, "catalog_version")
            .await
            .ok()
            .flatten()
            .unwrap_or_else(|| "bundled".to_string());
        let last_updated = get_pricing_metadata_sqlx(pool, "last_synced_at")
            .await
            .ok()
            .flatten()
            .unwrap_or_default();

        let local_rows: Vec<LocalPricingRow> = load_local_model_pricing_sqlx(pool)
            .await
            .unwrap_or_default()
            .into_iter()
            .map(LocalPricingRow::from)
            .collect();
        let resolver = load_local_pricing_resolver_sqlx(pool, rate).await?;
        // A ledger read failure must surface: silently substituting an empty ledger
        // would report every model as auto-matched and hide manual rebinds/ignores.
        let bindings = load_local_model_bindings_sqlx(pool).await?;
        let model_tags = load_model_tags_sqlx(pool).await?;

        Ok(ActivePricingContext {
            rate,
            channel,
            version,
            last_updated,
            resolver,
            local_rows,
            bindings,
            model_tags,
        })
    }

    async fn build_pricing_status(&self) -> AppResult<ModelPricingStatusDto> {
        let ctx = self.load_active_pricing_context().await?;
        let distinct_local = load_distinct_observed_provider_models_sqlx(self.kernel.pool())
            .await
            .unwrap_or_default();
        let views = build_pricing_catalog_views(&ctx, distinct_local);

        Ok(ModelPricingStatusDto {
            local_models_count: views.local_models.len(),
            raw_models_count: views.raw_models.len(),
            base_models_count: views.base_models.len(),
            exchange_rate: ctx.rate,
            active_channel: ctx.channel,
            catalog_version: ctx.version,
            last_updated_at: ctx.last_updated,
        })
    }

    pub async fn get_model_pricing_status(&self) -> AppResult<ModelPricingStatusDto> {
        self.build_pricing_status().await
    }

    pub async fn get_model_pricing_catalog(&self) -> AppResult<ModelPricingCatalogDto> {
        let ctx = self.load_active_pricing_context().await?;
        let distinct_local = load_distinct_observed_provider_models_sqlx(self.kernel.pool())
            .await
            .unwrap_or_default();
        let views = build_pricing_catalog_views(&ctx, distinct_local);

        Ok(ModelPricingCatalogDto {
            catalog_version: ctx.version,
            updated_at: ctx.last_updated,
            usd_to_cny_rate: ctx.rate,
            active_channel: ctx.channel,
            // The full-network reference catalog is never exposed as a payload;
            // the frontend operates on local used models only.
            local_models: views.local_models,
            raw_models: views.raw_models,
            base_models: views.base_models,
            model_tags: ctx.model_tags,
        })
    }

    // Explicit host/env/process boundary (ADR-0029 T05).
    #[allow(clippy::disallowed_methods)]
    pub(crate) async fn resolve_pricing_catalog_source(&self) -> AppResult<PricingCatalogSource> {
        let env = std::env::var(MODEL_PRICING_SOURCE_ENV).ok();
        let stored =
            get_pricing_metadata_sqlx(self.kernel.pool(), PRICING_CATALOG_SOURCE_SETTING_KEY)
                .await?;
        Ok(PricingCatalogSource::resolve(
            None,
            env.as_deref(),
            stored.as_deref(),
        ))
    }

    pub async fn get_model_pricing_catalog_source(&self) -> AppResult<ModelPricingSourceDto> {
        let resolved = self.resolve_pricing_catalog_source().await?;
        Ok(ModelPricingSourceDto {
            source: resolved.source,
            origin: resolved.origin.as_str().to_string(),
            default_source: LITELLM_PRIMARY_URL.to_string(),
        })
    }

    pub async fn set_model_pricing_catalog_source(
        &self,
        source: String,
    ) -> AppResult<ModelPricingSourceDto> {
        let validated = validate_pricing_catalog_source(&source).map_err(AppError::Validation)?;
        set_pricing_metadata_with_revision_sqlx(
            self.kernel.pool(),
            PRICING_CATALOG_SOURCE_SETTING_KEY,
            &validated,
        )
        .await?;
        self.get_model_pricing_catalog_source().await
    }

    pub async fn reset_model_pricing_catalog_source(&self) -> AppResult<ModelPricingSourceDto> {
        delete_pricing_metadata_with_revision_sqlx(
            self.kernel.pool(),
            PRICING_CATALOG_SOURCE_SETTING_KEY,
        )
        .await?;
        self.get_model_pricing_catalog_source().await
    }

    pub async fn set_model_pricing_exchange_rate(
        &self,
        rate: f64,
    ) -> AppResult<ModelPricingStatusDto> {
        if !(rate.is_finite() && rate > 0.0) {
            return Err(AppError::Validation("汇率必须为正数".to_string()));
        }
        set_pricing_metadata_with_revision_sqlx(
            self.kernel.pool(),
            "usd_to_cny_rate",
            &rate.to_string(),
        )
        .await?;
        self.build_pricing_status().await
    }

    pub async fn save_model_price_entry(
        &self,
        entry: ModelPriceEntryDto,
    ) -> AppResult<ModelPricingStatusDto> {
        let base_id = self
            .normalize_entry_base_id(&entry)
            .await?
            .ok_or_else(|| AppError::Validation("模型标识不能为空".to_string()))?;
        let currency = if entry.currency.trim().is_empty() {
            "CNY".to_string()
        } else {
            entry.currency.trim().to_string()
        };

        let price = LocalOverridePrice {
            currency,
            input_per_million: entry.input_per_million,
            cache_read_per_million: entry.cache_read_per_million,
            cache_write_per_million: entry.cache_write_per_million,
            reasoning_per_million: entry.reasoning_per_million,
            output_per_million: entry.output_per_million,
        };
        upsert_local_override_price_sqlx(self.kernel.pool(), &base_id, &price).await?;
        self.build_pricing_status().await
    }

    /// Rebinds a raw model to a base model id.
    ///
    /// The binding write is synchronous. Pricing an unknown base id may need network
    /// I/O, so it is delegated to a background Task Center pipeline; the new model's
    /// reference price may therefore land asynchronously.
    pub async fn rebind_model_pricing_alias(
        &self,
        raw_model: String,
        target_model_id: Option<String>,
    ) -> AppResult<ModelPricingStatusDto> {
        let source = self.resolve_pricing_catalog_source().await?;
        let fetcher = network_pricing_fetcher(self.kernel.db_path().to_path_buf(), source.clone());
        let (status, _) = self
            .rebind_model_pricing_alias_inner(raw_model, target_model_id, source, fetcher)
            .await?;
        Ok(status)
    }

    /// Test-only variant of [`rebind_model_pricing_alias`] that prices an unknown
    /// base id through an injected fetcher instead of the network. Returns the task
    /// handle so callers can await the asynchronous pricing result.
    #[cfg(any(test, feature = "test-support"))]
    pub async fn rebind_model_pricing_alias_with_fetcher<Fetch>(
        &self,
        raw_model: String,
        target_model_id: Option<String>,
        fetcher: Fetch,
    ) -> AppResult<(ModelPricingStatusDto, Option<TaskHandle<usize>>)>
    where
        Fetch: FnOnce(f64) -> (f64, TieredFetchOutcome) + Send + 'static,
    {
        self.rebind_model_pricing_alias_inner(
            raw_model,
            target_model_id,
            PricingCatalogSource::default(),
            fetcher,
        )
        .await
    }

    async fn rebind_model_pricing_alias_inner<Fetch>(
        &self,
        raw_model: String,
        target_model_id: Option<String>,
        source: PricingCatalogSource,
        fetcher: Fetch,
    ) -> AppResult<(ModelPricingStatusDto, Option<TaskHandle<usize>>)>
    where
        Fetch: FnOnce(f64) -> (f64, TieredFetchOutcome) + Send + 'static,
    {
        let target = normalize_rebind_target(&raw_model, target_model_id.as_deref())?;
        let status = self.apply_rebind_binding(raw_model.trim(), target).await?;
        let handle = match target {
            Some(target_id) => {
                Some(self.spawn_rebind_pricing_task(target_id.to_string(), source, fetcher)?)
            }
            None => None,
        };
        Ok((status, handle))
    }

    fn rebind_pricing_pipeline() -> PipelineDescriptor {
        PipelineDescriptor::builder()
            .stage(stages::FETCH_PRICING, "查询本地缓存与远端报价")
            .stage(stages::PERSIST_CATALOG, "写入本地参考价")
            .build()
    }

    fn spawn_rebind_pricing_task<Fetch>(
        &self,
        target_id: String,
        source: PricingCatalogSource,
        fetcher: Fetch,
    ) -> AppResult<TaskHandle<usize>>
    where
        Fetch: FnOnce(f64) -> (f64, TieredFetchOutcome) + Send + 'static,
    {
        let tenant_id = "default".to_string();
        let dedup_key = format!("{tenant_id}:model_pricing_rebind:{target_id}");
        // Deliberately not `ModelPricingSync`: this is a single-model on-demand lookup,
        // and the settings panel treats every ModelPricingSync task as a full catalog
        // sync whose result carries `ModelPricingSyncResultDto`.
        let spec = TaskSpec::new(TaskKind::Other, Some(dedup_key.clone()))
            .with_tenant_id(tenant_id)
            .with_title("按需补齐改绑模型价格")
            .with_user_visible(true)
            .with_capabilities(TaskCapabilities {
                cancellable: true,
                retryable: false,
                clearable: true,
            })
            .with_conflict_key(dedup_key)
            .with_conflict_policy(ConflictPolicy::Coalesce)
            .with_pipeline(Self::rebind_pricing_pipeline());

        let service = self.clone();
        self.kernel
            .spawn_pipeline_task(spec, move |cx| async move {
                let count = {
                    let _fetch_stage = cx.enter_stage(stages::FETCH_PRICING);
                    service
                        .ensure_target_priced_for_rebind(&target_id, source, fetcher)
                        .await
                        .map_err(InfraError::external)?
                };
                let _persist_stage = cx.enter_stage(stages::PERSIST_CATALOG);
                Ok(TaskOutput::with_summary(
                    count,
                    format!("改绑模型参考价已补齐：{count} 条"),
                ))
            })
            .map_err(AppError::from)
    }

    async fn apply_rebind_binding(
        &self,
        raw_model: &str,
        target: Option<&str>,
    ) -> AppResult<ModelPricingStatusDto> {
        let pool = self.kernel.pool();

        match target {
            Some(target_id) => {
                upsert_local_model_binding_sqlx(
                    pool,
                    raw_model,
                    "",
                    LocalBindingAction::Rebind,
                    Some(target_id),
                )
                .await?;
            }
            None => {
                // "Cancel rebind" is a product action: keep the raw model in the
                // ledger as `auto` instead of deleting it, so it immediately resolves
                // back to its canonical base.
                revert_local_model_binding_to_auto_sqlx(
                    pool,
                    raw_model,
                    "",
                    canonical_base_model(raw_model).as_deref(),
                )
                .await?;
            }
        }

        self.build_pricing_status().await
    }

    /// Base id a price write must land on.
    ///
    /// An explicit ledger `rebind` target wins; otherwise the canonical base derived
    /// from the raw model name; otherwise the legacy DTO hints. Display names such as
    /// `Gemini 4 Neon (High)` must never become a `local_model_pricing` key.
    async fn normalize_entry_base_id(
        &self,
        entry: &ModelPriceEntryDto,
    ) -> AppResult<Option<String>> {
        let raw_model = entry.raw_model.trim();
        if !raw_model.is_empty() {
            if let Some(target) = self.ledger_rebind_target(raw_model).await? {
                return Ok(Some(target));
            }
            if let Some(canonical) = canonical_base_model(raw_model) {
                return Ok(Some(canonical));
            }
        }
        Ok(entry_base_id(entry))
    }

    /// The ledger's explicit rebind target for one raw model spelling, if any.
    async fn ledger_rebind_target(&self, raw_model: &str) -> AppResult<Option<String>> {
        let bindings = load_local_model_bindings_sqlx(self.kernel.pool()).await?;
        Ok(find_rebind_target_for_raw(&bindings, raw_model))
    }

    /// The lock flag always applies to a real pricing base, never to a display name:
    /// active rebind target → existing self-canonical `local_model_pricing` row →
    /// ledger rebind target for raw spelling → canonical base → existing `local_model_pricing` key.
    async fn normalize_lock_base_id(&self, model_id: &str) -> AppResult<String> {
        let bindings = load_local_model_bindings_sqlx(self.kernel.pool()).await?;
        if let Some(target) = find_active_rebind_target(&bindings, model_id) {
            return Ok(target);
        }

        let norm = normalize_raw_model(model_id);
        let canonical = canonical_base_model(model_id);
        let is_self_canonical = canonical
            .as_deref()
            .is_some_and(|base| normalize_raw_model(base) == norm);
        // Check self-canonical pricing rows BEFORE consulting `raw_model_norm == norm`:
        // if raw model `X` was rebound to `Y` while base `X` still exists in
        // `local_model_pricing`, unlocking `X` must not redirect onto `Y`.
        if is_self_canonical {
            if get_local_model_pricing_sqlx(self.kernel.pool(), model_id)
                .await?
                .is_some()
            {
                return Ok(model_id.to_string());
            }
            if let Some(base) = canonical.as_deref() {
                if base != model_id
                    && get_local_model_pricing_sqlx(self.kernel.pool(), base)
                        .await?
                        .is_some()
                {
                    return Ok(base.to_string());
                }
            }
        }

        if let Some(target) = find_rebind_target_for_raw(&bindings, model_id) {
            return Ok(target);
        }

        // Canonicalise *before* trusting a non-canonical row: a legacy display-name row
        // (`Gemini 4 Neon (High)`) must never take the lock, or the canonical base the
        // dashboard reads would stay unlocked.
        if let Some(base) = canonical.as_deref() {
            if normalize_raw_model(base) != norm {
                return Ok(base.to_string());
            }
        }
        if get_local_model_pricing_sqlx(self.kernel.pool(), model_id)
            .await?
            .is_some()
        {
            return Ok(model_id.to_string());
        }
        Ok(canonical.unwrap_or_else(|| model_id.to_string()))
    }

    /// Reference price carried by any *other* spelling of `base_id`.
    ///
    /// A legacy display-name row (`Gemini 4 Neon (High)`) can be the only row holding a
    /// reference price. Locking the canonical base must reuse that price instead of
    /// failing, while still writing the lock onto the canonical key.
    async fn variant_reference_prices(
        &self,
        base_id: &str,
        rate: f64,
    ) -> AppResult<Option<LocalOverridePrice>> {
        let rows = load_local_model_pricing_sqlx(self.kernel.pool()).await?;
        Ok(rows
            .iter()
            .filter(|row| row.base_model_id.trim() != base_id)
            .filter(|row| {
                canonical_base_model(&row.base_model_id).is_some_and(|canon| canon == base_id)
            })
            .find_map(|row| reference_prices_cny(row, rate)))
    }

    pub async fn set_model_pricing_lock(
        &self,
        model_id: String,
        locked: bool,
    ) -> AppResult<ModelPricingStatusDto> {
        let clean_id = model_id.trim().to_string();
        if clean_id.is_empty() {
            return Err(AppError::Validation("模型标识不能为空".to_string()));
        }
        let base_id = self.normalize_lock_base_id(&clean_id).await?;

        let pool = self.kernel.pool();

        if !locked {
            set_local_model_price_locked_sqlx(pool, &base_id, false).await?;
            return self.build_pricing_status().await;
        }

        let existing = get_local_model_pricing_sqlx(pool, &base_id).await?;

        let has_override = existing.as_ref().is_some_and(|row| {
            row.override_input_per_million.is_some() || row.override_output_per_million.is_some()
        });

        if existing.is_some() && (has_override || existing.as_ref().is_some_and(|r| r.price_locked))
        {
            // Re-locking a row that already carries an override (or is already locked):
            // just flip the flag, keep the user's price snapshot.
            set_local_model_price_locked_sqlx(pool, &base_id, true).await?;
            return self.build_pricing_status().await;
        }

        let rate = load_usd_to_cny_rate_sqlx(pool)
            .await
            .unwrap_or(DEFAULT_USD_TO_CNY_RATE);
        let prices = match existing
            .as_ref()
            .and_then(|row| reference_prices_cny(row, rate))
        {
            Some(prices) => Some(prices),
            // 规范底座还没有行，但历史展示名变体可能带着用户看过的参考价：沿用它的价
            // 上锁，锁本身仍然落在规范底座上。
            None => self.variant_reference_prices(&base_id, rate).await?,
        }
        .or_else(|| bundled_prices_cny(&base_id, rate))
        .ok_or_else(|| AppError::NotFound(format!("未找到可上锁的模型价格: {base_id}")))?;

        upsert_local_override_price_sqlx(pool, &base_id, &prices).await?;
        self.build_pricing_status().await
    }

    pub async fn set_model_pricing_ignored(
        &self,
        raw_model: String,
        provider: Option<String>,
        ignored: bool,
    ) -> AppResult<ModelPricingStatusDto> {
        let trimmed_raw = raw_model.trim();
        if trimmed_raw.is_empty() {
            return Err(AppError::Validation("原始模型名称不能为空".to_string()));
        }

        let pool = self.kernel.pool();

        if ignored {
            upsert_local_model_binding_sqlx(
                pool,
                trimmed_raw,
                provider.as_deref().unwrap_or(""),
                LocalBindingAction::Ignore,
                None,
            )
            .await?;
        } else {
            // "Cancel ignore" reverts to the ledger's default `auto` state instead of
            // deleting the row, so the raw model resolves again immediately.
            revert_local_model_binding_to_auto_sqlx(
                pool,
                trimmed_raw,
                provider.as_deref().unwrap_or(""),
                canonical_base_model(trimmed_raw).as_deref(),
            )
            .await?;
        }

        self.build_pricing_status().await
    }

    pub async fn list_model_tags(&self) -> AppResult<Vec<ModelTagDefinitionDto>> {
        Ok(load_model_tags_sqlx(self.kernel.pool()).await?)
    }

    pub async fn upsert_model_tag(
        &self,
        input: ModelTagUpsertInputDto,
    ) -> AppResult<Vec<ModelTagDefinitionDto>> {
        let name = normalize_model_tag_name(&input.name).map_err(AppError::Validation)?;
        let pool = self.kernel.pool();
        let mut tags = load_model_tags_sqlx(pool).await?;
        let edit_id = input
            .id
            .as_deref()
            .map(str::trim)
            .filter(|id| !id.is_empty());

        let name_lower = name.to_lowercase();
        if tags
            .iter()
            .any(|tag| Some(tag.id.as_str()) != edit_id && tag.name.to_lowercase() == name_lower)
        {
            return Err(AppError::Validation(format!("标签名称「{name}」已存在")));
        }

        if let Some(id) = edit_id {
            let Some(existing) = tags.iter_mut().find(|tag| tag.id == id) else {
                return Err(AppError::NotFound(format!("未找到模型标签: {id}")));
            };
            existing.name = name;
            existing.color_tone = input.color_tone;
        } else {
            if tags.len() >= MAX_MODEL_TAGS_PER_TENANT {
                return Err(AppError::Validation(format!(
                    "最多只能创建 {MAX_MODEL_TAGS_PER_TENANT} 个模型标签"
                )));
            }
            tags.push(ModelTagDefinitionDto {
                id: format!("tag_{}", uuid::Uuid::new_v4().simple()),
                name,
                color_tone: input.color_tone,
            });
        }

        save_model_tags_sqlx(pool, &tags).await?;
        self.kernel.notify_domain_events();
        Ok(tags)
    }

    pub async fn delete_model_tag(&self, tag_id: String) -> AppResult<Vec<ModelTagDefinitionDto>> {
        let clean_id = tag_id.trim();
        if clean_id.is_empty() {
            return Err(AppError::Validation("标签 ID 不能为空".to_string()));
        }
        let tags = delete_model_tag_sqlx(self.kernel.pool(), clean_id).await?;
        self.kernel.notify_domain_events();
        Ok(tags)
    }

    pub async fn reorder_model_tags(
        &self,
        tag_ids: Vec<String>,
    ) -> AppResult<Vec<ModelTagDefinitionDto>> {
        let pool = self.kernel.pool();
        let tags = load_model_tags_sqlx(pool).await?;

        let mut seen = std::collections::HashSet::new();
        let mut cleaned_ids = Vec::with_capacity(tag_ids.len());
        for raw in tag_ids {
            let id = raw.trim();
            if id.is_empty() || !seen.insert(id.to_string()) {
                continue;
            }
            cleaned_ids.push(id.to_string());
        }
        if cleaned_ids.len() != tags.len() {
            return Err(AppError::Validation(
                "重排标签列表与当前标签集合不一致".to_string(),
            ));
        }

        let mut by_id: std::collections::HashMap<String, ModelTagDefinitionDto> =
            tags.into_iter().map(|t| (t.id.clone(), t)).collect();
        let mut reordered = Vec::with_capacity(cleaned_ids.len());
        for id in cleaned_ids {
            let Some(tag) = by_id.remove(&id) else {
                return Err(AppError::Validation(format!("未知的模型标签 ID: {id}")));
            };
            reordered.push(tag);
        }

        save_model_tags_sqlx(pool, &reordered).await?;
        self.kernel.notify_domain_events();
        Ok(reordered)
    }

    pub async fn set_model_tags(
        &self,
        model_id: String,
        tag_ids: Vec<String>,
    ) -> AppResult<ModelPricingStatusDto> {
        let clean_id = model_id.trim();
        if clean_id.is_empty() {
            return Err(AppError::Validation("模型标识不能为空".to_string()));
        }

        let ctx = self.load_active_pricing_context().await?;
        let base_id = self.resolve_taggable_base_id(&ctx, clean_id).await?;
        let ordered_ids =
            validate_and_dedup_tag_ids(&tag_ids, &ctx.model_tags).map_err(AppError::Validation)?;

        upsert_local_model_tag_ids_sqlx(self.kernel.pool(), &base_id, &ordered_ids).await?;
        self.kernel.notify_domain_events();
        self.build_pricing_status().await
    }

    async fn resolve_taggable_base_id(
        &self,
        ctx: &ActivePricingContext,
        clean_id: &str,
    ) -> AppResult<String> {
        if let Some(target) = find_active_rebind_target(&ctx.bindings, clean_id) {
            return Ok(target);
        }
        if ctx.resolver.is_ignored(clean_id) {
            return Err(AppError::Validation("已忽略的模型不能设置标签".to_string()));
        }
        let norm = normalize_raw_model(clean_id);
        let canonical = canonical_base_model(clean_id);
        if let Some(base) = canonical.as_deref() {
            if normalize_raw_model(base) == norm
                && (ctx.resolver.row(clean_id).is_some()
                    || ctx.bindings.iter().any(|binding| {
                        binding.action == LocalBindingAction::Auto
                            && binding
                                .target_base_model_id
                                .as_deref()
                                .is_some_and(|target| normalize_raw_model(target) == norm)
                    }))
            {
                return Ok(base.to_string());
            }
        }
        if let Some(base) = ctx.resolver.resolve_base_model_id(clean_id) {
            return Ok(base);
        }
        if canonical.is_some()
            && get_local_model_pricing_sqlx(self.kernel.pool(), clean_id)
                .await?
                .is_some()
        {
            return Ok(clean_id.to_string());
        }
        Err(AppError::Validation(
            "该模型尚未归并到规范底座，请先手动改绑底座后再打标签".to_string(),
        ))
    }
}

fn find_active_rebind_target(bindings: &[LocalModelBinding], model_id: &str) -> Option<String> {
    let norm = normalize_raw_model(model_id);
    if norm.is_empty() {
        return None;
    }
    bindings
        .iter()
        .filter(|binding| binding.action == LocalBindingAction::Rebind)
        .filter_map(|binding| binding.target_base_model_id.as_deref())
        .map(str::trim)
        .find(|target| !target.is_empty() && normalize_raw_model(target) == norm)
        .map(str::to_string)
}

fn find_rebind_target_for_raw(bindings: &[LocalModelBinding], raw_model: &str) -> Option<String> {
    let norm = normalize_raw_model(raw_model);
    if norm.is_empty() {
        return None;
    }
    bindings
        .iter()
        .find(|binding| {
            binding.raw_model_norm == norm && binding.action == LocalBindingAction::Rebind
        })
        .and_then(|binding| binding.target_base_model_id.as_deref())
        .map(str::trim)
        .filter(|target| !target.is_empty())
        .map(str::to_string)
}

fn normalize_rebind_target<'a>(
    raw_model: &str,
    target_model_id: Option<&'a str>,
) -> AppResult<Option<&'a str>> {
    if raw_model.trim().is_empty() {
        return Err(AppError::Validation("原始模型名称不能为空".to_string()));
    }
    Ok(target_model_id.map(str::trim).filter(|s| !s.is_empty()))
}

fn entry_base_id(entry: &ModelPriceEntryDto) -> Option<String> {
    entry
        .matched_model_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| {
            entry
                .model_patterns
                .first()
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
        })
        .or_else(|| {
            let raw = entry.raw_model.trim();
            (!raw.is_empty()).then_some(raw)
        })
        .map(|s| s.to_string())
}

fn reference_prices_cny(
    row: &crate::backend::store::conversations::local_pricing_repo::LocalModelPricing,
    rate: f64,
) -> Option<LocalOverridePrice> {
    let input = row.ref_raw_input_per_million.unwrap_or(0.0);
    let output = row.ref_raw_output_per_million.unwrap_or(0.0);
    if input <= 0.0 && output <= 0.0 {
        return None;
    }
    let multiplier = cny_multiplier(row.ref_raw_currency.as_deref(), rate);
    Some(LocalOverridePrice {
        currency: "CNY".to_string(),
        input_per_million: input * multiplier,
        cache_read_per_million: row.ref_raw_cache_read_per_million.unwrap_or(0.0) * multiplier,
        cache_write_per_million: row.ref_raw_cache_write_per_million.unwrap_or(0.0) * multiplier,
        reasoning_per_million: row.ref_raw_reasoning_per_million.unwrap_or(0.0) * multiplier,
        output_per_million: output * multiplier,
    })
}

fn bundled_prices_cny(base_id: &str, rate: f64) -> Option<LocalOverridePrice> {
    let bundled = PriceCatalog::bundled_with_rate(rate);
    let resolved = bundled.resolve_model("", base_id)?;
    let entry = resolved.entry;
    Some(LocalOverridePrice {
        currency: "CNY".to_string(),
        input_per_million: entry.input_per_million,
        cache_read_per_million: entry.cache_read_per_million,
        cache_write_per_million: entry.cache_write_per_million,
        reasoning_per_million: entry.reasoning_per_million,
        output_per_million: entry.output_per_million,
    })
}

/// The single production pricing fetcher: resolves the live rate (falling back to
/// the stored one), loads the source-scoped on-disk reference catalog, then runs
/// the configured source fetch. Shared by lazy pricing, rebind pricing and the
/// explicit online sync.
pub(crate) fn network_pricing_fetcher(
    db_path: PathBuf,
    source: PricingCatalogSource,
) -> impl FnOnce(f64) -> (f64, TieredFetchOutcome) + Send + 'static {
    move |stored_rate| {
        let rate = if source.is_remote_http() {
            fetch_usd_to_cny_rate().unwrap_or(stored_rate)
        } else {
            stored_rate
        };
        let cache = PricingCache::for_db_path_and_source(&db_path, &source).load();
        let outcome = fetch_pricing_catalog_for_source(&source, rate, cache.entries.clone());
        (rate, outcome)
    }
}

#[cfg(test)]
#[path = "conversation_pricing_tests.rs"]
mod tests;

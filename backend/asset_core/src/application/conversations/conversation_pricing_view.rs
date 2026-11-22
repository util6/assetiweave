use crate::backend::domain::conversations::local_pricing::{
    normalize_raw_model, LocalPricingResolver, LocalPricingRow,
};
use crate::backend::domain::conversations::pricing::MatchSource;
use crate::backend::domain::conversations::usage::ModelPriceEntryDto;
use crate::backend::store::conversations::usage_turn_repo::DistinctUsageModelInfo;
use std::collections::HashSet;

pub(super) struct ActivePricingContext {
    pub(super) rate: f64,
    pub(super) channel: String,
    pub(super) version: String,
    pub(super) last_updated: String,
    pub(super) resolver: LocalPricingResolver,
    pub(super) local_rows: Vec<LocalPricingRow>,
}

pub(super) fn round_cny(value: f64) -> f64 {
    (value * 100.0).round() / 100.0
}

fn dto_from_resolved(
    provider: String,
    raw_model: String,
    resolved: Option<&crate::backend::domain::conversations::local_pricing::ResolvedLocalPrice>,
) -> ModelPriceEntryDto {
    match resolved {
        Some(resolved) => {
            let ignored = resolved.match_source == MatchSource::Ignored;
            ModelPriceEntryDto {
                provider,
                model_patterns: vec![raw_model.clone()],
                currency: "CNY".to_string(),
                input_per_million: round_cny(resolved.prices.input_per_million),
                cache_read_per_million: round_cny(resolved.prices.cache_read_per_million),
                cache_write_per_million: round_cny(resolved.prices.cache_write_per_million),
                output_per_million: round_cny(resolved.prices.output_per_million),
                reasoning_per_million: round_cny(resolved.prices.reasoning_per_million),
                raw_currency: resolved.raw_currency.clone(),
                raw_input_per_million: resolved.raw_input_per_million,
                raw_output_per_million: resolved.raw_output_per_million,
                raw_model,
                matched_model_id: resolved.base_model_id.clone(),
                match_source: resolved.match_source.as_str().to_string(),
                price_locked: resolved.price_locked,
                is_ignored: ignored,
                is_manual_rebind: resolved.match_source == MatchSource::ManualRebind,
            }
        }
        None => ModelPriceEntryDto {
            provider,
            model_patterns: vec![raw_model.clone()],
            currency: "CNY".to_string(),
            input_per_million: 0.0,
            cache_read_per_million: 0.0,
            cache_write_per_million: 0.0,
            output_per_million: 0.0,
            reasoning_per_million: 0.0,
            raw_currency: None,
            raw_input_per_million: None,
            raw_output_per_million: None,
            raw_model,
            matched_model_id: None,
            match_source: "unmatched".to_string(),
            price_locked: false,
            is_ignored: false,
            is_manual_rebind: false,
        },
    }
}

fn local_row_dto(ctx: &ActivePricingContext, row: &LocalPricingRow) -> ModelPriceEntryDto {
    let resolved = ctx.resolver.resolve_base(&row.base_model_id);
    dto_from_resolved(
        row.provider.clone(),
        row.base_model_id.clone(),
        resolved.as_ref(),
    )
}

/// Builds the "local used models" table. Only local rows and actually-used models are
/// included — never the thousands-of-rows remote catalog.
pub(super) fn build_local_pricing_entries(
    ctx: &ActivePricingContext,
    distinct_local: Vec<DistinctUsageModelInfo>,
) -> Vec<ModelPriceEntryDto> {
    let mut entries = Vec::new();
    let mut seen_usage = HashSet::new();
    let mut seen_base = HashSet::new();

    for item in distinct_local {
        let usage_key = format!(
            "{}::{}",
            item.provider.trim().to_ascii_lowercase(),
            normalize_raw_model(&item.model)
        );
        if !seen_usage.insert(usage_key) {
            continue;
        }
        let resolved = ctx.resolver.resolve(&item.provider, &item.model);
        // Dedupe usage-derived rows and local pricing rows on the same normalized
        // base model id, so a lazily-priced model never shows up twice.
        let base_key = resolved
            .as_ref()
            .and_then(|resolved| resolved.base_model_id.as_deref())
            .map(normalize_raw_model)
            .filter(|key| !key.is_empty())
            .unwrap_or_else(|| normalize_raw_model(&item.model));
        if !seen_base.insert(base_key) {
            continue;
        }
        entries.push(dto_from_resolved(
            item.provider,
            item.model,
            resolved.as_ref(),
        ));
    }

    for row in &ctx.local_rows {
        let key = normalize_raw_model(&row.base_model_id);
        if !seen_base.insert(key) {
            continue;
        }
        entries.push(local_row_dto(ctx, row));
    }

    let is_unpriced = |e: &ModelPriceEntryDto| {
        !e.is_ignored
            && (e.matched_model_id.is_none()
                || (!e.price_locked && e.input_per_million <= 0.0 && e.output_per_million <= 0.0))
    };

    entries.sort_by(|a, b| {
        is_unpriced(b)
            .cmp(&is_unpriced(a))
            .then_with(|| {
                a.provider
                    .to_ascii_lowercase()
                    .cmp(&b.provider.to_ascii_lowercase())
            })
            .then_with(|| a.provider.cmp(&b.provider))
            .then_with(|| {
                a.raw_model
                    .to_ascii_lowercase()
                    .cmp(&b.raw_model.to_ascii_lowercase())
            })
            .then_with(|| a.raw_model.cmp(&b.raw_model))
    });

    entries
}

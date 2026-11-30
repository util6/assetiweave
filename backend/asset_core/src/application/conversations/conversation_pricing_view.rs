use crate::backend::domain::conversations::local_pricing::{
    normalize_raw_model, LocalPricingResolver, LocalPricingRow,
};
use crate::backend::domain::conversations::model_tags::{
    resolve_ordered_tags, ModelTagDefinitionDto,
};
use crate::backend::domain::conversations::pricing::{
    canonical_base_model, strip_date_suffix, MatchSource,
};
use crate::backend::domain::conversations::usage::{
    BaseModelEntryDto, ModelPriceEntryDto, RawModelBindingEntryDto,
};
use crate::backend::store::conversations::local_model_binding_repo::LocalModelBinding;
use crate::backend::store::conversations::usage_turn_repo::DistinctUsageModelInfo;
use std::collections::{HashMap, HashSet};

pub(super) struct ActivePricingContext {
    pub(super) rate: f64,
    pub(super) channel: String,
    pub(super) version: String,
    pub(super) last_updated: String,
    pub(super) resolver: LocalPricingResolver,
    pub(super) local_rows: Vec<LocalPricingRow>,
    pub(super) bindings: Vec<LocalModelBinding>,
    pub(super) model_tags: Vec<ModelTagDefinitionDto>,
}

pub(super) fn round_cny(value: f64) -> f64 {
    (value * 100.0).round() / 100.0
}

fn ordered_tag_ids(ctx: &ActivePricingContext, raw_tag_ids: &[String]) -> Vec<String> {
    resolve_ordered_tags(raw_tag_ids, &ctx.model_tags)
        .into_iter()
        .map(|tag| tag.id)
        .collect()
}

fn dto_from_resolved(
    ctx: &ActivePricingContext,
    provider: String,
    raw_model: String,
    resolved: Option<&crate::backend::domain::conversations::local_pricing::ResolvedLocalPrice>,
) -> ModelPriceEntryDto {
    match resolved {
        Some(resolved) => {
            let ignored = resolved.match_source == MatchSource::Ignored;
            let tag_ids = if ignored {
                Vec::new()
            } else {
                resolved
                    .base_model_id
                    .as_deref()
                    .map(|base| ordered_tag_ids(ctx, ctx.resolver.base_tag_ids(base)))
                    .unwrap_or_default()
            };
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
                tag_ids,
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
            tag_ids: Vec::new(),
        },
    }
}

fn local_row_dto(ctx: &ActivePricingContext, row: &LocalPricingRow) -> ModelPriceEntryDto {
    let resolved = ctx
        .resolver
        .resolve_base(&row.base_model_id)
        .or_else(|| ctx.resolver.resolve(&row.provider, &row.base_model_id));
    let mut dto = dto_from_resolved(
        ctx,
        row.provider.clone(),
        row.base_model_id.clone(),
        resolved.as_ref(),
    );
    if dto.matched_model_id.is_none() && !dto.is_ignored {
        dto.matched_model_id = Some(row.base_model_id.clone());
        dto.match_source = "auto_matched".to_string();
    }
    if dto.tag_ids.is_empty() && !dto.is_ignored {
        dto.tag_ids = ordered_tag_ids(ctx, &row.tag_ids);
    }
    dto
}

/// One raw model spelling to render, merged from the binding ledger and the usage
/// rollup. Identity is the raw model name — several spellings of the same base model
/// are deliberately kept as separate rows.
struct RawModelCandidate {
    raw_model: String,
    provider: String,
}

/// Two base ids name the same pricing row when they differ only by a date stamp.
fn same_pricing_base(left: &str, right: &str) -> bool {
    if left == right {
        return true;
    }
    strip_date_suffix(left).as_deref() == Some(right)
        || strip_date_suffix(right).as_deref() == Some(left)
}

pub(super) struct PricingCatalogViews {
    pub(super) local_models: Vec<ModelPriceEntryDto>,
    pub(super) raw_models: Vec<RawModelBindingEntryDto>,
    pub(super) base_models: Vec<BaseModelEntryDto>,
}

fn compare_ascii_ci(left: &str, right: &str) -> std::cmp::Ordering {
    left.to_ascii_lowercase()
        .cmp(&right.to_ascii_lowercase())
        .then_with(|| left.cmp(right))
}

fn collect_raw_model_candidates(
    ctx: &ActivePricingContext,
    distinct_local: Vec<DistinctUsageModelInfo>,
) -> Vec<RawModelCandidate> {
    let mut candidates: Vec<RawModelCandidate> = Vec::new();
    let mut by_key: HashMap<String, usize> = HashMap::new();

    for binding in &ctx.bindings {
        let raw_model = if binding.raw_model.trim().is_empty() {
            binding.raw_model_norm.trim()
        } else {
            binding.raw_model.trim()
        };
        let key = normalize_raw_model(raw_model);
        if key.is_empty() || by_key.contains_key(&key) {
            continue;
        }
        by_key.insert(key, candidates.len());
        candidates.push(RawModelCandidate {
            raw_model: raw_model.to_string(),
            provider: binding.provider.trim().to_string(),
        });
    }

    for item in distinct_local {
        let raw_model = item.model.trim();
        let key = normalize_raw_model(raw_model);
        if key.is_empty() {
            continue;
        }
        match by_key.get(&key) {
            Some(&index) => {
                let candidate = &mut candidates[index];
                if candidate.provider.is_empty() && !item.provider.trim().is_empty() {
                    candidate.provider = item.provider.trim().to_string();
                }
            }
            None => {
                by_key.insert(key, candidates.len());
                candidates.push(RawModelCandidate {
                    raw_model: raw_model.to_string(),
                    provider: item.provider.trim().to_string(),
                });
            }
        }
    }

    candidates
}

fn build_raw_models(
    ctx: &ActivePricingContext,
    candidates: &[RawModelCandidate],
) -> Vec<RawModelBindingEntryDto> {
    let mut raw_models: Vec<RawModelBindingEntryDto> = candidates
        .iter()
        .map(|candidate| {
            let (matched_model_id, source, is_ignored) =
                ctx.resolver.resolve_raw_binding(&candidate.raw_model);
            let is_manual_rebind = !is_ignored && source == Some(MatchSource::ManualRebind);
            let match_source = if is_ignored {
                "ignored"
            } else if is_manual_rebind {
                "manual_rebind"
            } else if matched_model_id.is_some() {
                "auto_matched"
            } else {
                "unmatched"
            };
            RawModelBindingEntryDto {
                provider: candidate.provider.clone(),
                raw_model: candidate.raw_model.clone(),
                matched_model_id,
                match_source: match_source.to_string(),
                is_ignored,
                is_manual_rebind,
            }
        })
        .collect();

    let rank = |entry: &RawModelBindingEntryDto| -> u8 {
        if !entry.is_ignored && entry.matched_model_id.is_none() {
            0
        } else if !entry.is_ignored {
            1
        } else {
            2
        }
    };

    raw_models.sort_by(|a, b| {
        rank(a)
            .cmp(&rank(b))
            .then_with(|| compare_ascii_ci(&a.provider, &b.provider))
            .then_with(|| compare_ascii_ci(&a.raw_model, &b.raw_model))
    });

    raw_models
}

struct BaseAccumulator {
    base_model_id: String,
    norm_key: String,
    provider: String,
    raw_models: Vec<String>,
}

/// Returns true when a legacy `local_model_pricing` row is already superseded by an
/// explicit user decision (`ignore` or `rebind` away to another base) on a matching raw spelling.
fn is_superseded_by_raw_binding(
    raw_model: &str,
    is_ignored: bool,
    is_manual_rebind: bool,
    base_norm: &str,
) -> bool {
    if !(is_ignored || is_manual_rebind) {
        return false;
    }
    let raw_norm = normalize_raw_model(raw_model);
    if same_pricing_base(&raw_norm, base_norm) {
        return true;
    }
    canonical_base_model(raw_model)
        .is_some_and(|canonical| same_pricing_base(&normalize_raw_model(&canonical), base_norm))
}

fn collect_orphan_local_rows<'a>(
    ctx: &'a ActivePricingContext,
    active_bases: &[String],
    raw_states: &[(&str, bool, bool)],
) -> Vec<&'a LocalPricingRow> {
    let mut seen_orphan = HashSet::new();
    let mut orphans = Vec::new();
    for row in &ctx.local_rows {
        let has_valid_tags = !ordered_tag_ids(ctx, &row.tag_ids).is_empty();
        if !row.is_effective() && !has_valid_tags {
            continue;
        }
        let base_norm = normalize_raw_model(&row.base_model_id);
        if base_norm.is_empty() || !seen_orphan.insert(base_norm.clone()) {
            continue;
        }
        if active_bases
            .iter()
            .any(|active| same_pricing_base(active, &base_norm))
            || raw_states
                .iter()
                .any(|(raw, is_ignored, is_manual_rebind)| {
                    is_superseded_by_raw_binding(raw, *is_ignored, *is_manual_rebind, &base_norm)
                })
        {
            continue;
        }
        orphans.push(row);
    }
    orphans
}

fn build_base_models(
    ctx: &ActivePricingContext,
    raw_models: &[RawModelBindingEntryDto],
) -> Vec<BaseModelEntryDto> {
    let mut acc: Vec<BaseAccumulator> = Vec::new();

    for entry in raw_models {
        if entry.is_ignored {
            continue;
        }
        let Some(base_id) = entry.matched_model_id.as_deref().map(str::trim) else {
            continue;
        };
        if base_id.is_empty() {
            continue;
        }
        let norm_key = normalize_raw_model(base_id);
        if norm_key.is_empty() {
            continue;
        }
        if let Some(existing) = acc
            .iter_mut()
            .find(|item| same_pricing_base(&item.norm_key, &norm_key))
        {
            if strip_date_suffix(&existing.norm_key).as_deref() == Some(norm_key.as_str()) {
                existing.base_model_id = base_id.to_string();
                existing.norm_key = norm_key;
            }
            if existing.provider.trim().is_empty() && !entry.provider.trim().is_empty() {
                existing.provider = entry.provider.trim().to_string();
            }
            existing.raw_models.push(entry.raw_model.clone());
        } else {
            acc.push(BaseAccumulator {
                base_model_id: base_id.to_string(),
                norm_key,
                provider: entry.provider.trim().to_string(),
                raw_models: vec![entry.raw_model.clone()],
            });
        }
    }

    let active_bases: Vec<String> = acc.iter().map(|item| item.norm_key.clone()).collect();
    let raw_states: Vec<(&str, bool, bool)> = raw_models
        .iter()
        .map(|entry| {
            (
                entry.raw_model.as_str(),
                entry.is_ignored,
                entry.is_manual_rebind,
            )
        })
        .collect();
    for row in collect_orphan_local_rows(ctx, &active_bases, &raw_states) {
        let base_norm = normalize_raw_model(&row.base_model_id);
        acc.push(BaseAccumulator {
            base_model_id: row.base_model_id.trim().to_string(),
            norm_key: base_norm,
            provider: row.provider.trim().to_string(),
            raw_models: Vec::new(),
        });
    }

    let mut base_models: Vec<BaseModelEntryDto> = acc
        .into_iter()
        .map(|mut item| {
            item.raw_models.sort_by(|a, b| compare_ascii_ci(a, b));
            item.raw_models.dedup();
            let provider = ctx
                .resolver
                .row(&item.base_model_id)
                .map(|row| row.provider.trim().to_string())
                .filter(|p| !p.is_empty())
                .unwrap_or(item.provider);
            let resolved = ctx
                .resolver
                .resolve_base_effective(&provider, &item.base_model_id);
            let tag_ids = ordered_tag_ids(ctx, ctx.resolver.base_tag_ids(&item.base_model_id));
            BaseModelEntryDto {
                base_model_id: item.base_model_id,
                provider,
                raw_models: item.raw_models,
                currency: "CNY".to_string(),
                input_per_million: round_cny(resolved.prices.input_per_million),
                cache_read_per_million: round_cny(resolved.prices.cache_read_per_million),
                cache_write_per_million: round_cny(resolved.prices.cache_write_per_million),
                output_per_million: round_cny(resolved.prices.output_per_million),
                reasoning_per_million: round_cny(resolved.prices.reasoning_per_million),
                raw_currency: resolved.raw_currency,
                raw_input_per_million: resolved.raw_input_per_million,
                raw_output_per_million: resolved.raw_output_per_million,
                price_locked: resolved.price_locked,
                tag_ids,
            }
        })
        .collect();

    let is_unpriced = |entry: &BaseModelEntryDto| {
        !entry.price_locked && entry.input_per_million <= 0.0 && entry.output_per_million <= 0.0
    };
    base_models.sort_by(|a, b| {
        is_unpriced(b)
            .cmp(&is_unpriced(a))
            .then_with(|| compare_ascii_ci(&a.provider, &b.provider))
            .then_with(|| compare_ascii_ci(&a.base_model_id, &b.base_model_id))
    });

    base_models
}

/// Builds all three catalog views (`local_models` compatibility view, pure-binding `raw_models`,
/// and deduplicated `base_models`) from one snapshot of `ActivePricingContext` + observed usage.
pub(super) fn build_pricing_catalog_views(
    ctx: &ActivePricingContext,
    distinct_local: Vec<DistinctUsageModelInfo>,
) -> PricingCatalogViews {
    let candidates = collect_raw_model_candidates(ctx, distinct_local);
    let raw_models = build_raw_models(ctx, &candidates);
    let base_models = build_base_models(ctx, &raw_models);
    let local_models = build_local_entries_from_candidates(ctx, candidates);

    PricingCatalogViews {
        local_models,
        raw_models,
        base_models,
    }
}

/// Builds the legacy compatibility "local used models" table from pre-collected raw candidates.
fn build_local_entries_from_candidates(
    ctx: &ActivePricingContext,
    candidates: Vec<RawModelCandidate>,
) -> Vec<ModelPriceEntryDto> {
    let mut entries: Vec<ModelPriceEntryDto> = candidates
        .into_iter()
        .map(|candidate| {
            let resolved = ctx
                .resolver
                .resolve(&candidate.provider, &candidate.raw_model);
            dto_from_resolved(
                ctx,
                candidate.provider,
                candidate.raw_model,
                resolved.as_ref(),
            )
        })
        .collect();

    // Orphan bases: effective (locked or reference-priced) or tagged rows nobody points at —
    // a locked manual price or tagged canonical base whose raw model is gone, or a rebind target
    // with no raw left — would otherwise disappear entirely. Empty rows or rows superseded by a
    // manual rebind / ignore decision stay hidden.
    let pointed_at: Vec<String> = entries
        .iter()
        .filter_map(|entry| entry.matched_model_id.as_deref())
        .map(normalize_raw_model)
        .collect();
    let raw_states: Vec<(String, bool, bool)> = entries
        .iter()
        .map(|entry| {
            (
                entry.raw_model.clone(),
                entry.is_ignored,
                entry.is_manual_rebind,
            )
        })
        .collect();
    let raw_state_refs: Vec<(&str, bool, bool)> = raw_states
        .iter()
        .map(|(raw, ignored, rebound)| (raw.as_str(), *ignored, *rebound))
        .collect();
    for row in collect_orphan_local_rows(ctx, &pointed_at, &raw_state_refs) {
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

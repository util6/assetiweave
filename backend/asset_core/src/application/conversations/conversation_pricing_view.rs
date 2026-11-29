use crate::backend::domain::conversations::local_pricing::{
    normalize_raw_model, LocalPricingResolver, LocalPricingRow,
};
use crate::backend::domain::conversations::model_tags::{
    resolve_ordered_tags, ModelTagDefinitionDto,
};
use crate::backend::domain::conversations::pricing::{strip_date_suffix, MatchSource};
use crate::backend::domain::conversations::usage::ModelPriceEntryDto;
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

/// Builds the "local used models" table: one row per distinct raw model spelling,
/// plus priced bases that no raw model points at any more.
///
/// Row set = `local_model_bindings` ∪ `conversation_turns` distinct raw models, keyed
/// by [`normalize_raw_model`]. The ledger wins on conflict (it owns the display
/// spelling and provider); usage only fills in raw models the ledger has never seen.
/// All pricing decisions come from [`LocalPricingResolver::resolve`], i.e. the merged
/// canonical base — never from the display name.
pub(super) fn build_local_pricing_entries(
    ctx: &ActivePricingContext,
    distinct_local: Vec<DistinctUsageModelInfo>,
) -> Vec<ModelPriceEntryDto> {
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
    // with no raw left — would otherwise disappear entirely. Empty rows carry no price or tags
    // and stay hidden.
    let pointed_at: Vec<String> = entries
        .iter()
        .filter_map(|entry| entry.matched_model_id.as_deref())
        .map(normalize_raw_model)
        .collect();
    let mut seen_orphan = HashSet::new();
    for row in &ctx.local_rows {
        let has_valid_tags = !ordered_tag_ids(ctx, &row.tag_ids).is_empty();
        if !row.is_effective() && !has_valid_tags {
            continue;
        }
        let base = normalize_raw_model(&row.base_model_id);
        if base.is_empty() || !seen_orphan.insert(base.clone()) {
            continue;
        }
        if pointed_at
            .iter()
            .any(|pointed| same_pricing_base(pointed, &base))
            || entries
                .iter()
                .any(|entry| entry.is_ignored && normalize_raw_model(&entry.raw_model) == base)
        {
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

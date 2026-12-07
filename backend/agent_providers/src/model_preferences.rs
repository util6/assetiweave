//! Pure model-preference projection shared by both model read paths.
//!
//! The user edits three orthogonal things in the runtime detail panel: favorites
//! (pin to the top), hidden flags (exclude from selectors) and explicit ordering.
//! They are persisted per instance by [`crate::repository::ProviderRepository`]
//! and applied here so card translation (`discover_models_cached`) and prompt
//! optimization / agent selection (`discover_models`) see exactly the same list.
//!
//! Hiding never deletes a model from the control-plane snapshot: the detail panel
//! still needs to list hidden models so the user can unhide them. Only the two
//! application-facing readers filter.

use std::collections::HashSet;

use agent_contracts::{InstanceModelPreferences, ModelDescriptor};

/// Applies `prefs` to `models`.
///
/// Rules, in order:
/// 1. models whose preference is `hidden` are removed;
/// 2. `favorite` models are pinned to the top, in preference order;
/// 3. remaining listed models follow in preference order;
/// 4. unlisted models keep their discovered order at the tail.
pub fn apply_model_preferences(
    models: Vec<ModelDescriptor>,
    prefs: &InstanceModelPreferences,
) -> Vec<ModelDescriptor> {
    if prefs.models.is_empty() {
        return models;
    }
    let hidden: HashSet<&str> = prefs
        .models
        .iter()
        .filter(|entry| entry.hidden)
        .map(|entry| entry.slug.as_str())
        .collect();
    let by_slug: std::collections::HashMap<&str, &ModelDescriptor> = models
        .iter()
        .map(|model| (model.slug.as_str(), model))
        .collect();

    let mut ordered: Vec<ModelDescriptor> = Vec::with_capacity(models.len());
    let mut emitted: HashSet<&str> = HashSet::new();

    for want_favorite in [true, false] {
        for entry in &prefs.models {
            if entry.hidden || entry.favorite != want_favorite {
                continue;
            }
            if let Some(model) = by_slug.get(entry.slug.as_str()) {
                if emitted.insert(model.slug.as_str()) {
                    ordered.push((*model).clone());
                }
            }
        }
    }
    for model in &models {
        if hidden.contains(model.slug.as_str()) {
            continue;
        }
        if emitted.insert(model.slug.as_str()) {
            ordered.push(model.clone());
        }
    }
    ordered
}

#[cfg(test)]
#[path = "model_preferences_tests.rs"]
mod tests;

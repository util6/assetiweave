//! Declarative configuration handling for ACP sessions.
//!
//! ACP agents may advertise configuration options late (after `session/new` or after a model
//! run), and several providers use the literal `"Default"` sentinel for "reset to the provider
//! default". Both must be handled without crashing or sending meaningless model IDs upstream.

use std::collections::BTreeMap;

use agent_contracts::{
    is_default_model_sentinel, ModelDescriptor, ProviderOptionDescriptor, ProviderOptionSelection,
};

/// Result of resolving a requested model/option selection against advertised capabilities.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct CleanedSelection {
    /// Model to send upstream. `None` means "reset to provider default" (never sent literally).
    pub model: Option<String>,
    /// Options that are actually advertised by the provider; unknown selections are dropped.
    pub options: BTreeMap<String, ProviderOptionSelection>,
}

/// Returns the stable identifier of a provider option descriptor.
pub fn option_id(descriptor: &ProviderOptionDescriptor) -> &str {
    match descriptor {
        ProviderOptionDescriptor::Select { id, .. }
        | ProviderOptionDescriptor::Boolean { id, .. } => id,
    }
}

/// Merges late-advertised options into `existing` by identifier.
///
/// Options that were advertised previously but are absent from `incoming` are retained: ACP
/// agents often send partial updates, and replacing the full set would make the UI flicker.
/// Returns `true` when the visible option set changed.
pub fn merge_config_options(
    existing: &mut Vec<ProviderOptionDescriptor>,
    incoming: &[ProviderOptionDescriptor],
) -> bool {
    let mut changed = false;
    for option in incoming {
        let id = option_id(option);
        if let Some(slot) = existing.iter_mut().find(|current| option_id(current) == id) {
            if slot != option {
                *slot = option.clone();
                changed = true;
            }
        } else {
            existing.push(option.clone());
            changed = true;
        }
    }
    changed
}

/// Resolves a requested model against the models advertised for the session.
///
/// - The `"Default"` sentinel and empty values resolve to `None` (reset to default).
/// - When the provider advertised models and the requested one is absent, `None` is returned so
///   the caller can skip `session/set_model` instead of failing the turn.
/// - When no catalog is available yet, the requested model is forwarded unchanged.
pub fn resolve_model_choice(requested: &str, advertised: &[ModelDescriptor]) -> Option<String> {
    let trimmed = requested.trim();
    if trimmed.is_empty() || is_default_model_sentinel(trimmed) {
        return None;
    }
    if advertised.is_empty() {
        return Some(trimmed.to_string());
    }
    advertised
        .iter()
        .find(|model| model.slug == trimmed || model.aliases.iter().any(|alias| alias == trimmed))
        .map(|model| model.slug.clone())
}

/// Drops selections for options the provider does not currently advertise.
pub fn filter_option_selections(
    requested: &BTreeMap<String, ProviderOptionSelection>,
    advertised: &[ProviderOptionDescriptor],
) -> BTreeMap<String, ProviderOptionSelection> {
    let advertised_ids: Vec<&str> = advertised.iter().map(option_id).collect();
    requested
        .iter()
        .filter(|(id, _)| advertised_ids.contains(&id.as_str()))
        .map(|(id, value)| (id.clone(), value.clone()))
        .collect()
}

/// Applies sentinel cleanup and unadvertised-option filtering in one step.
pub fn clean_selection(
    requested_model: &str,
    requested_options: &BTreeMap<String, ProviderOptionSelection>,
    advertised_models: &[ModelDescriptor],
    advertised_options: &[ProviderOptionDescriptor],
) -> CleanedSelection {
    CleanedSelection {
        model: resolve_model_choice(requested_model, advertised_models),
        options: filter_option_selections(requested_options, advertised_options),
    }
}

#[cfg(test)]
#[path = "config_options_tests.rs"]
mod tests;

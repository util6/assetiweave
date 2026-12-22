//! Helpers for resolving and marking dynamically probed Claude models.
//!
//! No static model list is bundled here: available models come strictly from
//! live protocol discovery or explicit user-added custom entries.

use agent_contracts::ModelDescriptor;

/// Resolves a user-facing alias to the CLI model id.
pub fn resolve_model_id(models: &[ModelDescriptor], requested: &str) -> Option<String> {
    if requested.trim().is_empty() || agent_contracts::is_default_model_sentinel(requested) {
        return None;
    }
    let lower = requested.to_ascii_lowercase();
    for model in models {
        if model.slug.to_ascii_lowercase() == lower
            || model
                .aliases
                .iter()
                .any(|alias| alias.to_ascii_lowercase() == lower)
        {
            return Some(model.slug.clone());
        }
    }
    Some(requested.to_string())
}

/// Marks the user's configured default model without fabricating a hardcoded fallback.
///
/// When `default_model` matches one of the probed models (by slug or alias), that entry becomes
/// the sole default. Otherwise the protocol-reported `is_default` flags are left untouched.
pub fn with_default(
    mut models: Vec<ModelDescriptor>,
    default_model: Option<&str>,
) -> Vec<ModelDescriptor> {
    let Some(selected) = default_model
        .map(str::trim)
        .filter(|model| !model.is_empty())
        .map(str::to_ascii_lowercase)
    else {
        return models;
    };
    let matched = models.iter().any(|model| {
        model.slug.eq_ignore_ascii_case(&selected)
            || model
                .aliases
                .iter()
                .any(|alias| alias.eq_ignore_ascii_case(&selected))
    });
    if !matched {
        return models;
    }
    for model in &mut models {
        model.is_default = model.slug.eq_ignore_ascii_case(&selected)
            || model
                .aliases
                .iter()
                .any(|alias| alias.eq_ignore_ascii_case(&selected));
    }
    models
}

#[cfg(test)]
#[path = "models_tests.rs"]
mod tests;

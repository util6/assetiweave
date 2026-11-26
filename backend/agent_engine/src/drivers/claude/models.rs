//! Static Claude model catalog with per-instance custom models.

use agent_contracts::{
    ModelDescriptor, ProviderInstanceConfig, ProviderOptionChoice, ProviderOptionDescriptor,
};

struct ClaudeModelSpec {
    slug: &'static str,
    name: &'static str,
    aliases: &'static [&'static str],
    is_legacy: bool,
    context_window: u32,
}

const CLAUDE_MODELS: [ClaudeModelSpec; 8] = [
    ClaudeModelSpec {
        slug: "claude-opus-5-5",
        name: "Claude Opus 5.5",
        aliases: &["opus", "opus-5.5", "claude-opus-5.5"],
        is_legacy: false,
        context_window: 1_000_000,
    },
    ClaudeModelSpec {
        slug: "claude-sonnet-5-5",
        name: "Claude Sonnet 5.5",
        aliases: &["sonnet", "sonnet-5.5", "claude-sonnet-5.5"],
        is_legacy: false,
        context_window: 1_000_000,
    },
    ClaudeModelSpec {
        slug: "claude-fable-5-2",
        name: "Claude Fable 5.2",
        aliases: &["fable", "fable-5.2", "claude-fable-5.2"],
        is_legacy: false,
        context_window: 1_000_000,
    },
    ClaudeModelSpec {
        slug: "claude-haiku-5-5",
        name: "Claude Haiku 5.5",
        aliases: &["haiku", "haiku-5.5", "claude-haiku-5.5"],
        is_legacy: false,
        context_window: 200_000,
    },
    ClaudeModelSpec {
        slug: "claude-opus-5",
        name: "Claude Opus 5",
        aliases: &["opus-5", "claude-opus-5.0"],
        is_legacy: true,
        context_window: 1_000_000,
    },
    ClaudeModelSpec {
        slug: "claude-sonnet-5",
        name: "Claude Sonnet 5",
        aliases: &["sonnet-5", "claude-sonnet-5.0"],
        is_legacy: true,
        context_window: 1_000_000,
    },
    ClaudeModelSpec {
        slug: "claude-opus-4-8",
        name: "Claude Opus 4.8",
        aliases: &["opus-4.8"],
        is_legacy: true,
        context_window: 1_000_000,
    },
    ClaudeModelSpec {
        slug: "claude-haiku-4-5",
        name: "Claude Haiku 4.5",
        aliases: &["haiku-4.5"],
        is_legacy: true,
        context_window: 200_000,
    },
];

const EFFORT_LEVELS: [(&str, &str); 6] = [
    ("low", "Low"),
    ("medium", "Medium"),
    ("high", "High"),
    ("xhigh", "Extra High"),
    ("max", "Max"),
    ("ultrathink", "Ultrathink"),
];

fn effort_descriptor(default_effort: &str) -> ProviderOptionDescriptor {
    ProviderOptionDescriptor::Select {
        id: "effort".to_string(),
        label: "Reasoning".to_string(),
        description: None,
        options: std::iter::once(ProviderOptionChoice {
            id: "default".to_string(),
            label: "Default".to_string(),
            description: None,
            is_default: true,
        })
        .chain(
            EFFORT_LEVELS
                .iter()
                .map(|(id, label)| ProviderOptionChoice {
                    id: (*id).to_string(),
                    label: (*label).to_string(),
                    description: None,
                    is_default: false,
                }),
        )
        .collect(),
        current_value: Some(default_effort.to_string()),
        role: None,
    }
}

fn spec_to_descriptor(spec: &ClaudeModelSpec) -> ModelDescriptor {
    let mut model = ModelDescriptor::simple(spec.slug, spec.name);
    model.aliases = spec
        .aliases
        .iter()
        .map(|alias| (*alias).to_string())
        .collect();
    model.is_legacy = spec.is_legacy;
    model.context_window = Some(spec.context_window);
    if !spec.is_legacy {
        model.option_descriptors.push(effort_descriptor("default"));
    }
    model
}

/// Returns the bundled Claude catalog.
pub fn default_models() -> Vec<ModelDescriptor> {
    CLAUDE_MODELS
        .iter()
        .map(spec_to_descriptor)
        .collect::<Vec<_>>()
}

/// Appends an instance's custom model when it is not already part of the catalog.
pub fn models_for_instance(config: &ProviderInstanceConfig) -> Vec<ModelDescriptor> {
    let mut models = default_models();
    let Some(custom) = config
        .default_model
        .as_deref()
        .map(str::trim)
        .filter(|model| !model.is_empty())
    else {
        return models;
    };
    let known = models.iter().any(|model| {
        model.slug.eq_ignore_ascii_case(custom)
            || model
                .aliases
                .iter()
                .any(|alias| alias.eq_ignore_ascii_case(custom))
    });
    if !known {
        let mut model = ModelDescriptor::simple(custom, custom);
        model.is_custom = true;
        model.option_descriptors.push(effort_descriptor("default"));
        models.insert(0, model);
    }
    models
}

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

/// Marks the catalog's default model.
pub fn with_default(
    mut models: Vec<ModelDescriptor>,
    default_model: Option<&str>,
) -> Vec<ModelDescriptor> {
    let selected = default_model
        .map(str::trim)
        .filter(|model| !model.is_empty())
        .map(str::to_ascii_lowercase);
    let mut matched = false;
    for model in &mut models {
        let is_default = selected.as_deref().is_some_and(|requested| {
            model.slug.eq_ignore_ascii_case(requested)
                || model
                    .aliases
                    .iter()
                    .any(|alias| alias.eq_ignore_ascii_case(requested))
        });
        model.is_default = is_default;
        matched |= is_default;
    }
    if !matched {
        if let Some(model) = models
            .iter_mut()
            .find(|model| model.slug == "claude-opus-5-5")
        {
            model.is_default = true;
        }
    }
    models
}

#[cfg(test)]
#[path = "models_tests.rs"]
mod tests;

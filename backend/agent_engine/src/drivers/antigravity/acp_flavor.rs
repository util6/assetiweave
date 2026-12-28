//! Antigravity ACP flavor: session modes, resume behavior, model/thinking discovery.
//!
//! This module stays independent of the generic ACP transport: it only translates between the
//! control-plane contracts and Antigravity's session conventions.

use std::collections::BTreeMap;

use agent_client_protocol::schema::v1::{
    SessionConfigKind, SessionConfigOption, SessionConfigOptionCategory, SessionConfigSelectOptions,
};
use agent_contracts::{
    is_default_model_sentinel, ModelDescriptor, PermissionMode, ProviderCapabilities,
    ProviderError, ProviderOptionChoice, ProviderOptionDescriptor,
};

use super::spawn::AntigravityResumeMode;

/// Antigravity's own "keep the current/default model" sentinel.
pub const ANTIGRAVITY_DEFAULT_MODEL: &str = "antigravity-default";

/// First runtime release that offers every model to every ACP client.
pub const OPEN_MODEL_ACCESS_RELEASE: (u64, u64, u64) = (1, 5, 1);

/// First runtime release that steers a running turn with the next prompt.
pub const PROMPT_STEERING_RELEASE: (u64, u64, u64) = (1, 5, 0);

/// Client identity advertised to older Antigravity releases.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AntigravityClientInfo {
    pub name: &'static str,
    pub version: &'static str,
}

/// Parses a semantic Antigravity version prefix (`major.minor.patch`).
pub fn parse_antigravity_version(version: &str) -> Option<(u64, u64, u64)> {
    let mut parts = version.trim().split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next()?.parse().ok()?;
    let patch = parts
        .next()?
        .split(|ch: char| !ch.is_ascii_digit())
        .next()?
        .parse()
        .ok()?;
    Some((major, minor, patch))
}

/// Returns true when `version` is at least `minimum`.
pub fn version_at_least(version: Option<&str>, minimum: (u64, u64, u64)) -> bool {
    version
        .and_then(parse_antigravity_version)
        .is_some_and(|parsed| parsed >= minimum)
}

/// Older releases allowlist non-Gemini models by client name; newer ones do not.
pub fn client_info(version: Option<&str>) -> AntigravityClientInfo {
    if version_at_least(version, OPEN_MODEL_ACCESS_RELEASE) {
        AntigravityClientInfo {
            name: "asset-iweave",
            version: env!("CARGO_PKG_VERSION"),
        }
    } else {
        AntigravityClientInfo {
            name: "zed",
            version: "0.0.0",
        }
    }
}

/// Recovery strategy for an existing native session.
///
/// Antigravity must use `resume`: `load` replays historical tool calls, which would re-run old
/// commands and duplicate side effects.
pub const fn session_resume_mode() -> AntigravityResumeMode {
    AntigravityResumeMode::Resume
}

/// Antigravity waits for the prompt response after `session/cancel`; it does not kill the turn.
pub const fn cancel_waits_for_prompt() -> bool {
    true
}

/// Returns true when the runtime supports steering an active turn with a new prompt.
pub fn steers_with_prompt(version: Option<&str>) -> bool {
    version_at_least(version, PROMPT_STEERING_RELEASE)
}

/// Session mode requested for a control-plane permission mode.
pub const fn requested_session_mode(mode: PermissionMode) -> &'static str {
    match mode {
        PermissionMode::Supervised => "default",
        PermissionMode::AutoAcceptEdits => "auto_edit",
        PermissionMode::Auto => "auto",
        PermissionMode::FullAccess => "yolo",
    }
}

/// Session mode the runtime actually accepts for a requested mode.
///
/// `agy` rejects `yolo`/`auto_edit` and rejects `auto` when the session does not advertise it;
/// those requests fall back to `default`, where the runtime asks before acting.
pub fn effective_session_mode(requested: &str, available: &[String]) -> &'static str {
    match requested {
        "auto" if available.iter().any(|mode| mode == "auto") => "auto",
        _ => "default",
    }
}

/// Maps a native session mode back to the control-plane permission mode.
pub fn permission_mode_for_session_mode(mode: &str) -> Option<PermissionMode> {
    match mode {
        "yolo" => Some(PermissionMode::FullAccess),
        "auto_edit" => Some(PermissionMode::AutoAcceptEdits),
        "auto" => Some(PermissionMode::Auto),
        "default" => Some(PermissionMode::Supervised),
        _ => None,
    }
}

/// Permission modes advertised by a session, including Auto only when the runtime offers it.
pub fn runtime_modes(available_auto: bool) -> Vec<PermissionMode> {
    let mut modes = vec![
        PermissionMode::Supervised,
        PermissionMode::AutoAcceptEdits,
        PermissionMode::FullAccess,
    ];
    if available_auto {
        modes.insert(2, PermissionMode::Auto);
    }
    modes
}

/// Honest declarative capabilities for an Antigravity account instance.
pub fn capabilities(usage_query: bool) -> ProviderCapabilities {
    ProviderCapabilities {
        supports_streaming: true,
        supports_reasoning_stream: true,
        supports_tool_output_stream: true,
        supports_tool_approval: true,
        supports_file_read_approval: true,
        supports_file_change_approval: true,
        supports_structured_questions: false,
        supports_agent_session: true,
        supports_native_resume: true,
        supports_promptless_resume: false,
        supports_native_session_list: false,
        supports_native_session_delete: false,
        supports_thread_snapshot: false,
        supports_conversation_rollback: false,
        supports_native_fork: false,
        supports_worktree_isolation: false,
        supports_native_subagents: true,
        subagents_read_only: true,
        supports_background_work_wait: false,
        supports_usage_query: usage_query,
        supports_turn_token_usage: false,
        supports_plan_mode: false,
        emits_proposed_plan: false,
        supports_interrupt: true,
        supports_active_steering: false,
        supports_steering_by_restart: false,
        supports_text_generation: false,
        supports_stateless_inference: false,
        supports_native_system_instruction: false,
        supports_native_structured_output: false,
        supports_mcp_tools: true,
        // Overwritten from the real `initialize` handshake when an active probe runs; the
        // declarative value stays false because nothing has been observed yet.
        supports_ephemeral_session: false,
        supports_image_input: false,
        supports_audio_input: false,
        supports_embedded_context: false,
        native_permission_enforcement: true,
        supported_permission_modes: runtime_modes(false),
        max_recommended_handoff_chars: None,
        // A version table is a declaration, not an observation: an active probe replaces
        // this whole set with the handshake projection.
        probe_state: agent_contracts::CapabilityProbeState::Unprobed,
    }
}

/// Honest capabilities for a specific runtime release.
///
/// Older releases cannot steer a running turn, so the capability is advertised only when the
/// runtime version is known to support prompt steering.
pub fn capabilities_for_version(usage_query: bool, version: Option<&str>) -> ProviderCapabilities {
    let mut capabilities = capabilities(usage_query);
    capabilities.supports_active_steering = steers_with_prompt(version);
    capabilities
}

/// A model option advertised by an ACP session.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AntigravityModelOption {
    pub value: String,
    pub name: String,
}

/// Finds the select config option that represents the model selector.
pub fn model_option(options: &[SessionConfigOption]) -> Option<&SessionConfigOption> {
    options.iter().find(|option| {
        option.id.0.as_ref() == "model"
            || matches!(option.category, Some(SessionConfigOptionCategory::Model))
    })
}

/// Flattens model option values from a model selector.
pub fn model_options(options: &[SessionConfigOption]) -> Vec<AntigravityModelOption> {
    let Some(option) = model_option(options) else {
        return Vec::new();
    };
    let SessionConfigKind::Select(select) = &option.kind else {
        return Vec::new();
    };
    let entries: Vec<_> = match &select.options {
        SessionConfigSelectOptions::Ungrouped(entries) => entries.iter().collect(),
        SessionConfigSelectOptions::Grouped(groups) => groups
            .iter()
            .flat_map(|group| group.options.iter())
            .collect(),
        _ => return Vec::new(),
    };
    entries
        .into_iter()
        .filter(|entry| !entry.value.0.trim().is_empty())
        .map(|entry| AntigravityModelOption {
            value: entry.value.to_string(),
            name: entry.name.trim().to_string(),
        })
        .collect()
}

/// Current model selected by a session's model option.
pub fn current_model(options: &[SessionConfigOption]) -> Option<String> {
    let option = model_option(options)?;
    let SessionConfigKind::Select(select) = &option.kind else {
        return None;
    };
    Some(select.current_value.to_string())
}

/// Finds the thought/reasoning level selector, if the session advertises one.
pub fn thinking_option(options: &[SessionConfigOption]) -> Option<&SessionConfigOption> {
    options.iter().find(|option| {
        matches!(
            option.category,
            Some(SessionConfigOptionCategory::ThoughtLevel)
        ) && matches!(option.kind, SessionConfigKind::Select(_))
    })
}

fn thinking_descriptor(option: &SessionConfigOption) -> Option<ProviderOptionDescriptor> {
    let SessionConfigKind::Select(select) = &option.kind else {
        return None;
    };
    let entries: Vec<_> = match &select.options {
        SessionConfigSelectOptions::Ungrouped(entries) => entries.iter().collect(),
        SessionConfigSelectOptions::Grouped(groups) => groups
            .iter()
            .flat_map(|group| group.options.iter())
            .collect(),
        _ => return None,
    };
    let choices = entries
        .into_iter()
        .map(|entry| ProviderOptionChoice {
            id: entry.value.to_string(),
            label: if entry.name.trim().is_empty() {
                entry.value.to_string()
            } else {
                entry.name.trim().to_string()
            },
            description: entry.description.clone(),
            is_default: entry.value == select.current_value,
        })
        .collect();
    Some(ProviderOptionDescriptor::Select {
        id: option.id.0.to_string(),
        label: option.name.clone(),
        description: option.description.clone(),
        options: choices,
        current_value: Some(select.current_value.to_string()),
        role: Some("thought_level".to_string()),
    })
}

/// Builds the model catalog from a session's config options.
///
/// `observed_thinking` records models whose thought levels were observed; unobserved models
/// report no descriptors so the registry keeps previously cached levels.
pub fn models_from_session(
    options: &[SessionConfigOption],
    observed_thinking: &BTreeMap<String, bool>,
) -> Vec<ModelDescriptor> {
    let current = current_model(options);
    let thinking = thinking_option(options);
    let mut seen = std::collections::BTreeSet::new();
    let mut names = std::collections::BTreeSet::new();
    let mut models = Vec::new();
    for entry in model_options(options) {
        if !seen.insert(entry.value.clone()) {
            continue;
        }
        let base_name = if entry.name.is_empty() {
            entry.value.clone()
        } else {
            entry.name.clone()
        };
        let name = if names.contains(&base_name) {
            format!("{base_name} ({})", entry.value)
        } else {
            base_name.clone()
        };
        names.insert(base_name);
        let is_current = current.as_deref() == Some(entry.value.as_str());
        let descriptors = if observed_thinking.get(&entry.value) == Some(&true) {
            thinking.and_then(thinking_descriptor).into_iter().collect()
        } else {
            Vec::new()
        };
        models.push(ModelDescriptor {
            slug: entry.value,
            name,
            short_name: None,
            sub_provider: None,
            aliases: if is_current {
                vec![ANTIGRAVITY_DEFAULT_MODEL.to_string()]
            } else {
                Vec::new()
            },
            badge: None,
            is_custom: false,
            is_default: is_current,
            is_legacy: false,
            supports_text_generation: false,
            context_window: None,
            structured_json_schema: None,
            temperature: None,
            option_descriptors: descriptors,
        });
    }
    models
}

/// Longest legacy model family that prefixes `model` (e.g. `gemini-3.8-flash` for
/// `gemini-3.8-flash-high`).
fn legacy_family(options: &[AntigravityModelOption], model: &str) -> Option<String> {
    options
        .iter()
        .map(|option| option.value.as_str())
        .filter(|family| model.starts_with(&format!("{family}-")))
        .max_by_key(|family| family.len())
        .map(str::to_string)
}

/// Resolves the model the runtime should select for a turn.
///
/// A saved selection is never replaced by a cold resume's default. Legacy suffixed model IDs are
/// accepted because the agent still honors them even when only the family is listed.
pub fn resolve_model_selection(
    options: &[SessionConfigOption],
    requested: Option<&str>,
    default_model: Option<&str>,
) -> Result<Option<String>, ProviderError> {
    let advertised = model_options(options);
    let current = current_model(options);
    let explicit = requested
        .map(str::trim)
        .filter(|model| {
            !model.is_empty()
                && !is_default_model_sentinel(model)
                && *model != ANTIGRAVITY_DEFAULT_MODEL
        })
        .map(str::to_string);
    if let Some(requested) = explicit {
        if advertised.iter().any(|option| option.value == requested)
            || legacy_family(&advertised, &requested).is_some()
        {
            return Ok(Some(requested));
        }
        return Err(ProviderError::Validation {
            message: format!(
                "Antigravity model '{requested}' is unavailable for this Google account. Select an available model."
            ),
        });
    }
    if let Some(default_model) = default_model
        .map(str::trim)
        .filter(|model| !model.is_empty())
    {
        if advertised
            .iter()
            .any(|option| option.value == default_model)
        {
            return Ok(Some(default_model.to_string()));
        }
        if legacy_family(&advertised, default_model).is_some() {
            return Ok(Some(default_model.to_string()));
        }
    }
    Ok(current)
}

#[cfg(test)]
#[path = "acp_flavor_tests.rs"]
mod tests;

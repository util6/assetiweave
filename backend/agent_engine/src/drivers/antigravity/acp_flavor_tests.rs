use agent_contracts::{is_default_model_sentinel, DEFAULT_MODEL_SENTINEL};
use serde_json::json;

use super::*;

fn config_option(value: serde_json::Value) -> SessionConfigOption {
    serde_json::from_value(value).expect("config option")
}

fn model_config(current: &str, entries: &[(&str, &str)]) -> SessionConfigOption {
    config_option(json!({
        "id": "model",
        "name": "Model",
        "category": "model",
        "type": "select",
        "currentValue": current,
        "options": entries
            .iter()
            .map(|(value, name)| json!({ "value": value, "name": name }))
            .collect::<Vec<_>>()
    }))
}

fn thinking_config(current: &str, entries: &[(&str, &str)]) -> SessionConfigOption {
    config_option(json!({
        "id": "thought",
        "name": "Thinking",
        "category": "thought_level",
        "type": "select",
        "currentValue": current,
        "options": entries
            .iter()
            .map(|(value, name)| json!({ "value": value, "name": name }))
            .collect::<Vec<_>>()
    }))
}

#[test]
fn versions_gate_client_identity_and_steering() {
    assert_eq!(parse_antigravity_version("1.5.8"), Some((1, 5, 8)));
    assert_eq!(parse_antigravity_version("1.5.0-beta.2"), Some((1, 5, 0)));
    assert_eq!(parse_antigravity_version("unknown"), None);
    assert!(version_at_least(Some("1.5.1"), OPEN_MODEL_ACCESS_RELEASE));
    assert!(!version_at_least(Some("1.5.0"), OPEN_MODEL_ACCESS_RELEASE));

    assert_eq!(client_info(Some("1.5.8")).name, "asset-iweave");
    assert_eq!(client_info(Some("1.4.9")).name, "zed");
    assert_eq!(client_info(None).name, "zed");
    assert!(steers_with_prompt(Some("1.5.0")));
    assert!(!steers_with_prompt(Some("1.4.9")));
}

#[test]
fn resume_is_always_native_and_cancel_waits_for_the_prompt() {
    assert_eq!(session_resume_mode(), AntigravityResumeMode::Resume);
    assert!(cancel_waits_for_prompt());
}

#[test]
fn permission_modes_map_to_native_session_modes_with_fallbacks() {
    assert_eq!(
        requested_session_mode(PermissionMode::Supervised),
        "default"
    );
    assert_eq!(
        requested_session_mode(PermissionMode::AutoAcceptEdits),
        "auto_edit"
    );
    assert_eq!(requested_session_mode(PermissionMode::Auto), "auto");
    assert_eq!(requested_session_mode(PermissionMode::FullAccess), "yolo");

    let no_auto = Vec::new();
    assert_eq!(effective_session_mode("yolo", &no_auto), "default");
    assert_eq!(effective_session_mode("auto_edit", &no_auto), "default");
    assert_eq!(effective_session_mode("auto", &no_auto), "default");
    assert_eq!(
        effective_session_mode("auto", &["auto".to_string(), "default".to_string()]),
        "auto"
    );
    assert_eq!(effective_session_mode("unknown", &no_auto), "default");

    assert_eq!(
        permission_mode_for_session_mode("yolo"),
        Some(PermissionMode::FullAccess)
    );
    assert_eq!(permission_mode_for_session_mode("nope"), None);
}

#[test]
fn runtime_modes_include_auto_only_when_offered() {
    assert_eq!(
        runtime_modes(false),
        vec![
            PermissionMode::Supervised,
            PermissionMode::AutoAcceptEdits,
            PermissionMode::FullAccess
        ]
    );
    assert_eq!(
        runtime_modes(true),
        vec![
            PermissionMode::Supervised,
            PermissionMode::AutoAcceptEdits,
            PermissionMode::Auto,
            PermissionMode::FullAccess
        ]
    );
}

#[test]
fn capabilities_are_honest_about_unimplemented_features() {
    let caps = capabilities(false);
    assert!(caps.supports_streaming);
    assert!(caps.supports_native_resume);
    assert!(caps.supports_native_subagents);
    assert!(caps.subagents_read_only);
    assert!(!caps.supports_usage_query);
    assert!(!caps.supports_conversation_rollback);
    assert!(!caps.supports_native_fork);
    assert!(!caps.supports_active_steering);
    assert!(caps.supports_mcp_tools);
    assert_eq!(caps.supported_permission_modes.len(), 3);
    assert!(capabilities(true).supports_usage_query);
}

#[test]
fn steering_capability_follows_the_runtime_release() {
    assert!(!capabilities_for_version(false, None).supports_active_steering);
    assert!(!capabilities_for_version(false, Some("1.4.9")).supports_active_steering);
    assert!(capabilities_for_version(false, Some("1.5.0")).supports_active_steering);
    assert!(capabilities_for_version(false, Some("1.6.2")).supports_active_steering);
}

#[test]
fn model_catalog_deduplicates_names_and_marks_the_current_model_default() {
    let options = vec![
        model_config(
            "gemini-3.8-flash",
            &[
                ("gemini-3.8-flash", "Gemini 3.8 Flash"),
                ("gemini-3.8-flash", "Duplicate"),
                ("claude-sonnet-4", "Gemini 3.8 Flash"),
                ("", "Empty"),
            ],
        ),
        thinking_config("high", &[("low", "Low"), ("high", "High")]),
    ];
    let mut observed = BTreeMap::new();
    observed.insert("gemini-3.8-flash".to_string(), true);
    let models = models_from_session(&options, &observed);
    assert_eq!(models.len(), 2);
    assert_eq!(models[0].slug, "gemini-3.8-flash");
    assert!(models[0].is_default);
    assert_eq!(
        models[0].aliases,
        vec![ANTIGRAVITY_DEFAULT_MODEL.to_string()]
    );
    assert_eq!(models[0].option_descriptors.len(), 1);
    assert!(matches!(
        &models[0].option_descriptors[0],
        ProviderOptionDescriptor::Select { id, current_value, .. }
            if id == "thought" && current_value.as_deref() == Some("high")
    ));
    // A duplicate base name is disambiguated with the model value.
    assert_eq!(models[1].name, "Gemini 3.8 Flash (claude-sonnet-4)");
    assert!(models[1].option_descriptors.is_empty());
    assert!(!models[1].is_default);
}

#[test]
fn unobserved_models_keep_no_thinking_descriptors() {
    let options = vec![
        model_config("a-model", &[("a-model", "A")]),
        thinking_config("low", &[("low", "Low")]),
    ];
    let models = models_from_session(&options, &BTreeMap::new());
    assert_eq!(models.len(), 1);
    assert!(models[0].option_descriptors.is_empty());
}

#[test]
fn model_resolution_keeps_saved_selection_and_accepts_legacy_ids() {
    let options = vec![model_config(
        "family-model",
        &[("family-model", "Family"), ("other-model", "Other")],
    )];
    assert_eq!(
        resolve_model_selection(&options, Some("other-model"), Some("family-model")).expect("ok"),
        Some("other-model".to_string())
    );
    assert_eq!(
        resolve_model_selection(&options, Some("family-model-high"), None).expect("legacy"),
        Some("family-model-high".to_string())
    );
    assert_eq!(
        resolve_model_selection(&options, Some(DEFAULT_MODEL_SENTINEL), Some("other-model"))
            .expect("default sentinel"),
        Some("other-model".to_string())
    );
    assert_eq!(
        resolve_model_selection(&options, None, None).expect("current"),
        Some("family-model".to_string())
    );
    let error = resolve_model_selection(&options, Some("unavailable"), None)
        .expect_err("unavailable model");
    assert!(format!("{error}").contains("unavailable for this Google account"));
    assert!(is_default_model_sentinel(DEFAULT_MODEL_SENTINEL));
}

use std::collections::BTreeMap;

use agent_contracts::{
    ModelDescriptor, ProviderOptionChoice, ProviderOptionDescriptor, ProviderOptionSelection,
};

use super::{
    clean_selection, filter_option_selections, merge_config_options, resolve_model_choice,
};

fn select(id: &str, current: &str) -> ProviderOptionDescriptor {
    ProviderOptionDescriptor::Select {
        id: id.to_string(),
        label: id.to_string(),
        description: None,
        options: vec![ProviderOptionChoice {
            id: current.to_string(),
            label: current.to_string(),
            description: None,
            is_default: false,
        }],
        current_value: Some(current.to_string()),
        role: None,
    }
}

#[test]
fn sentinel_default_model_resets_instead_of_literal_forwarding() {
    let advertised = vec![ModelDescriptor::simple("model-a", "Model A")];
    assert_eq!(resolve_model_choice("Default", &advertised), None);
    assert_eq!(resolve_model_choice("  default ", &advertised), None);
    assert_eq!(resolve_model_choice("", &advertised), None);
}

#[test]
fn resolves_aliases_to_canonical_slug() {
    let mut model = ModelDescriptor::simple("model-a", "Model A");
    model.aliases.push("a".to_string());
    assert_eq!(
        resolve_model_choice("a", std::slice::from_ref(&model)),
        Some("model-a".to_string())
    );
}

#[test]
fn skips_unadvertised_model_without_error() {
    let advertised = vec![ModelDescriptor::simple("model-a", "Model A")];
    assert_eq!(resolve_model_choice("model-z", &advertised), None);
}

#[test]
fn forwards_model_when_catalog_is_not_loaded_yet() {
    assert_eq!(
        resolve_model_choice("custom-model", &[]),
        Some("custom-model".to_string())
    );
}

#[test]
fn merges_late_options_and_keeps_previously_advertised_ids() {
    let mut existing = vec![select("model", "a")];
    let changed = merge_config_options(&mut existing, &[select("reasoning", "high")]);
    assert!(changed);
    assert_eq!(existing.len(), 2);
    assert!(!merge_config_options(
        &mut existing,
        &[select("reasoning", "high")]
    ));
    assert!(merge_config_options(
        &mut existing,
        &[select("reasoning", "low")]
    ));
    assert_eq!(existing.len(), 2);
}

#[test]
fn filters_unknown_option_selections() {
    let advertised = vec![select("model", "a")];
    let requested = BTreeMap::from([
        (
            "model".to_string(),
            ProviderOptionSelection::Text("b".to_string()),
        ),
        ("ghost".to_string(), ProviderOptionSelection::Flag(true)),
    ]);
    let filtered = filter_option_selections(&requested, &advertised);
    assert_eq!(filtered.len(), 1);
    assert!(filtered.contains_key("model"));
}

#[test]
fn clean_selection_combines_sentinel_and_filtering() {
    let models = vec![ModelDescriptor::simple("model-a", "Model A")];
    let options = vec![select("model", "a")];
    let requested_options = BTreeMap::from([
        (
            "model".to_string(),
            ProviderOptionSelection::Text("a".to_string()),
        ),
        ("ghost".to_string(), ProviderOptionSelection::Flag(false)),
    ]);
    let cleaned = clean_selection("Default", &requested_options, &models, &options);
    assert_eq!(cleaned.model, None);
    assert_eq!(cleaned.options.len(), 1);
}

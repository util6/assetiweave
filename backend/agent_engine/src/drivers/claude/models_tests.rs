use agent_contracts::{DriverKind, ProviderInstanceConfig, ProviderInstanceId};

use super::*;

fn instance(model: Option<&str>) -> ProviderInstanceConfig {
    let mut config = ProviderInstanceConfig::new(
        ProviderInstanceId::parse("claude-work").expect("instance"),
        DriverKind::Claude,
    );
    config.default_model = model.map(str::to_string);
    config
}

#[test]
fn catalog_contains_current_and_legacy_models() {
    let models = default_models();
    assert!(models.len() >= 8);
    assert!(models.iter().any(|model| model.slug == "claude-opus-5-5"));
    assert!(models
        .iter()
        .find(|model| model.slug == "claude-opus-5")
        .is_some_and(|model| model.is_legacy));
    let opus = models
        .iter()
        .find(|model| model.slug == "claude-opus-5-5")
        .expect("opus");
    assert_eq!(opus.context_window, Some(1_000_000));
    assert!(opus
        .option_descriptors
        .iter()
        .any(|descriptor| matches!(descriptor, ProviderOptionDescriptor::Select { id, .. } if id == "effort")));
}

#[test]
fn custom_instance_model_is_added_first() {
    let models = models_for_instance(&instance(Some("my-local-model")));
    assert_eq!(models[0].slug, "my-local-model");
    assert!(models[0].is_custom);
}

#[test]
fn aliases_resolve_to_canonical_slugs() {
    let models = default_models();
    assert_eq!(
        resolve_model_id(&models, "opus").as_deref(),
        Some("claude-opus-5-5")
    );
    assert_eq!(
        resolve_model_id(&models, "sonnet").as_deref(),
        Some("claude-sonnet-5-5")
    );
    assert_eq!(resolve_model_id(&models, "Default"), None);
    assert_eq!(
        resolve_model_id(&models, "vendor-model").as_deref(),
        Some("vendor-model")
    );
}

#[test]
fn default_model_marking_follows_instance_config() {
    let models = with_default(models_for_instance(&instance(None)), Some("haiku"));
    assert!(models
        .iter()
        .find(|model| model.slug == "claude-haiku-5-5")
        .is_some_and(|model| model.is_default));
    assert!(!models
        .iter()
        .find(|model| model.slug == "claude-opus-5-5")
        .is_some_and(|model| model.is_default));

    let fallback = with_default(models_for_instance(&instance(None)), None);
    assert!(fallback
        .iter()
        .find(|model| model.slug == "claude-opus-5-5")
        .is_some_and(|model| model.is_default));
}

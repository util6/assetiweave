use super::*;

fn probed_models() -> Vec<ModelDescriptor> {
    let mut primary = ModelDescriptor::simple("claude-live-a", "Claude Live A");
    primary.aliases = vec!["live-a".to_string()];
    primary.is_default = true;
    let mut secondary = ModelDescriptor::simple("claude-live-b", "Claude Live B");
    secondary.aliases = vec!["live-b".to_string()];
    vec![primary, secondary]
}

#[test]
fn aliases_resolve_to_canonical_slugs() {
    let models = probed_models();
    assert_eq!(
        resolve_model_id(&models, "live-a").as_deref(),
        Some("claude-live-a")
    );
    assert_eq!(
        resolve_model_id(&models, "live-b").as_deref(),
        Some("claude-live-b")
    );
    assert_eq!(resolve_model_id(&models, "Default"), None);
    assert_eq!(
        resolve_model_id(&models, "vendor-model").as_deref(),
        Some("vendor-model")
    );
}

#[test]
fn default_model_marking_follows_instance_config_without_hardcoded_fallback() {
    let models = with_default(probed_models(), Some("live-b"));
    assert!(models
        .iter()
        .find(|model| model.slug == "claude-live-b")
        .is_some_and(|model| model.is_default));
    assert!(!models
        .iter()
        .find(|model| model.slug == "claude-live-a")
        .is_some_and(|model| model.is_default));

    // Unset or unmatched default preserves whatever the probe reported.
    let preserved = with_default(probed_models(), None);
    assert!(preserved
        .iter()
        .find(|model| model.slug == "claude-live-a")
        .is_some_and(|model| model.is_default));

    let unmatched = with_default(probed_models(), Some("missing-model"));
    assert!(unmatched
        .iter()
        .find(|model| model.slug == "claude-live-a")
        .is_some_and(|model| model.is_default));
}

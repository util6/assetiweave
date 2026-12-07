use agent_contracts::{InstanceModelPreferences, ModelDescriptor, ModelPreference};

use super::apply_model_preferences;

fn model(slug: &str) -> ModelDescriptor {
    ModelDescriptor::simple(slug, slug)
}

fn prefs(entries: &[(&str, bool, bool)]) -> InstanceModelPreferences {
    InstanceModelPreferences {
        models: entries
            .iter()
            .map(|(slug, favorite, hidden)| ModelPreference {
                slug: (*slug).to_string(),
                favorite: *favorite,
                hidden: *hidden,
            })
            .collect(),
    }
}

#[test]
fn empty_preferences_keep_discovered_order() {
    let models = vec![model("a"), model("b"), model("c")];
    let result = apply_model_preferences(models.clone(), &InstanceModelPreferences::default());
    assert_eq!(
        result.iter().map(|m| m.slug.as_str()).collect::<Vec<_>>(),
        vec!["a", "b", "c"]
    );
}

#[test]
fn hidden_models_are_removed() {
    let models = vec![model("a"), model("b"), model("c")];
    let result = apply_model_preferences(models, &prefs(&[("b", false, true)]));
    assert_eq!(
        result.iter().map(|m| m.slug.as_str()).collect::<Vec<_>>(),
        vec!["a", "c"]
    );
}

#[test]
fn favorites_are_pinned_ahead_of_discovered_order() {
    let models = vec![model("a"), model("b"), model("c")];
    let result = apply_model_preferences(models, &prefs(&[("c", true, false)]));
    assert_eq!(
        result.iter().map(|m| m.slug.as_str()).collect::<Vec<_>>(),
        vec!["c", "a", "b"]
    );
}

#[test]
fn explicit_order_wins_within_the_same_bucket() {
    let models = vec![model("a"), model("b"), model("c"), model("d")];
    let result = apply_model_preferences(
        models,
        &prefs(&[
            ("d", true, false),
            ("b", true, false),
            ("a", false, false),
            ("c", false, false),
        ]),
    );
    assert_eq!(
        result.iter().map(|m| m.slug.as_str()).collect::<Vec<_>>(),
        vec!["d", "b", "a", "c"]
    );
}

#[test]
fn unknown_slugs_in_preferences_are_ignored() {
    let models = vec![model("a")];
    let result = apply_model_preferences(models, &prefs(&[("ghost", true, false)]));
    assert_eq!(
        result.iter().map(|m| m.slug.as_str()).collect::<Vec<_>>(),
        vec!["a"]
    );
}

#[test]
fn preference_normalization_drops_empty_and_duplicate_slugs() {
    let normalized = InstanceModelPreferences {
        models: vec![
            ModelPreference {
                slug: "  ".to_string(),
                favorite: true,
                hidden: false,
            },
            ModelPreference {
                slug: "a".to_string(),
                favorite: true,
                hidden: false,
            },
            ModelPreference {
                slug: "a".to_string(),
                favorite: false,
                hidden: true,
            },
        ],
    }
    .normalized();
    assert_eq!(normalized.models.len(), 1);
    assert_eq!(normalized.models[0].slug, "a");
    assert!(normalized.models[0].favorite);
}

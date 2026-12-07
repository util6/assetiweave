use std::collections::BTreeSet;

use agent_providers::{
    DriverKind, InstanceModelPreferences, ModelPreference, PortablePath, ProviderEnvVar,
    ProviderInstanceConfig, ProviderInstanceId, ProviderInstanceRecord,
};
use chrono::Utc;

use super::command_preview;
use crate::adapters::tauri::commands::providers::instances::ProviderInstanceView;

fn record(env: Vec<ProviderEnvVar>) -> ProviderInstanceRecord {
    let mut config = ProviderInstanceConfig::new(
        ProviderInstanceId::parse("claude").expect("id"),
        DriverKind::Claude,
    );
    config.binary_override_path = Some(PortablePath::parse("/opt/claude").unwrap());
    config.launch_args = vec!["--verbose".to_string()];
    config.env_overrides = env;
    ProviderInstanceRecord {
        config,
        created_at: Utc::now(),
        updated_at: Utc::now(),
    }
}

#[test]
fn sensitive_env_value_is_never_projected() {
    let names: BTreeSet<String> = ["OPENAI_API_KEY".to_string()].into_iter().collect();
    // Even if the row still carries plaintext (engine-side decrypted copy), the
    // view must blank it.
    let view = ProviderInstanceView::from_record_with(
        record(vec![ProviderEnvVar {
            name: "OPENAI_API_KEY".to_string(),
            value: "sk-live".to_string(),
            sensitive: true,
            secret_ref: Some("OPENAI_API_KEY".to_string()),
        }]),
        &names,
        InstanceModelPreferences::default(),
    );
    assert_eq!(view.env_vars[0].value, "");
    assert!(view.env_vars[0].has_secret);
    assert!(view.env_vars[0].sensitive);
}

#[test]
fn non_sensitive_env_value_round_trips_and_has_no_secret() {
    let view = ProviderInstanceView::from_record_with(
        record(vec![ProviderEnvVar {
            name: "OPENAI_BASE_URL".to_string(),
            value: "https://example.test".to_string(),
            sensitive: false,
            secret_ref: None,
        }]),
        &BTreeSet::new(),
        InstanceModelPreferences::default(),
    );
    assert_eq!(view.env_vars[0].value, "https://example.test");
    assert!(!view.env_vars[0].has_secret);
}

#[test]
fn model_preferences_are_projected_in_order() {
    let view = ProviderInstanceView::from_record_with(
        record(Vec::new()),
        &BTreeSet::new(),
        InstanceModelPreferences {
            models: vec![
                ModelPreference {
                    slug: "opus".to_string(),
                    favorite: true,
                    hidden: false,
                },
                ModelPreference {
                    slug: "legacy".to_string(),
                    favorite: false,
                    hidden: true,
                },
            ],
        },
    );
    assert_eq!(view.model_preferences.len(), 2);
    assert_eq!(view.model_preferences[0].slug, "opus");
    assert!(view.model_preferences[0].favorite);
    assert!(view.model_preferences[1].hidden);
}

#[test]
fn command_preview_puts_the_override_first_then_launch_args() {
    let view = ProviderInstanceView::from_record_with(
        record(Vec::new()),
        &BTreeSet::new(),
        InstanceModelPreferences::default(),
    );
    assert_eq!(
        command_preview(&view),
        vec!["/opt/claude".to_string(), "--verbose".to_string()]
    );
}

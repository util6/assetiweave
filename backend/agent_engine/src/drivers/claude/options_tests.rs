use agent_contracts::{DriverKind, ProviderInstanceConfig, ProviderInstanceId};
use serde_json::json;

use super::{
    compact_args, compact_env, compact_settings, CompactIdleStrategy, AUTO_COMPACT_MAX,
    AUTO_COMPACT_MIN,
};

fn config(driver_config: Option<serde_json::Value>) -> ProviderInstanceConfig {
    let mut config = ProviderInstanceConfig::new(
        ProviderInstanceId::parse("claude").expect("id"),
        DriverKind::Claude,
    );
    config.driver_config = driver_config;
    config
}

#[test]
fn missing_driver_config_yields_defaults() {
    let settings = compact_settings(&config(None));
    assert_eq!(settings.auto_compact_after, None);
    assert_eq!(settings.compact_idle_threads, CompactIdleStrategy::Off);
    assert!(compact_args(&settings).is_empty());
    assert!(compact_env(&settings).is_empty());
}

#[test]
fn threshold_becomes_the_real_autocompact_flag() {
    let settings = compact_settings(&config(Some(json!({"autoCompactAfter": 150_000}))));
    assert_eq!(settings.auto_compact_after, Some(150_000));
    assert_eq!(
        compact_args(&settings),
        vec!["--autocompact".to_string(), "150000".to_string()]
    );
}

#[test]
fn out_of_range_threshold_is_clamped_defensively() {
    let low = compact_settings(&config(Some(json!({"autoCompactAfter": 1}))));
    assert_eq!(low.auto_compact_after, Some(AUTO_COMPACT_MIN));
    let high = compact_settings(&config(Some(json!({"autoCompactAfter": 9_999_999}))));
    assert_eq!(high.auto_compact_after, Some(AUTO_COMPACT_MAX));
}

#[test]
fn idle_compaction_policy_is_exported_as_env() {
    let settings = compact_settings(&config(Some(json!({"compactIdleThreads": "aggressive"}))));
    assert_eq!(
        settings.compact_idle_threads,
        CompactIdleStrategy::Aggressive
    );
    assert_eq!(
        compact_env(&settings),
        vec![(
            "CLAUDE_CODE_COMPACT_IDLE_THREADS".to_string(),
            "aggressive".to_string()
        )]
    );
}

#[test]
fn unknown_strategy_falls_back_to_off() {
    let settings = compact_settings(&config(Some(json!({"compactIdleThreads": "yolo"}))));
    assert_eq!(settings.compact_idle_threads, CompactIdleStrategy::Off);
}

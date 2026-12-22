use agent_contracts::{DriverKind, ProviderInstanceConfig, ProviderInstanceId};

use super::*;
use crate::drivers::codebuddy::home::PROJECTED_NATIVE_ENTRIES;

fn config(instance: &str) -> ProviderInstanceConfig {
    ProviderInstanceConfig::new(
        ProviderInstanceId::parse(instance).expect("instance"),
        DriverKind::CodeBuddy,
    )
}

#[test]
fn driver_reports_the_first_class_codebuddy_kind() {
    let driver = CodeBuddyDriver::new("/tmp/app-data", "/Users/host");
    assert_eq!(driver.driver_kind(), DriverKind::CodeBuddy);
}

#[test]
fn overlay_is_materialized_before_any_child_starts() {
    let home = tempfile::tempdir().expect("home");
    let root = tempfile::tempdir().expect("root");
    let driver = CodeBuddyDriver::new(root.path(), home.path());
    let cfg = config("alpha");

    driver.prepare(&cfg).expect("prepare");
    let layout = driver.layout(&cfg);
    assert!(layout.overlay_dir.is_dir());
    for entry in PROJECTED_NATIVE_ENTRIES {
        assert!(
            std::fs::symlink_metadata(layout.overlay_dir.join(entry))
                .expect("stat")
                .file_type()
                .is_symlink(),
            "{entry} must be projected"
        );
    }
}

#[test]
fn normalize_config_promotes_region_strips_unknown_fields_and_adds_acp_flag() {
    let driver = CodeBuddyDriver::new("/tmp/app-data", "/Users/host");
    let mut cfg = config("cn-cb");
    cfg.driver_config = Some(serde_json::json!({
        "region": "china",
        "unexpectedField": true
    }));

    let normalized = driver.normalize_config(&cfg);
    assert_eq!(normalized.region.as_deref(), Some("china"));
    let dc = normalized.driver_config.expect("driver_config");
    assert!(dc.get("region").is_none());
    assert!(dc.get("unexpectedField").is_none());
    assert!(dc.get("command").is_some());
    assert_eq!(dc["args"], serde_json::json!(["--acp"]));
}

#[test]
fn normalize_config_handles_missing_driver_config() {
    let driver = CodeBuddyDriver::new("/tmp/app-data", "/Users/host");
    let cfg = config("default-cb");
    let normalized = driver.normalize_config(&cfg);
    let dc = normalized.driver_config.expect("driver_config");
    assert!(dc.get("command").is_some());
    assert_eq!(dc["args"], serde_json::json!(["--acp"]));
}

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

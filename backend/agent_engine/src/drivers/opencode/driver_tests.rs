use agent_contracts::{DriverKind, ProviderInstanceConfig, ProviderInstanceId};

use super::*;

fn config(instance: &str) -> ProviderInstanceConfig {
    ProviderInstanceConfig::new(
        ProviderInstanceId::parse(instance).expect("instance"),
        DriverKind::OpenCode,
    )
}

#[test]
fn driver_reports_the_first_class_opencode_kind() {
    let driver = OpenCodeDriver::new("/tmp/app-data", "/Users/host");
    assert_eq!(driver.driver_kind(), DriverKind::OpenCode);
}

#[test]
fn managed_data_directory_is_materialized_before_any_child_starts() {
    let home = tempfile::tempdir().expect("home");
    let root = tempfile::tempdir().expect("root");
    let driver = OpenCodeDriver::new(root.path(), home.path());
    let cfg = config("alpha");

    driver.prepare(&cfg).expect("prepare");
    assert!(driver.layout(&cfg).managed_data_dir.is_dir());
}

use agent_contracts::{ProviderInstanceId, StorageLayout};

use super::plan_layout;

fn instance(value: &str) -> ProviderInstanceId {
    ProviderInstanceId::parse(value).expect("instance")
}

#[test]
fn t3_isolated_plan_is_instance_scoped() {
    let root = tempfile::tempdir().expect("root");
    let alpha = plan_layout(
        root.path(),
        &instance("alpha"),
        StorageLayout::T3Isolated,
        None,
    );
    let beta = plan_layout(
        root.path(),
        &instance("alpha"),
        StorageLayout::T3Isolated,
        None,
    );
    let other = plan_layout(
        root.path(),
        &instance("beta"),
        StorageLayout::T3Isolated,
        None,
    );
    assert_eq!(alpha, beta);
    assert_ne!(alpha.root(), other.root());
    assert!(alpha.root().ends_with("instances/alpha"));
}

#[test]
fn prepare_creates_all_isolated_directories() {
    let root = tempfile::tempdir().expect("root");
    let plan = plan_layout(
        root.path(),
        &instance("alpha"),
        StorageLayout::T3Isolated,
        None,
    );
    plan.prepare().expect("prepare");
    for dir in [
        plan.root(),
        plan.home(),
        plan.config(),
        plan.data(),
        plan.cache(),
        plan.tmp(),
    ] {
        assert!(dir.is_dir(), "missing {}", dir.display());
    }
}

#[test]
fn isolated_environment_redirects_home_and_xdg() {
    let plan = plan_layout(
        tempfile::tempdir().expect("root").path(),
        &instance("alpha"),
        StorageLayout::T3Isolated,
        None,
    );
    let env = plan.environment();
    assert_eq!(
        env.get("HOME").expect("HOME").as_str(),
        plan.home().to_string_lossy().as_ref()
    );
    assert!(env.contains_key("XDG_CONFIG_HOME"));
    assert!(env.contains_key("TMPDIR"));
}

#[test]
fn native_primary_uses_host_home_without_xdg_overrides() {
    let root = tempfile::tempdir().expect("root");
    let host_home = root.path().join("host-home");
    let plan = plan_layout(
        root.path(),
        &instance("alpha"),
        StorageLayout::NativePrimary,
        Some(&host_home),
    );
    let env = plan.environment();
    assert_eq!(
        env.get("HOME").expect("HOME").as_str(),
        host_home.to_string_lossy().as_ref()
    );
    assert!(!env.contains_key("XDG_CONFIG_HOME"));
    assert_eq!(plan.layout(), StorageLayout::NativePrimary);
}

#[test]
fn contains_checks_instance_root_prefix() {
    let plan = plan_layout(
        tempfile::tempdir().expect("root").path(),
        &instance("alpha"),
        StorageLayout::T3Isolated,
        None,
    );
    assert!(plan.contains(&plan.home().join("state.json")));
    assert!(!plan.contains(std::path::Path::new("/tmp/elsewhere")));
}

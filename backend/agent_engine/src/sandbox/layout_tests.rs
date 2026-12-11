use std::path::Path;

use agent_contracts::{ProviderInstanceId, StorageLayout};

use super::{plan_layout, sandbox_layout_for, SandboxLayout, SandboxPlan};

fn instance(value: &str) -> ProviderInstanceId {
    ProviderInstanceId::parse(value).expect("instance")
}

fn plan(layout: SandboxLayout, host_home: Option<&Path>) -> SandboxPlan {
    let root = tempfile::tempdir().expect("root");
    plan_layout(root.path(), &instance("alpha"), layout, host_home, None)
}

#[test]
fn plan_is_instance_scoped_and_stable() {
    let root = tempfile::tempdir().expect("root");
    let alpha = plan_layout(
        root.path(),
        &instance("alpha"),
        SandboxLayout::AuthOverlay,
        None,
        None,
    );
    let same = plan_layout(
        root.path(),
        &instance("alpha"),
        SandboxLayout::AuthOverlay,
        None,
        None,
    );
    let other = plan_layout(
        root.path(),
        &instance("beta"),
        SandboxLayout::AuthOverlay,
        None,
        None,
    );
    assert_eq!(alpha, same);
    assert_ne!(alpha.root(), other.root());
    assert!(alpha.root().ends_with("instances/alpha"));
}

#[test]
fn prepare_creates_only_managed_directories() {
    let root = tempfile::tempdir().expect("root");
    let host_home = root.path().join("host-home");
    let native_config = root.path().join("native-config");
    let plan = plan_layout(
        root.path(),
        &instance("alpha"),
        SandboxLayout::IsolatedData,
        Some(&host_home),
        Some(&native_config),
    );
    plan.prepare().expect("prepare");
    for dir in [plan.root(), plan.data(), plan.cache(), plan.tmp()] {
        assert!(dir.is_dir(), "missing {}", dir.display());
    }
    // The host's own directories must never be conjured up by a sandbox planner.
    assert!(!host_home.exists());
    assert!(!native_config.exists());
}

// --- iron law: HOME and XDG_* are never rewritten ------------------------------------------

#[test]
fn native_primary_never_rewrites_home_or_xdg() {
    let env = plan(SandboxLayout::NativePrimary, None).environment();
    assert!(
        env.is_empty(),
        "native primary must pin nothing, got {env:?}"
    );
}

#[test]
fn auth_overlay_never_rewrites_home_or_xdg() {
    let env = plan(SandboxLayout::AuthOverlay, None).environment();
    assert!(env.is_empty(), "auth overlay must pin nothing, got {env:?}");
}

#[test]
fn iron_law_holds_for_every_forbidding_layout() {
    for layout in [SandboxLayout::NativePrimary, SandboxLayout::AuthOverlay] {
        assert!(layout.forbids_home_and_xdg_rewrite());
        let env = plan(layout, None).environment();
        for forbidden in [
            "HOME",
            "XDG_CONFIG_HOME",
            "XDG_DATA_HOME",
            "XDG_CACHE_HOME",
            "TMPDIR",
        ] {
            assert!(
                !env.contains_key(forbidden),
                "{layout:?} rewrote {forbidden}"
            );
        }
    }
}

#[test]
fn isolated_data_keeps_home_native_and_shares_native_config() {
    let root = tempfile::tempdir().expect("root");
    let host_home = root.path().join("host-home");
    let native_config = root.path().join("native-config");
    let plan = plan_layout(
        root.path(),
        &instance("alpha"),
        SandboxLayout::IsolatedData,
        Some(&host_home),
        Some(&native_config),
    );
    let env = plan.environment();

    assert!(
        !env.contains_key("HOME"),
        "isolated data must keep the host HOME"
    );
    assert!(!env.contains_key("XDG_CACHE_HOME"));
    assert!(!env.contains_key("TMPDIR"));
    assert_eq!(
        env.get("XDG_CONFIG_HOME").expect("XDG_CONFIG_HOME"),
        native_config.to_string_lossy().as_ref()
    );
    assert_eq!(
        env.get("XDG_DATA_HOME").expect("XDG_DATA_HOME"),
        plan.data().to_string_lossy().as_ref()
    );
    // Data isolation is the whole point: two instances never share the data root.
    let other = plan_layout(
        root.path(),
        &instance("beta"),
        SandboxLayout::IsolatedData,
        Some(&host_home),
        Some(&native_config),
    );
    assert_ne!(plan.data(), other.data());
}

#[test]
fn wire_token_matches_layout() {
    assert_eq!(SandboxLayout::NativePrimary.as_str(), "native_primary");
    assert_eq!(SandboxLayout::AuthOverlay.as_str(), "auth_overlay");
    assert_eq!(SandboxLayout::IsolatedData.as_str(), "isolated_data");
}

#[test]
fn legacy_storage_layout_maps_onto_three_states() {
    assert_eq!(
        sandbox_layout_for(StorageLayout::NativePrimary),
        SandboxLayout::NativePrimary
    );
    assert_eq!(
        sandbox_layout_for(StorageLayout::AuthOverlay),
        SandboxLayout::AuthOverlay
    );
}

#[test]
fn contains_checks_instance_root_prefix() {
    let plan = plan(SandboxLayout::AuthOverlay, None);
    assert!(plan.contains(&plan.data().join("state.json")));
    assert!(!plan.contains(Path::new("/tmp/elsewhere")));
}

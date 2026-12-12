use std::collections::BTreeMap;
use std::path::Path;

use agent_contracts::{DriverKind, PortablePath, ProviderInstanceConfig, ProviderInstanceId};

use super::*;

fn config(instance: &str) -> ProviderInstanceConfig {
    ProviderInstanceConfig::new(
        ProviderInstanceId::parse(instance).expect("instance"),
        DriverKind::OpenCode,
    )
}

#[test]
fn anchors_expand_under_dot_assetiweave() {
    let home = Path::new("/Users/host");
    assert_eq!(
        expand_portable_path("@local-data/x", home),
        Path::new("/Users/host/.assetiweave/local-data/x")
    );
    assert_eq!(
        expand_portable_path("~/a", home),
        Path::new("/Users/host/a")
    );
}

#[test]
fn default_managed_data_is_the_ticket_anchor() {
    let home = Path::new("/Users/host");
    let layout = resolve_opencode_data_layout(&config("alpha"), home);
    assert_eq!(
        layout.managed_data_dir,
        home.join(".assetiweave/local-data/provider-accounts/opencode/alpha/data")
    );
}

#[test]
fn explicit_isolated_dir_overrides_the_default() {
    let mut cfg = config("alpha");
    cfg.isolated_dir = Some(PortablePath::parse("@data/custom").expect("path"));
    let layout = resolve_opencode_data_layout(&cfg, Path::new("/Users/host"));
    assert_eq!(
        layout.managed_data_dir,
        Path::new("/Users/host/.assetiweave/data/custom")
    );
}

#[test]
fn two_instances_share_config_but_never_data() {
    let home = Path::new("/Users/host");
    let alpha = resolve_opencode_data_layout(&config("alpha"), home);
    let beta = resolve_opencode_data_layout(&config("beta"), home);
    assert_eq!(alpha.native_config_dir, beta.native_config_dir);
    assert_ne!(alpha.managed_data_dir, beta.managed_data_dir);
}

#[test]
fn environment_shares_native_config_and_isolates_data() {
    let home = Path::new("/Users/host");
    let layout = resolve_opencode_data_layout(&config("alpha"), home);
    let mut env = BTreeMap::from([("HOME".to_string(), "/Users/host".to_string())]);
    apply_opencode_environment(&mut env, &layout);

    assert_eq!(
        env.get("XDG_CONFIG_HOME").expect("config"),
        &layout.native_config_dir.to_string_lossy()
    );
    assert_eq!(
        env.get("XDG_DATA_HOME").expect("data"),
        &layout.managed_data_dir.to_string_lossy()
    );
    // HOME and the cache root stay native: this is track B, not a full sandbox.
    assert_eq!(env.get("HOME").map(String::as_str), Some("/Users/host"));
    assert!(!env.contains_key("XDG_CACHE_HOME"));
    assert!(!env.contains_key("TMPDIR"));
}

#[test]
fn managed_data_directory_is_created() {
    let root = tempfile::tempdir().expect("root");
    let layout = resolve_opencode_data_layout(&config("alpha"), root.path());
    prepare_opencode_data(&layout).expect("prepare");
    assert!(layout.managed_data_dir.is_dir());
}

#[test]
fn sandbox_layout_is_isolated_data_and_keeps_native_home() {
    assert_eq!(OPENCODE_SANDBOX_LAYOUT, SandboxLayout::IsolatedData);
    let root = tempfile::tempdir().expect("root");
    let host_home = root.path().join("host-home");
    let native = root.path().join("native-config");
    let plan = crate::sandbox::plan_layout(
        root.path(),
        &ProviderInstanceId::parse("alpha").expect("instance"),
        OPENCODE_SANDBOX_LAYOUT,
        Some(&host_home),
        Some(&native),
    );
    assert!(plan_keeps_native_home(&plan));
    assert_eq!(
        plan.environment().get("XDG_CONFIG_HOME").expect("config"),
        &native.to_string_lossy()
    );
}

#[cfg(unix)]
#[test]
fn the_managed_data_root_is_private() {
    use std::os::unix::fs::PermissionsExt as _;

    let root = tempfile::tempdir().expect("root");
    let layout = resolve_opencode_data_layout(&config("alpha"), root.path());
    prepare_opencode_data(&layout).expect("prepare");

    let mode = std::fs::metadata(&layout.managed_data_dir)
        .expect("meta")
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(
        mode, 0o700,
        "the managed data root holds the OAuth database"
    );
}

#[cfg(unix)]
#[test]
fn a_managed_data_root_replaced_by_a_link_is_refused() {
    let root = tempfile::tempdir().expect("root");
    let layout = resolve_opencode_data_layout(&config("alpha"), root.path());
    let elsewhere = root.path().join("elsewhere");
    std::fs::create_dir_all(&elsewhere).expect("elsewhere");
    std::fs::create_dir_all(layout.managed_data_dir.parent().expect("parent")).expect("parent");
    std::os::unix::fs::symlink(&elsewhere, &layout.managed_data_dir).expect("plant link");

    let error = prepare_opencode_data(&layout).expect_err("a linked managed root must be refused");
    assert_eq!(error.kind(), std::io::ErrorKind::InvalidInput);
}

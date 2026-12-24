use super::*;
use agent_contracts::DriverKind;

#[test]
fn builds_one_adapter_per_first_class_driver() {
    let root = std::env::temp_dir().join("assetiweave-builtin-adapters-unit");
    let adapters = builtin_provider_adapters(
        root.join("generic-acp"),
        root.join("antigravity"),
        root.join("runtimes"),
        root.join("local-data/provider-accounts/antigravity"),
    );
    assert_eq!(adapters.len(), 7, "seven first-class adapters");

    let kinds: Vec<DriverKind> = adapters
        .iter()
        .map(|adapter| adapter.driver_kind())
        .collect();
    for driver in [
        DriverKind::Claude,
        DriverKind::Codex,
        DriverKind::Antigravity,
        DriverKind::GenericAcp,
        DriverKind::CodeBuddy,
        DriverKind::OpenCode,
        DriverKind::DirectHttp,
    ] {
        assert!(kinds.contains(&driver), "missing adapter for {driver}");
    }
}

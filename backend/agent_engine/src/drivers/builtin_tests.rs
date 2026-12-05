use super::*;
use agent_contracts::DriverKind;

#[test]
fn builds_one_adapter_per_first_class_driver() {
    let root = std::env::temp_dir().join("assetiweave-builtin-adapters-unit");
    let adapters = builtin_provider_adapters(
        root.join("generic-acp"),
        root.join("antigravity"),
        root.join("runtimes"),
    );
    assert_eq!(adapters.len(), 4, "four first-class adapters");

    let kinds: Vec<DriverKind> = adapters
        .iter()
        .map(|adapter| adapter.driver_kind())
        .collect();
    for driver in [
        DriverKind::Claude,
        DriverKind::Codex,
        DriverKind::Antigravity,
        DriverKind::GenericAcp,
    ] {
        assert!(kinds.contains(&driver), "missing adapter for {driver}");
    }
}

#[test]
fn unavailable_antigravity_transport_fails_closed() {
    let factory = UnavailableAntigravityTransportFactory;
    let plan = AntigravityLaunchPlan {
        command: std::path::PathBuf::from("/nonexistent/agy"),
        args: Vec::new(),
        cwd: std::env::temp_dir(),
        env: Default::default(),
        resume_mode: super::super::antigravity::ANTIGRAVITY_RESUME_MODE,
    };
    let result = factory.spawn(&plan);
    assert!(matches!(
        result,
        Err(agent_contracts::ProviderError::UnsupportedCapability { .. })
    ));
}

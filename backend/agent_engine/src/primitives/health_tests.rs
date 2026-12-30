use agent_contracts::{
    DriverKind, ProviderCapabilities, ProviderHealthState, ProviderInstanceConfig,
    ProviderInstanceId,
};

use super::{configured_driver, passive_status};

fn config() -> ProviderInstanceConfig {
    ProviderInstanceConfig::new(
        ProviderInstanceId::parse("generic").expect("instance"),
        DriverKind::GenericAcp,
    )
}

#[test]
fn reports_warning_for_resolvable_executable_until_actively_probed() {
    let snapshot = passive_status(&config(), &ProviderCapabilities::default(), "sh");
    assert!(snapshot.installed);
    assert!(snapshot.available);
    assert_eq!(snapshot.state, ProviderHealthState::Warning);
    assert_eq!(
        snapshot.capabilities.probe_state,
        agent_contracts::CapabilityProbeState::Unprobed
    );
    assert!(snapshot.error_code.is_none());
}

#[test]
fn reports_error_for_missing_executable() {
    let snapshot = passive_status(
        &config(),
        &ProviderCapabilities::default(),
        "assetiweave-definitely-missing-binary",
    );
    assert!(!snapshot.installed);
    assert!(!snapshot.available);
    assert_eq!(snapshot.state, ProviderHealthState::Error);
    assert!(snapshot.message.expect("message").contains("not found"));
}

#[test]
fn disabled_instance_is_not_available() {
    let mut config = config();
    config.enabled = false;
    let snapshot = passive_status(&config, &ProviderCapabilities::default(), "sh");
    assert!(!snapshot.available);
    assert_eq!(snapshot.state, ProviderHealthState::Disabled);
}

#[test]
fn invalid_configuration_surfaces_validation_error() {
    let mut config = config();
    config.launch_args.push("bad\0arg".to_string());
    let snapshot = passive_status(&config, &ProviderCapabilities::default(), "sh");
    assert!(!snapshot.available);
    assert!(snapshot.message.expect("message").contains("NUL"));
}

#[test]
fn only_active_refresh_may_spawn() {
    assert!(!super::mode_allows_process_spawn(
        agent_contracts::ProbeMode::Passive
    ));
    assert!(super::mode_allows_process_spawn(
        agent_contracts::ProbeMode::ActiveRefresh
    ));
}

#[test]
fn configured_driver_matches_instance() {
    let config = config();
    assert_eq!(configured_driver(&config), &DriverKind::GenericAcp);
}

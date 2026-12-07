use std::{path::PathBuf, sync::Arc};

use agent_contracts::ProviderError;

use super::AgyAcpTransportFactory;
use crate::drivers::antigravity::{
    driver::AntigravityTransportFactory, spawn::AntigravityLaunchPlan,
    spawn::ANTIGRAVITY_RESUME_MODE,
};

fn plan(command: &str) -> AntigravityLaunchPlan {
    AntigravityLaunchPlan {
        command: PathBuf::from(command),
        args: vec!["acp".to_string()],
        cwd: std::env::temp_dir(),
        env: Default::default(),
        resume_mode: ANTIGRAVITY_RESUME_MODE,
    }
}

#[test]
fn rejects_a_plan_without_an_executable() {
    let factory = AgyAcpTransportFactory;
    let result = factory.spawn(&plan(""));
    match result {
        Ok(_) => panic!("an empty command must fail closed"),
        Err(error) => assert!(matches!(error, ProviderError::RuntimeUnavailable { .. })),
    }
}

#[test]
fn spawns_lazily_so_no_process_starts_on_registration() {
    // Building the transport must not fork a process: registration happens during a
    // passive boot, and a stale executable path must only fail on a real handshake.
    let factory = AgyAcpTransportFactory;
    let transport = factory
        .spawn(&plan("/nonexistent/agy-for-test"))
        .ok()
        .expect("lazy construction");
    assert!(Arc::strong_count(&transport) >= 1);
}

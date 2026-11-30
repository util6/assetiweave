use std::sync::Arc;

use agent_contracts::DriverKind;

use super::*;
use crate::test_support::FakeAdapter;

#[test]
fn registers_and_retrieves_adapters_by_driver() {
    let registry = ProviderAdapterRegistry::new();
    let adapter = Arc::new(FakeAdapter::new(DriverKind::Codex));
    registry.register(adapter);
    assert!(registry.get(&DriverKind::Codex).is_some());
    assert!(registry.get(&DriverKind::Claude).is_none());
    assert_eq!(registry.drivers(), vec![DriverKind::Codex]);
}

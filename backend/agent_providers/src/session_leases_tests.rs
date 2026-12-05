use super::*;

#[test]
fn acquire_and_drop_track_live_sessions_per_driver() {
    let registry = SessionLeaseRegistry::new();
    assert_eq!(registry.count("codex"), 0);

    let first = registry.acquire("codex");
    let second = registry.acquire("codex");
    assert_eq!(registry.count("codex"), 2);
    assert_eq!(registry.total(), 2);

    drop(first);
    assert_eq!(registry.count("codex"), 1);
    assert_eq!(registry.total(), 1);

    drop(second);
    assert_eq!(registry.count("codex"), 0);
    assert_eq!(registry.total(), 0);
}

#[test]
fn clones_share_one_registry() {
    let registry = SessionLeaseRegistry::new();
    let clone = registry.clone();
    let _lease = clone.acquire("kiro");
    assert_eq!(registry.count("kiro"), 1);
    assert_eq!(registry.total(), 1);
}

#[test]
fn drivers_are_counted_independently() {
    let registry = SessionLeaseRegistry::new();
    let _codex = registry.acquire("codex");
    let _kiro = registry.acquire("kiro");
    assert_eq!(registry.count("codex"), 1);
    assert_eq!(registry.count("kiro"), 1);
    assert_eq!(registry.count("claude"), 0);
    assert_eq!(registry.total(), 2);
}

#[test]
fn application_uses_only_canonical_context_directories() {
    let root = include_str!("mod.rs");
    assert!(root.contains("mod agents;"));
    assert!(!root.contains("mod agent_market;"));
    assert!(!root.contains("mod recent;"));
    assert!(!root.contains("mod skills;"));
    assert!(!root.contains("mod conversations;"));

    for context in [
        include_str!("memory/mod.rs"),
        include_str!("agents/mod.rs"),
        include_str!("system/mod.rs"),
    ] {
        assert!(
            !context.contains("::*;"),
            "Application context modules must expose named interfaces"
        );
    }
}

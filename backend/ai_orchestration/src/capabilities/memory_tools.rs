use asset_core::contracts::CliCommandRule;

/// Shared read-only `aiwc` allowlist used by `memory.cognition` and `memory.recall`.
pub(crate) fn read_only_memory_tools() -> Vec<CliCommandRule> {
    vec![
        CliCommandRule::read(&["conversation", "list"]),
        CliCommandRule::read(&["conversation", "outline"]),
        CliCommandRule::read(&["conversation", "card", "get"]),
        CliCommandRule::read(&["conversation", "search"]),
        CliCommandRule::read(&["memory", "state", "get"]),
        CliCommandRule::read(&["memory", "recent", "get"]),
        CliCommandRule::read(&["memory", "project", "get"]),
    ]
}

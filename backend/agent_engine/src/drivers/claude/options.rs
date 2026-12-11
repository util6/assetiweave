//! Claude-specific launch options that live in `driver_config`.
//!
//! `driver_config` for Claude is tolerant (no `deny_unknown_fields`), but the keys here are
//! the canonical spelling the detail panel writes — `camelCase`, matching the desktop panel:
//!
//! * `autoCompactAfter` — integer token threshold, clamped to `[100_000, 1_000_000]`.
//! * `compactIdleThreads` — `off` / `auto` / `aggressive`.
//!
//! The threshold maps onto the CLI's real `--autocompact <tokens>` flag. Idle-thread
//! compaction has no CLI equivalent in the current Claude Code build, so it is exported as
//! `CLAUDE_CODE_COMPACT_IDLE_THREADS` for the child process (documented best-effort hint).

use agent_contracts::{
    PermissionMode, ProviderInstanceConfig, CLAUDE_AUTO_COMPACT_MAX_TOKENS,
    CLAUDE_AUTO_COMPACT_MIN_TOKENS,
};

/// Lowest accepted auto-compact threshold, mirroring `--autocompact`'s documented floor.
///
/// The bound is owned by `agent_contracts` so the write-path validation and the
/// launch path cannot drift apart.
pub const AUTO_COMPACT_MIN: u64 = CLAUDE_AUTO_COMPACT_MIN_TOKENS;
/// Highest accepted auto-compact threshold.
pub const AUTO_COMPACT_MAX: u64 = CLAUDE_AUTO_COMPACT_MAX_TOKENS;

/// Idle-thread compaction strategy.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum CompactIdleStrategy {
    /// Never compact idle threads (default; preserves today's behaviour).
    #[default]
    Off,
    /// Compact once a thread has been idle past the driver's own threshold.
    Auto,
    /// Compact eagerly.
    Aggressive,
}

impl CompactIdleStrategy {
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim() {
            "" | "off" => Some(Self::Off),
            "auto" => Some(Self::Auto),
            "aggressive" => Some(Self::Aggressive),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Auto => "auto",
            Self::Aggressive => "aggressive",
        }
    }
}

/// Parsed compact settings of one instance.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ClaudeCompactSettings {
    pub auto_compact_after: Option<u64>,
    pub compact_idle_threads: CompactIdleStrategy,
}

/// Reads and defensively clamps the instance's compact settings.
pub fn compact_settings(config: &ProviderInstanceConfig) -> ClaudeCompactSettings {
    let Some(driver_config) = config.driver_config.as_ref() else {
        return ClaudeCompactSettings::default();
    };
    let auto_compact_after = driver_config
        .get("autoCompactAfter")
        .and_then(serde_json::Value::as_u64)
        .map(|tokens| tokens.clamp(AUTO_COMPACT_MIN, AUTO_COMPACT_MAX));
    let compact_idle_threads = driver_config
        .get("compactIdleThreads")
        .and_then(serde_json::Value::as_str)
        .and_then(CompactIdleStrategy::parse)
        .unwrap_or_default();
    ClaudeCompactSettings {
        auto_compact_after,
        compact_idle_threads,
    }
}

/// Extra argv contributed by compact settings.
pub fn compact_args(settings: &ClaudeCompactSettings) -> Vec<String> {
    match settings.auto_compact_after {
        Some(tokens) => vec!["--autocompact".to_string(), tokens.to_string()],
        None => Vec::new(),
    }
}

/// Extra child-process env contributed by compact settings.
pub fn compact_env(settings: &ClaudeCompactSettings) -> Vec<(String, String)> {
    if settings.compact_idle_threads == CompactIdleStrategy::Off {
        return Vec::new();
    }
    vec![(
        "CLAUDE_CODE_COMPACT_IDLE_THREADS".to_string(),
        settings.compact_idle_threads.as_str().to_string(),
    )]
}

/// Full launch inputs for [`super::home::claude_launch_args`].
#[derive(Clone, Copy, Debug)]
pub struct ClaudeLaunchOptions<'a> {
    pub config: &'a ProviderInstanceConfig,
    pub model: Option<&'a str>,
    pub resume_session: Option<&'a str>,
    pub plan_mode: bool,
    pub permission_mode: PermissionMode,
    /// Traceless execution: the CLI must not write the session to disk.
    ///
    /// This has to be decided here because the flag is fixed at spawn time; there is no later
    /// moment at which the session could be made traceless.
    pub ephemeral: bool,
}

#[cfg(test)]
#[path = "options_tests.rs"]
mod tests;

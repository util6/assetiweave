//! Pure-kernel CLI policy scope contracts shared between `ai_orchestration` and `aiwc`.
//!
//! Zero I/O and zero business-slice dependencies (ADR-0029 / ADR-0031).

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Environment variable carrying the ephemeral policy token injected into controlled ACP runs.
pub const AIWC_POLICY_TOKEN_ENV: &str = "AIWC_POLICY_TOKEN";

/// Environment variable pointing controlled subprocesses at the exact `aiwc` binary.
pub const AIWC_BIN_ENV: &str = "AIWC_BIN";

/// Conservative default cap on bytes returned by a single policy-scoped `aiwc` invocation.
pub const DEFAULT_CLI_POLICY_MAX_OUTPUT_BYTES: usize = 256 * 1024;

/// Coarse read/write classification for an allowed `aiwc` command prefix.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CliCommandAction {
    Read,
    Write,
}

/// One allowlisted `aiwc` subcommand prefix (e.g. `["conversation", "outline"]`).
#[derive(Clone, Debug, Deserialize, Eq, Hash, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub struct CliCommandRule {
    pub prefix: Vec<String>,
    pub action: CliCommandAction,
}

impl CliCommandRule {
    pub fn read(prefix: &[&str]) -> Self {
        Self {
            prefix: prefix.iter().map(|s| (*s).to_string()).collect(),
            action: CliCommandAction::Read,
        }
    }

    pub fn write(prefix: &[&str]) -> Self {
        Self {
            prefix: prefix.iter().map(|s| (*s).to_string()).collect(),
            action: CliCommandAction::Write,
        }
    }
}

/// Scoped allowlist attached to an ephemeral `aiwc` policy token.
#[derive(Clone, Debug, Deserialize, Eq, Hash, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub struct CliPolicyScope {
    pub capability_id: String,
    pub allowed_commands: Vec<CliCommandRule>,
    pub max_output_bytes: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at_unix_secs: Option<i64>,
}

/// Returns true when `token` matches the allowed ASCII URL-safe policy token syntax.
pub fn is_valid_policy_token_format(token: &str) -> bool {
    let len = token.len();
    if !(16..=128).contains(&len) {
        return false;
    }
    token
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// Returns true iff subcommand `argv` (without the leading executable name) matches at least one
/// non-empty rule prefix in `scope`.
pub fn is_command_allowed(scope: &CliPolicyScope, argv: &[String]) -> bool {
    if argv.is_empty() || argv.iter().any(|arg| arg.contains('\0')) {
        return false;
    }
    scope.allowed_commands.iter().any(|rule| {
        !rule.prefix.is_empty()
            && argv.len() >= rule.prefix.len()
            && rule
                .prefix
                .iter()
                .zip(argv.iter())
                .all(|(expected, actual)| !expected.is_empty() && expected == actual)
    })
}

/// Time-aware variant of [`is_command_allowed`].
pub fn is_command_allowed_at(
    scope: &CliPolicyScope,
    argv: &[String],
    now_unix_secs: i64,
) -> bool {
    if let Some(expires_at) = scope.expires_at_unix_secs {
        if now_unix_secs > expires_at {
            return false;
        }
    }
    is_command_allowed(scope, argv)
}

#[cfg(test)]
#[path = "cli_policy_tests.rs"]
mod tests;

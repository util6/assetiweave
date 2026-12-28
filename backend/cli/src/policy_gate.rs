//! Process-level sealed `AIWC_POLICY_TOKEN` gate enforced before opening SQLite (ADR-0031 T08).

use std::path::Path;

use asset_core::contracts::{
    is_command_allowed_at, normalize_cli_argv_for_policy, verify_sealed_policy_token,
};
use asset_core::host::load_cli_policy_key;

use crate::error::CliError;

/// Enforces `token` (when present) strictly read-only before `CliService::bootstrap_with_intent`.
///
/// When `token` is `None`, interactive/user CLI invocations proceed untouched.
pub fn enforce_policy_token(
    token: Option<&str>,
    raw_args: &[String],
    home_dir: &Path,
    now_unix_secs: i64,
) -> Result<(), Box<CliError>> {
    let Some(token) = token else {
        return Ok(());
    };
    if token.trim().is_empty() {
        return Err(Box::new(CliError::new(
            "POLICY_DENIED",
            "AIWC_POLICY_TOKEN is empty; refusing policy-scoped execution",
        )));
    }
    let key = load_cli_policy_key(home_dir)
        .map_err(|err| {
            Box::new(CliError::new(
                "POLICY_DENIED",
                format!("failed to load policy key: {err}"),
            ))
        })?
        .ok_or_else(|| {
            Box::new(CliError::new(
                "POLICY_DENIED",
                "policy key is absent; refusing policy-scoped execution",
            ))
        })?;
    let scope = verify_sealed_policy_token(token, &key, now_unix_secs).map_err(|err| {
        Box::new(CliError::new(
            "POLICY_DENIED",
            format!("invalid policy token: {err}"),
        ))
    })?;
    let normalized = normalize_cli_argv_for_policy(raw_args).map_err(|err| {
        Box::new(CliError::new(
            "POLICY_DENIED",
            format!("command rejected: {err}"),
        ))
    })?;
    if !is_command_allowed_at(&scope, &normalized, now_unix_secs) {
        return Err(Box::new(CliError::new(
            "POLICY_DENIED",
            format!(
                "command '{}' is not allowed by capability '{}' policy scope",
                normalized.join(" "),
                scope.capability_id
            ),
        )));
    }
    Ok(())
}

#[cfg(test)]
#[path = "policy_gate_tests.rs"]
mod tests;

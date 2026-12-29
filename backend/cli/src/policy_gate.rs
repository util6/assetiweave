//! Process-level sealed `AIWC_POLICY_TOKEN` gate enforced before opening SQLite (ADR-0031 T08).

use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};

use asset_core::contracts::{
    is_command_allowed_at, normalize_cli_argv_for_policy, verify_sealed_policy_token,
    CliPolicyScope,
};
use asset_core::host::load_cli_policy_key;

use crate::error::CliError;

static POLICY_MAX_OUTPUT_BYTES: AtomicUsize = AtomicUsize::new(0);

/// Records (or clears with `None`) the active Channel A stdout byte limit for this CLI process.
pub fn set_active_policy_max_output_bytes(max_bytes: Option<usize>) {
    POLICY_MAX_OUTPUT_BYTES.store(max_bytes.unwrap_or(0), Ordering::Release);
}

/// Returns the active Channel A stdout byte limit, if enforced.
pub fn active_policy_max_output_bytes() -> Option<usize> {
    let val = POLICY_MAX_OUTPUT_BYTES.load(Ordering::Acquire);
    (val > 0).then_some(val)
}

/// Truncates `text` on a valid UTF-8 boundary so the returned string never exceeds `max_bytes`.
pub fn apply_policy_output_limit(text: String, max_bytes: usize) -> String {
    let total_bytes = text.len();
    if total_bytes <= max_bytes {
        return text;
    }
    if max_bytes == 0 {
        return String::new();
    }
    let notice = format!("\n...[truncated to {max_bytes} bytes (total {total_bytes} bytes)]\n");
    if notice.len() < max_bytes {
        let mut end = max_bytes - notice.len();
        while end > 0 && !text.is_char_boundary(end) {
            end -= 1;
        }
        format!("{}{}", &text[..end], notice)
    } else {
        let mut end = max_bytes;
        while end > 0 && !text.is_char_boundary(end) {
            end -= 1;
        }
        text[..end].to_string()
    }
}

/// Applies the active process-level policy stdout cap when enforced; otherwise returns `text` verbatim.
pub fn limit_policy_output(text: String) -> String {
    match active_policy_max_output_bytes() {
        Some(max_bytes) => apply_policy_output_limit(text, max_bytes),
        None => text,
    }
}

/// Enforces `token` (when present) strictly read-only before `CliService::bootstrap_with_intent`.
///
/// When `token` is `None`, interactive/user CLI invocations proceed untouched and return `Ok(None)`.
pub fn enforce_policy_token(
    token: Option<&str>,
    raw_args: &[String],
    home_dir: &Path,
    now_unix_secs: i64,
) -> Result<Option<CliPolicyScope>, Box<CliError>> {
    let Some(token) = token else {
        return Ok(None);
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
    Ok(Some(scope))
}

#[cfg(test)]
#[path = "policy_gate_tests.rs"]
mod tests;

//! In-memory ephemeral `aiwc` policy token registry consumed by controlled ACP runs (T08).

use std::{
    collections::HashMap,
    sync::RwLock,
};

use asset_core::contracts::{is_command_allowed_at, is_valid_policy_token_format, CliPolicyScope};

/// Thread-safe registry mapping short-lived opaque tokens to [`CliPolicyScope`] allowlists.
#[derive(Debug, Default)]
pub struct CliPolicyRegistry {
    tokens: RwLock<HashMap<String, CliPolicyScope>>,
}

impl CliPolicyRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers `scope` under a freshly generated random URL-safe token.
    pub fn issue(&self, scope: CliPolicyScope) -> String {
        let token = format!("aiwc_{}", uuid::Uuid::new_v4().simple());
        if let Ok(mut map) = self.tokens.write() {
            map.insert(token.clone(), scope);
        }
        token
    }

    /// Verifies `token` and `argv` against the current wall-clock timestamp.
    pub fn verify(&self, token: &str, argv: &[String]) -> bool {
        let now = chrono::Utc::now().timestamp();
        self.verify_at(token, argv, now)
    }

    /// Verifies `token` and `argv` against an explicit Unix timestamp.
    pub fn verify_at(&self, token: &str, argv: &[String], now_unix_secs: i64) -> bool {
        if !is_valid_policy_token_format(token) {
            return false;
        }
        let Ok(map) = self.tokens.read() else {
            return false;
        };
        let Some(scope) = map.get(token) else {
            return false;
        };
        is_command_allowed_at(scope, argv, now_unix_secs)
    }

    /// Returns a cloned copy of the scope bound to `token`, if registered.
    pub fn scope_for(&self, token: &str) -> Option<CliPolicyScope> {
        if !is_valid_policy_token_format(token) {
            return None;
        }
        self.tokens.read().ok()?.get(token).cloned()
    }

    /// Revokes a previously issued token (idempotent).
    pub fn revoke(&self, token: &str) {
        if let Ok(mut map) = self.tokens.write() {
            map.remove(token);
        }
    }
}

#[cfg(test)]
#[path = "cli_policy_tests.rs"]
mod tests;

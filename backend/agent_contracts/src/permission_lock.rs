//! Declarative recognition of an agent's session permission selector.
//!
//! ACP v1 has **no** standard permission config-option category, so a client that must force a
//! temporary session back into approval-required mode has to recognise the selector from what
//! the agent advertises. Doing that with a per-driver `if` would violate the "never branch on
//! [`crate::DriverKind`] or a runtime name" red line, so the recognition lives here instead: a
//! pure predicate over the option's own declared metadata, driven by two allow-lists.
//!
//! Nothing is guessed. An option that is not confidently recognised yields
//! [`PermissionRelock::Unrecognized`] and the caller logs a warning and continues — the other
//! two no-tool locks still prevent tool side effects.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Option ids / categories that unambiguously name a permission or approval selector.
///
/// Matching is on the normalized token, so `permission_mode`, `permissionMode` and
/// `PERMISSION-MODE` are the same declaration.
const PERMISSION_OPTION_TOKENS: [&str; 9] = [
    "permission",
    "permissions",
    "permissionmode",
    "approval",
    "approvalpolicy",
    "approvalmode",
    "autoapprove",
    "autonomy",
    "sandboxmode",
];

/// Values that mean "act without asking the user".
const AUTO_APPROVE_VALUES: [&str; 11] = [
    "yolo",
    "auto",
    "autoedit",
    "autoaccept",
    "autoapprove",
    "acceptEdits",
    "bypasspermissions",
    "fullaccess",
    "never",
    "always",
    "dangerously",
];

/// Values that mean "ask the user before acting".
const APPROVAL_REQUIRED_VALUES: [&str; 10] = [
    "default",
    "supervised",
    "ask",
    "onrequest",
    "untrusted",
    "prompt",
    "manual",
    "readonly",
    "plan",
    "reject",
];

/// One advertised session config option, reduced to the fields the predicate reads.
#[derive(Clone, Debug, Default, Deserialize, Eq, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub struct PermissionLockOption {
    /// Option id as advertised by the agent.
    pub id: String,
    /// Human-readable option name.
    #[serde(default)]
    pub name: String,
    /// Declared category, when the agent supplies one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
    /// Currently selected value.
    #[serde(default)]
    pub current_value: String,
    /// Every value the agent offers for this option.
    #[serde(default)]
    pub values: Vec<String>,
}

/// What the caller must do about the permission selector of one session.
#[derive(Clone, Debug, Deserialize, Eq, JsonSchema, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PermissionRelock {
    /// No option in this session looks like a permission selector.
    ///
    /// Nothing to lock; the caller must **not** invent a `set_config_option` call.
    NoSelector,
    /// The selector exists and already sits in an approval-required value.
    AlreadyLocked {
        /// Option id the verdict was computed for.
        option_id: String,
    },
    /// The selector sits in an auto-approve value and must be forced back before prompting.
    Relock {
        /// Option id to send through `session/set_config_option`.
        option_id: String,
        /// Value to select, always one the agent itself advertised.
        value: String,
    },
    /// Nothing could be confidently recognised; the caller warns and continues.
    Unrecognized,
}

/// Normalizes a declared token for comparison: lowercase, separators removed.
fn normalize(raw: &str) -> String {
    raw.chars()
        .filter(|ch| ch.is_ascii_alphanumeric())
        .map(|ch| ch.to_ascii_lowercase())
        .collect()
}

fn is_permission_option(option: &PermissionLockOption) -> bool {
    let id = normalize(&option.id);
    let name = normalize(&option.name);
    let category = option
        .category
        .as_deref()
        .map(normalize)
        .unwrap_or_default();
    PERMISSION_OPTION_TOKENS
        .iter()
        .any(|token| id == *token || name == *token || category == *token)
}

fn is_auto_approve(value: &str) -> bool {
    let normalized = normalize(value);
    AUTO_APPROVE_VALUES
        .iter()
        .any(|candidate| normalize(candidate) == normalized)
}

fn is_approval_required(value: &str) -> bool {
    let normalized = normalize(value);
    APPROVAL_REQUIRED_VALUES
        .iter()
        .any(|candidate| normalize(candidate) == normalized)
}

/// Decides what to do about the permission selector of one freshly created session.
pub fn plan_permission_relock(options: &[PermissionLockOption]) -> PermissionRelock {
    let Some(option) = options.iter().find(|option| is_permission_option(option)) else {
        return PermissionRelock::NoSelector;
    };
    if is_approval_required(&option.current_value) {
        return PermissionRelock::AlreadyLocked {
            option_id: option.id.clone(),
        };
    }
    if !is_auto_approve(&option.current_value) {
        // The selector exists but its current value is not in either allow-list. Guessing a
        // replacement would be worse than doing nothing, so the caller is told to warn.
        return PermissionRelock::Unrecognized;
    }
    let Some(value) = option
        .values
        .iter()
        .find(|value| is_approval_required(value))
    else {
        // Auto-approve is active and the agent offers no approval-required alternative.
        return PermissionRelock::Unrecognized;
    };
    PermissionRelock::Relock {
        option_id: option.id.clone(),
        value: value.clone(),
    }
}

#[cfg(test)]
#[path = "permission_lock_tests.rs"]
mod tests;

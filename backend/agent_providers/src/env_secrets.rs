//! Sensitive environment-variable plumbing for the control plane.
//!
//! ## Why a separate blob
//!
//! [`crate::credentials::ProviderCredentialStore`] keeps exactly one file per
//! instance (`<instance>.json`) for the instance's *auth* credential. Sensitive
//! environment variables are a different class of secret and must survive a
//! `sign_out_instance` (logout wipes auth, not runtime configuration). They are
//! therefore persisted in a sibling `<instance>.env.json` blob with the same
//! `0600`-atomic-write contract.
//!
//! The blob is a flat `{ "<NAME>": "<value>" }` JSON object. `ProviderEnvVar`
//! rows keep only `secret_ref = "<NAME>"`; the plaintext never enters SQLite and
//! never leaves the process except through
//! `ProviderService::effective_instance_config`, which fills it into the ephemeral
//! config handed to the engine.

use std::collections::BTreeMap;

/// Decodes a blob, treating unreadable bytes as "no stored secrets".
///
/// A corrupt blob must not brick the providers workspace; the operator simply
/// re-enters the value.
pub fn decode(raw: Option<&[u8]>) -> BTreeMap<String, String> {
    let Some(bytes) = raw else {
        return BTreeMap::new();
    };
    serde_json::from_slice::<BTreeMap<String, String>>(bytes).unwrap_or_default()
}

/// Encodes secrets into the persisted blob shape.
pub fn encode(secrets: &BTreeMap<String, String>) -> Vec<u8> {
    serde_json::to_vec(secrets).unwrap_or_else(|_| b"{}".to_vec())
}

#[cfg(test)]
#[path = "env_secrets_tests.rs"]
mod tests;

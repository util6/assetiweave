//! Deterministic per-instance directory planning for Antigravity accounts.
//!
//! [`StorageLayout::NativePrimary`] reuses the developer's real `~/.gemini`: a single local
//! machine already has exactly one Antigravity login there, and an empty profile can never be
//! signed in. [`StorageLayout::AuthOverlay`] places a thin managed directory below the control
//! plane's state root and keeps its own files private to the instance (`0700` directories,
//! `0600` atomic writes, a linked directory or file is refused rather than followed).
//! [`StorageLayout::IsolatedData`] is not an Antigravity layout and is rejected.
//!
//! # Known gap (#416 Track A)
//!
//! An `AuthOverlay` Antigravity profile does **not** yet project the native home's shared
//! entries (sessions, archives, skills, rules, commands, cross-process write locks) back through
//! single-level symlinks the way the Codex and CodeBuddy overlays do. Until that lands, a
//! managed Antigravity account sees an empty session history in its own profile. The overlay
//! directory policy below is therefore "credentials private, data not yet shared".

use std::path::{Path, PathBuf};

use agent_contracts::{ProviderError, ProviderInstanceId, StorageLayout};
use sha2::{Digest, Sha256};

/// Hex-encoded SHA-256 key derived from a [`ProviderInstanceId`].
pub fn instance_storage_key(instance_id: &ProviderInstanceId) -> String {
    let digest = Sha256::digest(instance_id.as_str().as_bytes());
    let mut key = String::with_capacity(digest.len() * 2);
    for byte in digest {
        use std::fmt::Write as _;
        let _ = write!(key, "{byte:02x}");
    }
    key
}

/// Filesystem roots allocated to a single Antigravity account instance.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AntigravityInstanceDirectories {
    /// Isolated `GEMINI_HOME` profile holding credentials, sessions, and caches.
    pub profile: PathBuf,
    /// T3-owned temp directory used as the runtime's unpack location.
    pub runtime_temp: PathBuf,
}

impl AntigravityInstanceDirectories {
    /// Returns the ACP application-data directory nested below the profile.
    pub fn acp_directory(&self) -> PathBuf {
        self.profile.join("antigravity-acp")
    }

    /// Returns the OAuth token file managed by the ACP runtime.
    pub fn token_path(&self) -> PathBuf {
        self.acp_directory().join("acp_token.json")
    }

    /// Returns the file-based token fallback used by the 1.5 CLI.
    pub fn cli_token_path(&self) -> PathBuf {
        self.acp_directory().join("antigravity-oauth-token")
    }

    /// Returns the profile settings file selecting the account's auth method.
    pub fn settings_path(&self) -> PathBuf {
        self.acp_directory().join("settings.json")
    }
}

/// Resolves the directories for `instance_id` under `state_dir`.
///
/// `AuthOverlay` hashes the instance id below `state_dir` and keeps the runtime temp directory
/// beside it. `NativePrimary` points the profile at the host's real `~/.gemini` and only keeps
/// the runtime temp directory inside app state. `IsolatedData` has no Antigravity meaning.
pub fn resolve_instance_directories(
    state_dir: &Path,
    instance_id: &ProviderInstanceId,
    layout: StorageLayout,
) -> Result<AntigravityInstanceDirectories, ProviderError> {
    match layout {
        StorageLayout::IsolatedData => Err(ProviderError::Validation {
            message: format!(
                "Antigravity instance '{}' cannot use the isolated-data layout: Antigravity \
                 keeps its state in GEMINI_HOME, which this driver owns directly.",
                instance_id
            ),
        }),
        StorageLayout::AuthOverlay => {
            let key = instance_storage_key(instance_id);
            Ok(AntigravityInstanceDirectories {
                profile: state_dir.join("providers").join("antigravity").join(&key),
                // Keep the short prefix near the profile: archive members under the longer
                // profile path can exceed Windows' 260-character limit.
                runtime_temp: state_dir
                    .join("antigravity-tmp")
                    .join(&key[..12.min(key.len())]),
            })
        }
        StorageLayout::NativePrimary => {
            let home = dirs::home_dir().ok_or_else(|| ProviderError::RuntimeUnavailable {
                message: "cannot resolve the host home directory for Antigravity".to_string(),
            })?;
            Ok(AntigravityInstanceDirectories {
                profile: home.join(".gemini"),
                runtime_temp: state_dir.join("antigravity-tmp").join("native"),
            })
        }
    }
}

#[cfg(test)]
#[path = "storage_tests.rs"]
mod tests;

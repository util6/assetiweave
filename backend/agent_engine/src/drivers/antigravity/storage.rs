//! Deterministic per-instance directory isolation for Antigravity accounts.
//!
//! T3 Code hashes the instance ID with SHA-256 and places every profile below a shared state
//! directory, so accounts whose IDs differ only by case stay separate on case-insensitive
//! filesystems. This module reproduces that layout and keeps [`StorageLayout::NativePrimary`]
//! as an explicit, honest error until a native-affinity mode is implemented.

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

/// Resolves the isolated directories for `instance_id` under `state_dir`.
///
/// `T3Isolated` is the only implemented layout. `NativePrimary` is reserved for a future
/// native-affinity mode and fails explicitly instead of silently sharing host state.
pub fn resolve_instance_directories(
    state_dir: &Path,
    instance_id: &ProviderInstanceId,
    layout: StorageLayout,
) -> Result<AntigravityInstanceDirectories, ProviderError> {
    match layout {
        StorageLayout::T3Isolated => {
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
        StorageLayout::NativePrimary => Err(ProviderError::UnsupportedCapability {
            capability: "storage_layout.native_primary".to_string(),
            message: "Antigravity currently supports only the T3-isolated storage layout."
                .to_string(),
        }),
    }
}

#[cfg(test)]
#[path = "storage_tests.rs"]
mod tests;

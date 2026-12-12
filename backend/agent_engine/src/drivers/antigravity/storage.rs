//! Deterministic per-instance directory planning for Antigravity accounts.
//!
//! [`StorageLayout::NativePrimary`] reuses the developer's real `~/.gemini`: a single local
//! machine already has exactly one Antigravity login there, and an empty profile can never be
//! signed in. [`StorageLayout::AuthOverlay`] places a thin managed directory under
//! `@local-data/provider-accounts/antigravity/<instance_id>` and projects every shared entry back
//! to the native `~/.gemini` through a single-layer direct symlink (ADR-0001), so a managed
//! account keeps its credentials private while its sessions stay where the user reads them.
//! [`StorageLayout::IsolatedData`] is not an Antigravity layout and is rejected.
//!
//! The projection itself lives in [`super::overlay`]; this module only decides *where* things go.

use std::path::{Path, PathBuf};

use agent_contracts::{ProviderError, ProviderInstanceId, StorageLayout};
use sha2::{Digest, Sha256};

/// Hex-encoded SHA-256 key derived from a [`ProviderInstanceId`].
///
/// Used only for the short runtime temp prefix, where Windows' 260-character limit makes a long
/// instance id unsafe. The managed **profile** directory uses the instance id verbatim, as the
/// ticket requires.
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
    /// `GEMINI_HOME` handed to the child: the native home, or the managed overlay.
    pub profile: PathBuf,
    /// The native `~/.gemini` this overlay projects from.
    ///
    /// `None` for [`StorageLayout::NativePrimary`], where the profile *is* the native home and
    /// nothing may be projected or chmod-ed.
    pub native_home: Option<PathBuf>,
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

    /// True when this instance owns a managed overlay rather than the native home.
    pub fn is_overlay(&self) -> bool {
        self.native_home.is_some()
    }
}

/// The host's own `~/.gemini`.
pub fn native_gemini_home() -> Result<PathBuf, ProviderError> {
    dirs::home_dir()
        .map(|home| home.join(".gemini"))
        .ok_or_else(|| ProviderError::RuntimeUnavailable {
            message: "cannot resolve the host home directory for Antigravity".to_string(),
        })
}

/// Resolves the directories for `instance_id`.
///
/// * `state_dir` owns only the runtime temp directory.
/// * `accounts_root` is `@local-data/provider-accounts/antigravity`; an overlay profile lives at
///   `accounts_root/<instance_id>` so the path is readable and matches the ticket anchor.
/// * `native_home` is the host's `~/.gemini`. It is a parameter rather than a lookup so a
///   sandbox or a test can point an overlay at a fixture instead of the developer's real home.
pub fn resolve_instance_directories(
    state_dir: &Path,
    accounts_root: &Path,
    native_home: &Path,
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
                profile: accounts_root.join(instance_id.as_str()),
                native_home: Some(native_home.to_path_buf()),
                // Keep the short prefix near the profile: archive members under the longer
                // profile path can exceed Windows' 260-character limit.
                runtime_temp: state_dir
                    .join("antigravity-tmp")
                    .join(&key[..12.min(key.len())]),
            })
        }
        StorageLayout::NativePrimary => Ok(AntigravityInstanceDirectories {
            profile: native_home.to_path_buf(),
            native_home: None,
            runtime_temp: state_dir.join("antigravity-tmp").join("native"),
        }),
    }
}

#[cfg(test)]
#[path = "storage_tests.rs"]
mod tests;

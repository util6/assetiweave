//! Host-local HMAC key management for sealed `aiwc` policy tokens (ADR-0031 T08).
//!
//! Stored at `<home>/.runtime/cli-policy.key` with `0o600` permissions on Unix.
//! Key material is never logged and never persisted inside SQLite.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use crate::contracts::{InfraError, InfraResult};

const KEY_LEN: usize = 32;
const KEY_DIR: &str = ".runtime";
const KEY_FILE: &str = "cli-policy.key";

/// Returns the canonical key path under `home_dir`.
pub fn cli_policy_key_path(home_dir: &Path) -> PathBuf {
    home_dir.join(KEY_DIR).join(KEY_FILE)
}

/// Reads an existing 32-byte key strictly read-only without creating files or directories.
pub fn load_cli_policy_key(home_dir: &Path) -> InfraResult<Option<[u8; KEY_LEN]>> {
    let path = cli_policy_key_path(home_dir);
    if !path.exists() {
        return Ok(None);
    }
    let bytes = fs::read(&path)
        .map_err(|err| InfraError::external(format!("failed to read cli policy key: {err}")))?;
    let key: [u8; KEY_LEN] = bytes.try_into().map_err(|_| {
        InfraError::external(
            "cli policy key file has invalid length (expected 32 bytes)".to_string(),
        )
    })?;
    Ok(Some(key))
}

/// Loads the existing 32-byte key or atomically generates and persists a fresh one (`0o600` on Unix).
pub fn load_or_create_cli_policy_key(home_dir: &Path) -> InfraResult<[u8; KEY_LEN]> {
    if let Some(existing) = load_cli_policy_key(home_dir)? {
        return Ok(existing);
    }

    let dir = home_dir.join(KEY_DIR);
    let final_path = cli_policy_key_path(home_dir);
    crate::runtime::config::ensure_test_filesystem_mutation_isolated(
        &final_path,
        "create cli policy key",
    )?;
    fs::create_dir_all(&dir).map_err(|err| {
        InfraError::external(format!("failed to create runtime key directory: {err}"))
    })?;

    let mut key = [0u8; KEY_LEN];
    key[..16].copy_from_slice(uuid::Uuid::new_v4().as_bytes());
    key[16..].copy_from_slice(uuid::Uuid::new_v4().as_bytes());

    let tmp_path = dir.join(format!("{KEY_FILE}.tmp.{}", uuid::Uuid::new_v4().simple()));
    {
        let mut opts = fs::OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let mut file = opts.open(&tmp_path).map_err(|err| {
            InfraError::external(format!("failed to create temp cli policy key: {err}"))
        })?;
        file.write_all(&key).map_err(|err| {
            let _ = fs::remove_file(&tmp_path);
            InfraError::external(format!("failed to write temp cli policy key: {err}"))
        })?;
        file.sync_all().map_err(|err| {
            let _ = fs::remove_file(&tmp_path);
            InfraError::external(format!("failed to flush temp cli policy key: {err}"))
        })?;
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&tmp_path, fs::Permissions::from_mode(0o600)).map_err(|err| {
            let _ = fs::remove_file(&tmp_path);
            InfraError::external(format!(
                "failed to restrict cli policy key permissions: {err}"
            ))
        })?;
    }

    // Atomically publish without clobbering a concurrent initializer's key.
    #[cfg(unix)]
    {
        match fs::hard_link(&tmp_path, &final_path) {
            Ok(()) => {
                let _ = fs::remove_file(&tmp_path);
                Ok(key)
            }
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {
                let _ = fs::remove_file(&tmp_path);
                load_cli_policy_key(home_dir)?.ok_or_else(|| {
                    InfraError::external(
                        "cli policy key vanished during concurrent init".to_string(),
                    )
                })
            }
            Err(err) => {
                let _ = fs::remove_file(&tmp_path);
                Err(InfraError::external(format!(
                    "failed to persist cli policy key: {err}"
                )))
            }
        }
    }
    #[cfg(not(unix))]
    {
        if final_path.exists() {
            let _ = fs::remove_file(&tmp_path);
            return load_cli_policy_key(home_dir)?.ok_or_else(|| {
                InfraError::external("cli policy key vanished during concurrent init".to_string())
            });
        }
        fs::rename(&tmp_path, &final_path).map_err(|err| {
            let _ = fs::remove_file(&tmp_path);
            InfraError::external(format!("failed to persist cli policy key: {err}"))
        })?;
        Ok(key)
    }
}

#[cfg(test)]
#[path = "cli_policy_key_tests.rs"]
mod tests;

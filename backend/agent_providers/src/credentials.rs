//! Local provider credential storage with zero system-keychain popups.
//!
//! Contract:
//! - the credential directory is `0700` and each file is `0600` on Unix;
//! - writes use a same-directory temporary file plus atomic rename, so a crash
//!   can never leave a half-written credential;
//! - the database stores only an opaque `credential_ref`; raw secrets never
//!   enter SQLite or logs.

use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};

use agent_contracts::ProviderInstanceId;

use crate::error::ProviderServiceError;

#[cfg(unix)]
const DIRECTORY_MODE: u32 = 0o700;
#[cfg(unix)]
const FILE_MODE: u32 = 0o600;

/// File-backed credential store owned by the control plane.
#[derive(Clone, Debug)]
pub struct ProviderCredentialStore {
    root: PathBuf,
}

impl ProviderCredentialStore {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn path_for(
        &self,
        instance_id: &ProviderInstanceId,
    ) -> Result<PathBuf, ProviderServiceError> {
        Ok(self
            .root
            .join(format!("{}.json", validate_id(instance_id.as_str())?)))
    }

    /// Path of the instance's sensitive environment-variable blob.
    ///
    /// The auth credential keeps `<instance>.json`; sensitive env values live in a
    /// sibling `<instance>.env.json` so signing out (which deletes the auth file)
    /// never destroys unrelated runtime configuration. Both files share the same
    /// `0700` directory / `0600` file contract and the same atomic write path.
    pub fn env_path_for(
        &self,
        instance_id: &ProviderInstanceId,
    ) -> Result<PathBuf, ProviderServiceError> {
        Ok(self
            .root
            .join(format!("{}.env.json", validate_id(instance_id.as_str())?)))
    }

    /// Returns the opaque reference persisted in `provider_instances.credential_ref`.
    pub fn credential_ref(instance_id: &ProviderInstanceId) -> String {
        instance_id.to_string()
    }

    /// Atomically writes credential bytes and returns the opaque reference.
    pub fn write(
        &self,
        instance_id: &ProviderInstanceId,
        bytes: &[u8],
    ) -> Result<String, ProviderServiceError> {
        self.write_at(self.path_for(instance_id)?, bytes)?;
        Ok(Self::credential_ref(instance_id))
    }

    /// Reads raw credential bytes; missing files return `None`.
    pub fn read(
        &self,
        instance_id: &ProviderInstanceId,
    ) -> Result<Option<Vec<u8>>, ProviderServiceError> {
        self.read_at(self.path_for(instance_id)?)
    }

    /// Atomically writes the sensitive env blob and returns nothing on success.
    pub fn write_env_secrets(
        &self,
        instance_id: &ProviderInstanceId,
        bytes: &[u8],
    ) -> Result<(), ProviderServiceError> {
        self.write_at(self.env_path_for(instance_id)?, bytes)
    }

    /// Reads the sensitive env blob; a never-written instance returns `None`.
    pub fn read_env_secrets(
        &self,
        instance_id: &ProviderInstanceId,
    ) -> Result<Option<Vec<u8>>, ProviderServiceError> {
        self.read_at(self.env_path_for(instance_id)?)
    }

    /// Removes the sensitive env blob. Missing files are a successful no-op.
    pub fn delete_env_secrets(
        &self,
        instance_id: &ProviderInstanceId,
    ) -> Result<bool, ProviderServiceError> {
        self.delete_at(self.env_path_for(instance_id)?)
    }

    fn read_at(&self, path: PathBuf) -> Result<Option<Vec<u8>>, ProviderServiceError> {
        match fs::read(&path) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(credential_io(error)),
        }
    }

    fn delete_at(&self, path: PathBuf) -> Result<bool, ProviderServiceError> {
        match fs::remove_file(&path) {
            Ok(()) => Ok(true),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(error) => Err(credential_io(error)),
        }
    }

    fn write_at(&self, target: PathBuf, bytes: &[u8]) -> Result<(), ProviderServiceError> {
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(credential_io)?;
            restrict_directory(parent)?;
        }
        let stem = target
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| "credential".to_string());
        let temp = target.with_file_name(format!("{stem}.{}.tmp", uuid::Uuid::new_v4()));
        {
            let mut options = fs::OpenOptions::new();
            options.write(true).create_new(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                options.mode(FILE_MODE);
            }
            let mut file = options.open(&temp).map_err(credential_io)?;
            file.write_all(bytes).map_err(credential_io)?;
            file.sync_all().map_err(credential_io)?;
        }
        if let Err(error) = replace_file(&temp, &target) {
            let _ = fs::remove_file(&temp);
            return Err(credential_io(error));
        }
        restrict_file(&target)
    }

    /// Removes a credential file. Missing files are a successful no-op.
    pub fn delete(&self, instance_id: &ProviderInstanceId) -> Result<bool, ProviderServiceError> {
        self.delete_at(self.path_for(instance_id)?)
    }

    /// Restores a previously read credential snapshot, or deletes the file when
    /// the snapshot was absent. Used by service-level rollback paths.
    pub fn restore(
        &self,
        instance_id: &ProviderInstanceId,
        previous: Option<&[u8]>,
    ) -> Result<(), ProviderServiceError> {
        match previous {
            Some(bytes) => {
                self.write(instance_id, bytes)?;
                Ok(())
            }
            None => {
                self.delete(instance_id)?;
                Ok(())
            }
        }
    }
}

fn validate_id(instance_id: &str) -> Result<&str, ProviderServiceError> {
    let trimmed = instance_id.trim();
    let valid = !trimmed.is_empty()
        && trimmed.len() <= 128
        && trimmed
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '-' || ch == '_');
    if !valid {
        return Err(ProviderServiceError::Credential {
            message: format!("invalid provider instance id for credential storage: {instance_id}"),
        });
    }
    Ok(trimmed)
}

fn credential_io(error: std::io::Error) -> ProviderServiceError {
    ProviderServiceError::Credential {
        message: error.to_string(),
    }
}

#[cfg(unix)]
fn restrict_directory(path: &Path) -> Result<(), ProviderServiceError> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(DIRECTORY_MODE)).map_err(credential_io)
}

#[cfg(not(unix))]
fn restrict_directory(_path: &Path) -> Result<(), ProviderServiceError> {
    Ok(())
}

#[cfg(unix)]
fn restrict_file(path: &Path) -> Result<(), ProviderServiceError> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(FILE_MODE)).map_err(credential_io)
}

#[cfg(not(unix))]
fn restrict_file(_path: &Path) -> Result<(), ProviderServiceError> {
    Ok(())
}

#[cfg(windows)]
fn replace_file(source: &Path, target: &Path) -> std::io::Result<()> {
    if target.exists() {
        fs::remove_file(target)?;
    }
    fs::rename(source, target)
}

#[cfg(not(windows))]
fn replace_file(source: &Path, target: &Path) -> std::io::Result<()> {
    fs::rename(source, target)
}

#[cfg(test)]
#[path = "credentials_tests.rs"]
mod tests;

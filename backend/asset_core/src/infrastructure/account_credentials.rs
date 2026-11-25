//! 零系统 Keychain 弹窗的本地账号凭据存储。
//!
//! 契约（#256 / #260）：
//! - 凭据按账号落盘到应用数据目录下的专用子目录，目录 `0700`、文件 `0600`；
//! - 写入采用「同目录临时文件 + 原子重命名」，进程崩溃不会留下半截 JSON；
//! - 不向系统 Keychain 写入任何主密钥，日常读写全程无弹窗；
//! - 同一模块同时承载 `web` 账号（Cookie Jar / UA / 扩展令牌）与未来 `acp` 账号
//!   （OAuth Token / API Key / `env_overrides`）的版本化信封。

use crate::backend::domain::{AccountCredentialSnapshot, ACCOUNT_CREDENTIAL_SCHEMA_VERSION};
use crate::backend::infrastructure::{InfraError, InfraResult};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};

/// 凭据文件在应用数据目录中的默认子目录名。
pub const ACCOUNT_CREDENTIALS_DIR_NAME: &str = "credentials";

#[cfg(unix)]
const DIRECTORY_MODE: u32 = 0o700;
#[cfg(unix)]
const FILE_MODE: u32 = 0o600;

#[derive(Debug, Clone)]
pub struct AccountCredentialStore {
    root: PathBuf,
}

impl AccountCredentialStore {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn path_for(&self, account_id: &str) -> InfraResult<PathBuf> {
        Ok(self
            .root
            .join(format!("{}.json", validate_account_id(account_id)?)))
    }

    pub fn exists(&self, account_id: &str) -> InfraResult<bool> {
        Ok(self.path_for(account_id)?.exists())
    }

    pub fn write(&self, account_id: &str, snapshot: &AccountCredentialSnapshot) -> InfraResult<()> {
        let target = self.path_for(account_id)?;
        let payload = serde_json::to_vec_pretty(snapshot)
            .map_err(|error| InfraError::Storage(format!("encode account credentials: {error}")))?;
        fs::create_dir_all(&self.root)?;
        restrict_directory(&self.root)?;

        let temp = self.root.join(format!(
            "{}.{}.tmp",
            validate_account_id(account_id)?,
            uuid::Uuid::new_v4()
        ));
        {
            let mut options = fs::OpenOptions::new();
            options.write(true).create_new(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                options.mode(FILE_MODE);
            }
            let mut file = options.open(&temp)?;
            file.write_all(&payload)?;
            file.sync_all()?;
        }
        // 同一目录内的 rename 在 POSIX 与 Windows 上都是原子的；目标已存在时整体替换，
        // 读取方要么看到旧快照，要么看到新快照，不会看到中间态。
        if let Err(error) = replace_file(&temp, &target) {
            let _ = fs::remove_file(&temp);
            return Err(error);
        }
        restrict_file(&target)?;
        Ok(())
    }

    pub fn read(&self, account_id: &str) -> InfraResult<Option<AccountCredentialSnapshot>> {
        let path = self.path_for(account_id)?;
        let bytes = match fs::read(&path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error.into()),
        };
        let snapshot: AccountCredentialSnapshot =
            serde_json::from_slice(&bytes).map_err(|error| {
                InfraError::Storage(format!(
                    "decode account credentials {}: {error}",
                    path.display()
                ))
            })?;
        if snapshot.version == 0 || snapshot.version > ACCOUNT_CREDENTIAL_SCHEMA_VERSION {
            return Err(InfraError::Validation(format!(
                "unsupported account credential snapshot version: {}",
                snapshot.version
            )));
        }
        Ok(Some(snapshot))
    }

    /// 删除凭据文件；文件不存在视为成功（解绑必须可重入）。
    pub fn delete(&self, account_id: &str) -> InfraResult<bool> {
        let path = self.path_for(account_id)?;
        match fs::remove_file(&path) {
            Ok(()) => Ok(true),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(error) => Err(error.into()),
        }
    }
}

fn validate_account_id(account_id: &str) -> InfraResult<&str> {
    let trimmed = account_id.trim();
    let valid = !trimmed.is_empty()
        && trimmed.len() <= 128
        && trimmed
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '-' || ch == '_');
    if !valid {
        return Err(InfraError::Validation(format!(
            "invalid account id for credential storage: {account_id}"
        )));
    }
    Ok(trimmed)
}

#[cfg(unix)]
fn restrict_directory(path: &Path) -> InfraResult<()> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(DIRECTORY_MODE))?;
    Ok(())
}

#[cfg(not(unix))]
fn restrict_directory(_path: &Path) -> InfraResult<()> {
    Ok(())
}

#[cfg(unix)]
fn restrict_file(path: &Path) -> InfraResult<()> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(FILE_MODE))?;
    Ok(())
}

#[cfg(not(unix))]
fn restrict_file(_path: &Path) -> InfraResult<()> {
    Ok(())
}

#[cfg(windows)]
fn replace_file(source: &Path, target: &Path) -> InfraResult<()> {
    // Windows 的 `rename` 不会覆盖已存在文件；凭据重写必须整体替换旧快照。
    if target.exists() {
        fs::remove_file(target)?;
    }
    fs::rename(source, target)?;
    Ok(())
}

#[cfg(not(windows))]
fn replace_file(source: &Path, target: &Path) -> InfraResult<()> {
    fs::rename(source, target)?;
    Ok(())
}

#[cfg(test)]
#[path = "account_credentials_tests.rs"]
mod tests;

use super::engine::BrowserEngine;
use super::error::BrowserReadError;
use super::profile::is_valid_profile_id;
use serde_json::Value;
use std::path::Path;

/// `Local State` 中单个 Profile 的元数据。
///
/// 这里刻意只搬运普通字段：`name` / 账号邮箱 / 头像资源标识。`info_cache` 里
/// 出现任何与凭据相关的键（例如 `os_crypt` 之外的加密材料）都不会被读取。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalStateProfile {
    pub profile_id: String,
    pub profile_name: String,
    pub account_email: Option<String>,
    pub avatar_hint: Option<String>,
}

/// 解析后的 Chromium `Local State` 元数据文件。
///
/// 枚举 Profile 只需要 [`LocalState::profiles`] 与 [`LocalState::last_used_profile`]；
/// `os_crypt` 密钥材料刻意保持私有，并且只在 [`LocalState::read_for_import`] 这条
/// 第二步路径上才会被装载——第一步的 [`LocalState::read_metadata`] 会直接丢弃它。
#[derive(Clone, Default, PartialEq, Eq)]
pub struct LocalState {
    pub last_used_profile: Option<String>,
    pub profiles: Vec<LocalStateProfile>,
    /// Windows 平台 `os_crypt.encrypted_key`：DPAPI 加密后的 Safe Storage 主密钥。
    os_crypt_encrypted_key: Option<String>,
}

impl std::fmt::Debug for LocalState {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("LocalState")
            .field("last_used_profile", &self.last_used_profile)
            .field("profiles", &self.profiles)
            // `os_crypt` 密文属于密钥材料，绝不出现在任何 Debug/日志输出中。
            .field(
                "os_crypt_encrypted_key",
                &self.os_crypt_encrypted_key.as_ref().map(|_| "[redacted]"),
            )
            .finish()
    }
}

impl LocalState {
    /// 第一步：只解析普通元数据，绝不把 `os_crypt` 密钥材料带进内存。
    pub fn read_metadata(path: &Path, engine: BrowserEngine) -> Result<Self, BrowserReadError> {
        Self::read_raw(path, engine).map(|state| Self {
            last_used_profile: state.last_used_profile,
            profiles: state.profiles,
            os_crypt_encrypted_key: None,
        })
    }

    /// 第二步：在用户已选定 Profile 之后读取，同时承载解密所需的 `os_crypt` 密钥材料。
    pub fn read_for_import(path: &Path, engine: BrowserEngine) -> Result<Self, BrowserReadError> {
        Self::read_raw(path, engine)
    }

    /// 仅元数据的解析入口（测试与 `read_metadata` 共用）。
    pub fn parse_metadata(raw: &str, engine: BrowserEngine) -> Result<Self, BrowserReadError> {
        Self::parse(raw, engine).map(|state| Self {
            last_used_profile: state.last_used_profile,
            profiles: state.profiles,
            os_crypt_encrypted_key: None,
        })
    }

    /// `os_crypt.encrypted_key` 访问器：密钥材料不对外暴露成可 `Debug` 的公开字段。
    pub fn encrypted_key(&self) -> Option<&str> {
        self.os_crypt_encrypted_key.as_deref()
    }

    fn read_raw(path: &Path, engine: BrowserEngine) -> Result<Self, BrowserReadError> {
        let raw = std::fs::read(path).map_err(|error| map_io_error(error, engine, path))?;
        let text = String::from_utf8(raw).map_err(|_| BrowserReadError::LocalStateInvalid {
            engine,
            reason: "metadata file is not valid UTF-8".to_string(),
        })?;
        Self::parse(&text, engine)
    }

    /// 完整解析（含 `os_crypt` 密钥材料）。仅供第二步与测试使用；
    /// 第一步请走 [`LocalState::parse_metadata`]。
    pub fn parse(raw: &str, engine: BrowserEngine) -> Result<Self, BrowserReadError> {
        let document: Value =
            serde_json::from_str(raw).map_err(|error| BrowserReadError::LocalStateInvalid {
                engine,
                reason: format!(
                    "metadata file is not valid JSON (line {} column {})",
                    error.line(),
                    error.column()
                ),
            })?;

        let profile_section =
            document
                .get("profile")
                .ok_or_else(|| BrowserReadError::LocalStateInvalid {
                    engine,
                    reason: "profile section is missing".to_string(),
                })?;

        let info_cache = profile_section
            .get("info_cache")
            .and_then(Value::as_object)
            .ok_or_else(|| BrowserReadError::LocalStateInvalid {
                engine,
                reason: "profile.info_cache section is missing".to_string(),
            })?;

        let mut profiles = Vec::with_capacity(info_cache.len());
        for (profile_id, entry) in info_cache {
            if !is_valid_profile_id(profile_id) {
                continue;
            }
            profiles.push(parse_profile_entry(profile_id, entry));
        }

        let last_used_profile = profile_section
            .get("last_used")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| is_valid_profile_id(value))
            .map(str::to_string);

        let os_crypt_encrypted_key = document
            .get("os_crypt")
            .and_then(|section| section.get("encrypted_key"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string);

        Ok(Self {
            last_used_profile,
            profiles,
            os_crypt_encrypted_key,
        })
    }

    pub fn profile(&self, profile_id: &str) -> Option<&LocalStateProfile> {
        self.profiles
            .iter()
            .find(|profile| profile.profile_id == profile_id)
    }
}

fn parse_profile_entry(profile_id: &str, entry: &Value) -> LocalStateProfile {
    let profile_name = entry
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or(profile_id)
        .to_string();

    let account_email = account_email(entry);
    let avatar_hint = entry
        .get("avatar_icon")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string);

    LocalStateProfile {
        profile_id: profile_id.to_string(),
        profile_name,
        account_email,
        avatar_hint,
    }
}

/// 邮箱优先取 `account_info[].email`，其次接受 `user_name` / `gaia_name` 中形似邮箱的值。
fn account_email(entry: &Value) -> Option<String> {
    if let Some(email) = entry
        .get("account_info")
        .and_then(Value::as_array)
        .and_then(|accounts| accounts.first())
        .and_then(|account| account.get("email"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| looks_like_email(value))
    {
        return Some(email.to_string());
    }

    ["user_name", "gaia_name"]
        .iter()
        .filter_map(|key| entry.get(*key).and_then(Value::as_str))
        .map(str::trim)
        .find(|value| looks_like_email(value))
        .map(str::to_string)
}

fn looks_like_email(value: &str) -> bool {
    let mut parts = value.split('@');
    let (Some(local), Some(domain), None) = (parts.next(), parts.next(), parts.next()) else {
        return false;
    };
    !local.is_empty() && domain.contains('.') && !domain.starts_with('.') && !domain.ends_with('.')
}

fn map_io_error(error: std::io::Error, engine: BrowserEngine, path: &Path) -> BrowserReadError {
    match error.kind() {
        std::io::ErrorKind::PermissionDenied => BrowserReadError::PermissionDenied,
        std::io::ErrorKind::NotFound => BrowserReadError::LocalStateUnreadable {
            engine,
            reason: format!("{} is missing", file_label(path)),
        },
        _ => BrowserReadError::LocalStateUnreadable {
            engine,
            reason: format!("{} could not be read ({})", file_label(path), error.kind()),
        },
    }
}

fn file_label(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_else(|| "metadata file".to_string())
}

#[cfg(test)]
#[path = "local_state_tests.rs"]
mod tests;

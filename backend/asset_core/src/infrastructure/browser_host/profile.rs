use std::path::{Path, PathBuf};

use crate::backend::infrastructure::browser_host::BrowserHostError;

/// 单账号 Profile 的磁盘缓存上限（256 MiB），防止无头实例长期运行撑爆磁盘。
pub const DEFAULT_DISK_CACHE_LIMIT_BYTES: u64 = 256 * 1024 * 1024;

const MAX_ACCOUNT_SEGMENT_LEN: usize = 128;

/// 账号级隔离 Profile 目录布局：`<root>/<account_id>`。
///
/// root 由调用方注入（生产为 `~/.assetiweave/web-profiles`），本模块不读全局配置，
/// 以便测试直接指向临时目录。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrowserProfileLayout {
    root: PathBuf,
}

impl BrowserProfileLayout {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// 只计算路径，不做 I/O。
    pub fn account_dir(&self, account_id: &str) -> Result<PathBuf, BrowserHostError> {
        Ok(self.root.join(sanitize_account_segment(account_id)?))
    }

    /// 计算并创建账号隔离目录。
    pub fn ensure_account_dir(&self, account_id: &str) -> Result<PathBuf, BrowserHostError> {
        let dir = self.account_dir(account_id)?;
        std::fs::create_dir_all(&dir).map_err(|error| {
            BrowserHostError::profile_unavailable(format!(
                "无法创建账号隔离 Profile 目录 {}: {error}",
                dir.display()
            ))
        })?;
        Ok(dir)
    }
}

/// 把账号 ID 收敛为单层安全路径段：拒绝空值、路径分隔符、`.`/`..` 与控制字符。
///
/// 账号 ID 由应用生成（UUID），这里采用拒绝而非静默替换，避免两个账号被折叠到同一
/// Profile 目录而串号。
pub fn sanitize_account_segment(account_id: &str) -> Result<String, BrowserHostError> {
    let trimmed = account_id.trim();
    if trimmed.is_empty() {
        return Err(BrowserHostError::profile_unavailable(
            "账号 ID 为空，无法分配隔离 Profile 目录",
        ));
    }
    if trimmed.len() > MAX_ACCOUNT_SEGMENT_LEN {
        return Err(BrowserHostError::profile_unavailable(format!(
            "账号 ID 长度 {} 超过 {MAX_ACCOUNT_SEGMENT_LEN} 个字节，无法作为 Profile 目录名",
            trimmed.len()
        )));
    }
    if trimmed == "." || trimmed == ".." {
        return Err(BrowserHostError::profile_unavailable(format!(
            "账号 ID {trimmed:?} 是保留路径段，无法作为 Profile 目录名"
        )));
    }
    if !trimmed
        .chars()
        .all(|character| character.is_ascii_alphanumeric() || matches!(character, '-' | '_' | '.'))
    {
        return Err(BrowserHostError::profile_unavailable(format!(
            "账号 ID {trimmed:?} 含非法字符，仅允许 ASCII 字母、数字、'-'、'_' 与 '.'"
        )));
    }
    Ok(trimmed.to_string())
}

#[cfg(test)]
#[path = "profile_tests.rs"]
mod tests;

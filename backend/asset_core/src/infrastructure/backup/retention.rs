//! 应用自产备份的自动留存策略。
//!
//! # 边界（红线）
//!
//! 只有本应用自己产出的 `assetiweave-app-*.db` 会被自动淘汰。任何其它文件
//! （用户手工复制出来的 `app.db.bak_*`、导出到同一目录的临时文件、笔记等）
//! **永不删除**，仅在报告里以只读方式提示，交给用户自行决定。
//!
//! 淘汰永远保留最新一份——即使它单份就超过容量上限，也不会把托管备份删空。

use std::{
    fs,
    path::{Path, PathBuf},
    time::SystemTime,
};

use serde::Serialize;

use crate::backend::infrastructure::{InfraError, InfraResult};

/// 托管备份文件名前缀。
pub const MANAGED_BACKUP_PREFIX: &str = "assetiweave-app-";
/// 托管备份文件名后缀。
pub const MANAGED_BACKUP_SUFFIX: &str = ".db";
/// 快照写入过程中的临时文件后缀：既不是托管备份，也不算外部副本。
const BACKUP_TEMPORARY_SUFFIX: &str = ".db.tmp";
/// 默认保留的托管备份份数。
pub const DEFAULT_MAX_MANAGED_FILES: usize = 10;
/// 默认保留的托管备份总容量（5 GiB）。
pub const DEFAULT_MAX_MANAGED_BYTES: i64 = 5 * 1024 * 1024 * 1024;
/// 报告里最多列出的外部副本示例数。
const MAX_UNMANAGED_EXAMPLES: usize = 5;

/// 留存上限。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BackupRetentionPolicy {
    /// 最多保留的托管备份份数（至少 1，最新一份永远保留）。
    pub max_managed_files: usize,
    /// 托管备份的总容量上限；单份超限时仍保留最新一份。
    pub max_managed_bytes: i64,
}

impl Default for BackupRetentionPolicy {
    fn default() -> Self {
        Self {
            max_managed_files: DEFAULT_MAX_MANAGED_FILES,
            max_managed_bytes: DEFAULT_MAX_MANAGED_BYTES,
        }
    }
}

/// 一次留存清理的结果。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct BackupRetentionReport {
    /// 被淘汰的托管备份路径（由旧到新）。
    pub removed_files: Vec<String>,
    /// 被淘汰的字节数。
    pub removed_bytes: i64,
    /// 清理后保留的托管备份份数。
    pub kept_files: usize,
    /// 清理后保留的托管备份字节数。
    pub kept_bytes: i64,
    /// 目录内非托管文件数（永不删除）。
    pub unmanaged_files: usize,
    /// 目录内非托管文件字节数。
    pub unmanaged_bytes: i64,
    /// 非托管文件路径示例，供界面只读提示。
    pub unmanaged_examples: Vec<String>,
}

impl BackupRetentionReport {
    /// 是否淘汰了任何托管备份。
    pub fn removed_anything(&self) -> bool {
        !self.removed_files.is_empty()
    }
}

/// 对单个备份目录执行一次留存清理。
///
/// 目录不存在或不可读时返回零计数的报告而不是报错：留存是备份完成后的
/// best-effort 收尾，不能反过来让备份失败。
pub fn apply_backup_retention(
    directory: &Path,
    policy: &BackupRetentionPolicy,
) -> InfraResult<BackupRetentionReport> {
    let mut report = BackupRetentionReport::default();
    let entries = match fs::read_dir(directory) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(report),
        Err(error) => return Err(InfraError::external(error)),
    };

    let mut managed = Vec::new();
    for entry in entries.filter_map(Result::ok) {
        let name = entry.file_name().to_string_lossy().to_string();
        let is_file = entry.file_type().is_ok_and(|kind| kind.is_file());
        if !is_file {
            continue;
        }
        if name.ends_with(BACKUP_TEMPORARY_SUFFIX) {
            continue;
        }
        if !(name.starts_with(MANAGED_BACKUP_PREFIX) && name.ends_with(MANAGED_BACKUP_SUFFIX)) {
            report.unmanaged_files += 1;
            report.unmanaged_bytes = report
                .unmanaged_bytes
                .saturating_add(entry.metadata().map(|meta| meta.len()).unwrap_or(0) as i64);
            if report.unmanaged_examples.len() < MAX_UNMANAGED_EXAMPLES {
                report
                    .unmanaged_examples
                    .push(entry.path().to_string_lossy().to_string());
            }
            continue;
        }
        let bytes = entry.metadata().map(|meta| meta.len()).unwrap_or(0) as i64;
        let modified = entry
            .metadata()
            .and_then(|meta| meta.modified())
            .unwrap_or(SystemTime::UNIX_EPOCH);
        managed.push(ManagedBackup {
            name,
            path: entry.path(),
            bytes,
            modified,
        });
    }

    // 新 → 旧；同一时间戳按文件名（含毫秒时间戳）兜底排序，保证确定性。
    managed.sort_by(|left, right| {
        right
            .modified
            .cmp(&left.modified)
            .then_with(|| right.name.cmp(&left.name))
    });

    let mut kept_files = 0_usize;
    let mut kept_bytes = 0_i64;
    let mut evicted = Vec::new();
    for (index, backup) in managed.into_iter().enumerate() {
        let within_count = kept_files < policy.max_managed_files.max(1);
        // 第一份无条件保留：单份超限也不能删空目录。
        let within_bytes = index == 0
            || kept_bytes.saturating_add(backup.bytes) <= policy.max_managed_bytes.max(0);
        if within_count && within_bytes {
            kept_files += 1;
            kept_bytes = kept_bytes.saturating_add(backup.bytes);
            continue;
        }
        evicted.push(backup);
    }

    // 从最旧的开始删，删失败就停下并保留已完成的统计口径。
    for backup in evicted.into_iter().rev() {
        match fs::remove_file(&backup.path) {
            Ok(()) => {
                report
                    .removed_files
                    .push(backup.path.to_string_lossy().to_string());
                report.removed_bytes = report.removed_bytes.saturating_add(backup.bytes);
            }
            Err(error) => {
                tracing::warn!(
                    error = %error,
                    path = %backup.path.display(),
                    "failed to evict a managed database backup"
                );
                kept_files += 1;
                kept_bytes = kept_bytes.saturating_add(backup.bytes);
            }
        }
    }

    report.kept_files = kept_files;
    report.kept_bytes = kept_bytes;
    Ok(report)
}

struct ManagedBackup {
    name: String,
    path: PathBuf,
    bytes: i64,
    modified: SystemTime,
}

#[cfg(test)]
#[path = "retention_tests.rs"]
mod tests;

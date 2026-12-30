use crate::contracts::database_space::{DatabaseSpaceReclaimReport, DatabaseSpaceVacuumMode};
use crate::contracts::{InfraError, InfraResult};
use crate::host::path_utils::{default_database_backup_root, expand_path};
use chrono::Utc;
use serde::Serialize;
use serde_json::Value;
use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
};
use uuid::Uuid;

use super::retention::{apply_backup_retention, BackupRetentionPolicy, BackupRetentionReport};
use super::snapshot::{
    reclaim_snapshot_space, snapshot_sqlite_database, verify_sqlite_snapshot, SnapshotPolicy,
};

const DATA_BACKUP_SETTINGS_KEY: &str = "dataBackup";
const CUSTOM_DIRECTORY_KEY: &str = "customDirectory";

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DatabaseBackupReport {
    pub database_path: String,
    pub targets: Vec<DatabaseBackupTarget>,
    pub errors: Vec<DatabaseBackupError>,
    /// 任一目标降级为未紧实的原始文件复制时为 `true`。
    pub degraded: bool,
    /// 备份成功后的 best-effort 空间回收摘要；未执行或失败时为 `None`。
    pub space_reclaim: Option<SpaceReclaimSummary>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DatabaseBackupTarget {
    pub directory: String,
    pub backup_path: String,
    /// `VACUUM INTO` 成功为 `true`；`checkpoint_and_copy` 兜底为 `false`。
    pub compacted: bool,
    /// 兜底时记录原始 `VACUUM INTO` 错误（含错误类别）。
    pub degraded_reason: Option<String>,
    /// 该目录本次的托管备份留存结果（外部副本只统计、不删除）。
    pub retention: BackupRetentionReport,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DatabaseBackupError {
    pub directory: String,
    pub message: String,
}

/// 备份后空间回收摘要，投影自 [`DatabaseSpaceReclaimReport`] 的诊断口径。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SpaceReclaimSummary {
    pub vacuum_mode: DatabaseSpaceVacuumMode,
    pub pages_before: i64,
    pub pages_after: i64,
    pub freelist_before: i64,
    pub freelist_after: i64,
    pub bytes_before: i64,
    pub bytes_after: i64,
    pub degraded: bool,
    pub degraded_reason: Option<String>,
    pub duration_ms: u64,
}

impl From<&DatabaseSpaceReclaimReport> for SpaceReclaimSummary {
    fn from(report: &DatabaseSpaceReclaimReport) -> Self {
        Self {
            vacuum_mode: report.vacuum_mode,
            pages_before: report.pages_before,
            pages_after: report.pages_after,
            freelist_before: report.freelist_before,
            freelist_after: report.freelist_after,
            bytes_before: report.bytes_before,
            bytes_after: report.bytes_after,
            degraded: report.degraded,
            degraded_reason: report.degraded_reason.clone(),
            duration_ms: report.duration_ms,
        }
    }
}

pub fn backup_database_from_settings_value(
    db_path: &Path,
    settings: &Value,
) -> InfraResult<DatabaseBackupReport> {
    let default_root = default_database_backup_root()?;
    let directories = configured_backup_directories(default_root, settings)?;
    backup_database_to_directories(db_path, &directories)
}

pub fn configured_backup_directories(
    default_root: PathBuf,
    settings: &Value,
) -> InfraResult<Vec<PathBuf>> {
    let mut seen = BTreeSet::new();
    let mut directories = Vec::new();
    push_unique_path(&mut directories, &mut seen, default_root);

    if let Some(custom_directory) = custom_backup_directory(settings) {
        push_unique_path(&mut directories, &mut seen, expand_path(custom_directory)?);
    }

    Ok(directories)
}

pub fn backup_database_to_directories(
    db_path: &Path,
    directories: &[PathBuf],
) -> InfraResult<DatabaseBackupReport> {
    backup_database_to_directories_with_policy(db_path, directories, &SnapshotPolicy::default())
}

fn backup_database_to_directories_with_policy(
    db_path: &Path,
    directories: &[PathBuf],
    policy: &SnapshotPolicy,
) -> InfraResult<DatabaseBackupReport> {
    if !db_path.is_file() {
        return Err(InfraError::NotFound(format!(
            "database file does not exist: {}",
            db_path.display()
        )));
    }

    let file_name = backup_file_name();
    let mut targets = Vec::new();
    let mut errors = Vec::new();

    for directory in directories {
        match backup_database_to_directory(db_path, directory, &file_name, policy) {
            Ok(target) => targets.push(target),
            Err(message) => errors.push(DatabaseBackupError {
                directory: directory.to_string_lossy().to_string(),
                message: message.to_string(),
            }),
        }
    }

    if targets.is_empty() {
        return Err(InfraError::External(if errors.is_empty() {
            "no database backup target directories configured".to_string()
        } else {
            errors
                .iter()
                .map(|error| format!("{}: {}", error.directory, error.message))
                .collect::<Vec<_>>()
                .join("; ")
        }));
    }

    let degraded = targets.iter().any(|target| !target.compacted);
    // 快照已安全落盘，随后的空间回收是 best-effort：失败只告警，不影响备份结果。
    let space_reclaim = reclaim_snapshot_space(db_path);

    Ok(DatabaseBackupReport {
        database_path: db_path.to_string_lossy().to_string(),
        targets,
        errors,
        degraded,
        space_reclaim,
    })
}

fn backup_database_to_directory(
    db_path: &Path,
    directory: &Path,
    file_name: &str,
    policy: &SnapshotPolicy,
) -> InfraResult<DatabaseBackupTarget> {
    ensure_backup_directory(directory)?;
    let target_path = directory.join(file_name);
    let outcome = snapshot_sqlite_database(db_path, &target_path, policy)?;
    if let Err(error) = verify_sqlite_snapshot(&target_path) {
        fs::remove_file(&target_path).ok();
        return Err(error);
    }
    let retention = enforce_backup_retention(directory);
    Ok(DatabaseBackupTarget {
        directory: directory.to_string_lossy().to_string(),
        backup_path: target_path.to_string_lossy().to_string(),
        compacted: outcome.compacted,
        degraded_reason: outcome.degraded_reason,
        retention,
    })
}

/// 备份落盘后在该目录执行一次留存清理。
///
/// 留存是备份完成后的收尾动作：任何失败都只告警，绝不让已经成功落盘的备份
/// 变成失败；失败时返回空报告，界面据此认为"本次未做淘汰"。
fn enforce_backup_retention(directory: &Path) -> BackupRetentionReport {
    match apply_backup_retention(directory, &BackupRetentionPolicy::default()) {
        Ok(report) => {
            if report.removed_anything() {
                tracing::info!(
                    directory = %directory.display(),
                    removed_files = report.removed_files.len(),
                    removed_bytes = report.removed_bytes,
                    kept_files = report.kept_files,
                    "managed database backups trimmed by retention policy"
                );
            }
            report
        }
        Err(error) => {
            tracing::warn!(
                error = %error,
                directory = %directory.display(),
                "database backup retention failed; existing managed backups were left untouched"
            );
            BackupRetentionReport::default()
        }
    }
}

fn ensure_backup_directory(directory: &Path) -> InfraResult<()> {
    if directory.exists() && !directory.is_dir() {
        return Err(InfraError::Conflict(format!(
            "database backup target is not a directory: {}",
            directory.display()
        )));
    }
    fs::create_dir_all(directory).map_err(InfraError::external)?;
    Ok(())
}

fn backup_file_name() -> String {
    let timestamp = Utc::now().format("%Y%m%d-%H%M%S-%3f");
    let suffix = Uuid::new_v4().to_string();
    format!("assetiweave-app-{timestamp}-{}.db", &suffix[..8])
}

fn custom_backup_directory(settings: &Value) -> Option<&str> {
    settings
        .get(DATA_BACKUP_SETTINGS_KEY)?
        .get(CUSTOM_DIRECTORY_KEY)?
        .as_str()
        .map(str::trim)
        .filter(|path| !path.is_empty())
}

fn push_unique_path(paths: &mut Vec<PathBuf>, seen: &mut BTreeSet<String>, path: PathBuf) {
    let key = path.to_string_lossy().to_string();
    if seen.insert(key) {
        paths.push(path);
    }
}

#[cfg(test)]
#[path = "runner_tests.rs"]
mod tests;

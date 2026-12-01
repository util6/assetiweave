//! 轻量档文件树 Diff（#322）。
//!
//! 只做「文件级」比对：相对路径 + 字节数 + 摘要，不做行级 diff，也不引入新依赖。
//! 两侧清单都由 [`crate::backend::infrastructure::conversations::package_manifest`]
//! 的同一套遍历与忽略规则产出，因此 Diff 为空 ⟺ 整包指纹一致。

use crate::backend::application::prelude::*;
use crate::backend::infrastructure::conversations::{PackageFileManifest, COMMON_RUNTIME_FILES};

/// 摘要每个分类最多展示的条目数，超出部分只给计数。
pub const PACKAGE_FILE_DIFF_SUMMARY_LIMIT: usize = 10;

/// 单个文件的变更描述。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PackageFileChange {
    /// 包内相对路径（`/` 分隔）。
    pub path: String,
    /// 变更后的字节数；删除项为 `None`。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bytes: Option<u64>,
    /// 变更前的字节数；新增项为 `None`。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub previous_bytes: Option<u64>,
    /// 字节差值（新增为正、删除为负）。
    pub delta_bytes: i64,
    /// 变更后的内容摘要（删除项为变更前摘要）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
    /// 该文件是否来自宿主下发的 `common/` 公共脚本覆盖。
    #[serde(skip_serializing_if = "is_false")]
    pub via_common: bool,
}

/// 结构化文件树差异。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PackageFileDiff {
    pub added: Vec<PackageFileChange>,
    pub modified: Vec<PackageFileChange>,
    pub removed: Vec<PackageFileChange>,
    pub added_count: usize,
    pub modified_count: usize,
    pub removed_count: usize,
    /// 两侧清单完全一致。
    pub identical: bool,
    /// 摘要是否因超过 [`PACKAGE_FILE_DIFF_SUMMARY_LIMIT`] 而截断。
    pub truncated: bool,
    /// 被截断、仅在计数中体现的条目总数。
    pub overflow_count: usize,
    pub summary_limit: usize,
}

fn is_false(value: &bool) -> bool {
    !*value
}

impl PackageFileDiff {
    pub fn is_empty(&self) -> bool {
        self.added_count == 0 && self.modified_count == 0 && self.removed_count == 0
    }

    pub fn change_count(&self) -> usize {
        self.added_count + self.modified_count + self.removed_count
    }

    /// 单行式变更摘要，用于错误消息正文。
    ///
    /// 每个分类最多展示 [`PACKAGE_FILE_DIFF_SUMMARY_LIMIT`] 条，其余折叠为计数。
    pub fn summary_lines(&self) -> String {
        let mut lines = Vec::new();
        for change in self.added.iter().take(self.summary_limit()) {
            lines.push(format!(
                "+ {} ({})",
                change.path,
                format_bytes(change.bytes.unwrap_or_default())
            ));
        }
        for change in self.modified.iter().take(self.summary_limit()) {
            lines.push(format!(
                "~ {} ({}{})",
                change.path,
                format_byte_delta(change.previous_bytes, change.bytes),
                if change.via_common { ", common" } else { "" }
            ));
        }
        for change in self.removed.iter().take(self.summary_limit()) {
            lines.push(format!(
                "- {} (was {})",
                change.path,
                format_bytes(change.previous_bytes.unwrap_or_default())
            ));
        }
        if self.overflow_count > 0 {
            lines.push(format!("... {} more changed files", self.overflow_count));
        }
        lines.join("; ")
    }

    fn summary_limit(&self) -> usize {
        self.summary_limit
    }
}

fn format_bytes(bytes: u64) -> String {
    format!("{bytes} B")
}

fn format_byte_delta(previous: Option<u64>, next: Option<u64>) -> String {
    match (previous, next) {
        (Some(previous), Some(next)) => {
            let delta = next as i64 - previous as i64;
            let sign = if delta >= 0 { "+" } else { "" };
            format!("{previous} B -> {next} B, {sign}{delta} B")
        }
        (None, Some(next)) => format!("0 B -> {next} B, +{next} B"),
        (Some(previous), None) => format!("{previous} B -> 0 B, -{previous} B"),
        (None, None) => "0 B".to_string(),
    }
}

fn is_common_runtime_file(path: &str) -> bool {
    COMMON_RUNTIME_FILES.contains(&path)
}

/// 比对两份确定性清单。
pub fn diff_package_manifests(
    previous: &PackageFileManifest,
    next: &PackageFileManifest,
) -> PackageFileDiff {
    let mut added = Vec::new();
    let mut modified = Vec::new();
    let mut removed = Vec::new();
    for (path, entry) in next {
        match previous.get(path) {
            None => added.push(PackageFileChange {
                path: path.clone(),
                bytes: Some(entry.bytes),
                previous_bytes: None,
                delta_bytes: entry.bytes as i64,
                sha256: Some(entry.sha256.clone()),
                via_common: is_common_runtime_file(path),
            }),
            Some(previous_entry) if previous_entry != entry => modified.push(PackageFileChange {
                path: path.clone(),
                bytes: Some(entry.bytes),
                previous_bytes: Some(previous_entry.bytes),
                delta_bytes: entry.bytes as i64 - previous_entry.bytes as i64,
                sha256: Some(entry.sha256.clone()),
                via_common: is_common_runtime_file(path),
            }),
            Some(_) => {}
        }
    }
    for (path, entry) in previous {
        if next.contains_key(path) {
            continue;
        }
        removed.push(PackageFileChange {
            path: path.clone(),
            bytes: None,
            previous_bytes: Some(entry.bytes),
            delta_bytes: -(entry.bytes as i64),
            sha256: Some(entry.sha256.clone()),
            via_common: is_common_runtime_file(path),
        });
    }

    let summary_limit = PACKAGE_FILE_DIFF_SUMMARY_LIMIT;
    let added_count = added.len();
    let modified_count = modified.len();
    let removed_count = removed.len();
    let overflow_count = added_count.saturating_sub(summary_limit)
        + modified_count.saturating_sub(summary_limit)
        + removed_count.saturating_sub(summary_limit);
    added.truncate(summary_limit);
    modified.truncate(summary_limit);
    removed.truncate(summary_limit);

    PackageFileDiff {
        added,
        modified,
        removed,
        added_count,
        modified_count,
        removed_count,
        identical: added_count == 0 && modified_count == 0 && removed_count == 0,
        truncated: overflow_count > 0,
        overflow_count,
        summary_limit,
    }
}

/// 比对两个目录的清单；旧目录缺失时按空清单处理（全部记为新增）。
pub fn diff_package_dirs(
    previous_dir: Option<&Path>,
    next_dir: &Path,
) -> AppResult<PackageFileDiff> {
    let previous = match previous_dir {
        Some(dir) if dir.is_dir() => {
            crate::backend::infrastructure::conversations::snapshot_conversation_adapter_package(
                dir,
            )
            .map_err(AppError::external)?
            .manifest
        }
        _ => PackageFileManifest::new(),
    };
    let next =
        crate::backend::infrastructure::conversations::snapshot_conversation_adapter_package(
            next_dir,
        )
        .map_err(AppError::external)?
        .manifest;
    Ok(diff_package_manifests(&previous, &next))
}

#[cfg(test)]
#[path = "diff_tests.rs"]
mod tests;

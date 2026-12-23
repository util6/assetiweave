//! 对话适配器包的唯一文件清单收集器（#322）。
//!
//! 整包内容指纹与「文件树差异」必须建立在**同一份遍历、同一套忽略规则**之上，
//! 否则「哈希没变」和「文件没变」会在边界情况下分叉：忽略规则漂移、软链接放行、
//! 排序不稳定都会让差异报告与实际信任门禁互相打脸。
//!
//! 因此这里只保留一处 `WalkDir` 遍历，产出确定性的
//! `相对路径 -> (Sha256, 字节数)` 清单；整包哈希直接从该清单派生。

use asset_core::contracts::{InfraError, InfraResult};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::fs;
use std::path::Path;

use std::collections::BTreeMap;
use walkdir::WalkDir;

/// 包清单文件名。与 [`super::package`] 采用同一约定。
pub const PACKAGE_MANIFEST_FILE_NAME: &str = "conversation-adapter-package.json";

/// 在各平台回收站/文件系统中常见、但与包内容无关的噪音文件。
pub const IGNORED_PACKAGE_FILE_NAMES: &[&str] = &[".DS_Store", "Thumbs.db", "desktop.ini"];

/// 清单中的单个文件条目。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PackageFileEntry {
    pub sha256: String,
    pub bytes: u64,
}

/// 确定性文件清单：相对路径（`/` 分隔）到文件指纹。
pub type PackageFileManifest = BTreeMap<String, PackageFileEntry>;

/// 一次遍历得到的清单与整包指纹。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackageSnapshot {
    pub manifest: PackageFileManifest,
    pub content_hash: String,
}

impl PackageSnapshot {
    #[allow(dead_code)]
    pub fn file_count(&self) -> usize {
        self.manifest.len()
    }

    #[allow(dead_code)]
    pub fn total_bytes(&self) -> u64 {
        self.manifest.values().map(|entry| entry.bytes).sum()
    }
}

/// 收集包的确定性文件清单与整包 SHA-256。
///
/// 拒绝软链接、忽略 [`IGNORED_PACKAGE_FILE_NAMES`]，并按相对路径排序后
/// 逐一喂入 `路径 \0 内容 \0`，因此同一份内容永远得到同一个指纹。
pub fn snapshot_conversation_adapter_package(root: &Path) -> InfraResult<PackageSnapshot> {
    if !root.is_dir() {
        return Err(InfraError::external(format!(
            "conversation adapter package root is not a directory: {}",
            root.display()
        )));
    }
    let mut relative_paths = Vec::new();
    for entry in WalkDir::new(root).follow_links(false) {
        let entry = entry.map_err(InfraError::external)?;
        let path = entry.path();
        if path == root {
            continue;
        }
        let metadata = fs::symlink_metadata(path).map_err(InfraError::external)?;
        if metadata.file_type().is_symlink() {
            return Err(InfraError::external(format!(
                "conversation adapter package must not contain symlinks: {}",
                path.display()
            )));
        }
        if metadata.is_file() && !is_ignored_package_file(path) {
            relative_paths.push(path.to_path_buf());
        }
    }
    relative_paths.sort_by_cached_key(|path| relative_package_path_text(root, path));

    let mut hasher = Sha256::new();
    let mut manifest = PackageFileManifest::new();
    for path in relative_paths {
        let relative = relative_package_path_text(root, &path);
        let bytes = fs::read(&path).map_err(InfraError::external)?;
        manifest.insert(
            relative.clone(),
            PackageFileEntry {
                sha256: hex_digest(&bytes),
                bytes: bytes.len() as u64,
            },
        );
        hasher.update(relative.as_bytes());
        hasher.update(b"\0");
        hasher.update(&bytes);
        hasher.update(b"\0");
    }
    Ok(PackageSnapshot {
        manifest,
        content_hash: format!("{:x}", hasher.finalize()),
    })
}

pub fn is_ignored_package_file(path: &Path) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| IGNORED_PACKAGE_FILE_NAMES.contains(&name))
}

/// 相对路径的规范化文本：统一 `/` 分隔，作为清单键与哈希输入。
pub fn relative_package_path_text(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .components()
        .map(|component| component.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/")
}

fn hex_digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

#[cfg(test)]
#[path = "package_manifest_tests.rs"]
mod tests;

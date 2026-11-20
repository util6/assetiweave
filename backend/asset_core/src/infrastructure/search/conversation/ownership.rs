//! 索引归属元数据（`owner.json`）。
//!
//! 会话搜索索引以「数据库路径 SHA-256 前缀」划分哈希根目录。数据库迁移到新路径后，
//! 旧哈希目录会永远留在磁盘上且无人回收——本模块负责在这些目录里写一份轻量归属标记，
//! 让巡检可以区分「目标库仍存在的合法索引」与「已漂移的孤儿索引」。
//!
//! 标记是**可选的辅助信息**：缺失或损坏只意味着该目录需要更长静默期才会被回收，
//! 绝不代表该目录失效，也绝不会导致当前库的索引被删除。

use std::{
    fs,
    path::{Path, PathBuf},
};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::backend::infrastructure::error::{InfraError, InfraResult};

/// 归属标记文件名。
pub const INDEX_OWNER_MARKER_FILE: &str = "owner.json";
/// 归属标记的 schema 版本；不认识的版本一律按「无标记」处理。
pub const INDEX_OWNER_SCHEMA_VERSION: u32 = 1;

/// 单个哈希索引根目录的归属记录。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IndexOwnerMarker {
    pub schema_version: u32,
    /// 规范化后的数据库绝对路径。
    pub database_path: String,
    /// 最近一次使用该索引目录的时间（RFC3339）。
    pub last_used_at: String,
}

impl IndexOwnerMarker {
    /// 版本是否被当前实现认识。
    pub fn is_supported(&self) -> bool {
        self.schema_version == INDEX_OWNER_SCHEMA_VERSION
    }

    /// 标记指向的数据库路径。
    pub fn database_path(&self) -> PathBuf {
        PathBuf::from(&self.database_path)
    }

    /// 归属的目标库文件是否已不存在。
    ///
    /// 只有「明确记录了归属、且目标库确实消失」才允许判定为漂移孤儿。
    /// 空路径（损坏标记）一律不判孤儿，交给静默期兜底。
    pub fn is_orphaned(&self) -> bool {
        if self.database_path.trim().is_empty() {
            return false;
        }
        !self.database_path().is_file()
    }
}

/// 把数据库路径规范化为稳定字符串。
///
/// 优先解析符号链接（`canonicalize`），目标尚不存在时退回绝对路径，
/// 保证同一库文件在迁移前后的标记尽量可比。
pub fn normalized_database_path(db_path: &Path) -> String {
    fs::canonicalize(db_path)
        .or_else(|_| std::path::absolute(db_path))
        .unwrap_or_else(|_| db_path.to_path_buf())
        .to_string_lossy()
        .to_string()
}

/// 在哈希索引根目录写入（或刷新）归属标记。
///
/// 先写临时文件再 `rename`，避免其它读者读到半截 JSON。
pub fn write_index_owner_marker(
    index_owner_dir: &Path,
    db_path: &Path,
    now: DateTime<Utc>,
) -> InfraResult<()> {
    let marker = IndexOwnerMarker {
        schema_version: INDEX_OWNER_SCHEMA_VERSION,
        database_path: normalized_database_path(db_path),
        last_used_at: now.to_rfc3339(),
    };
    let payload = serde_json::to_vec_pretty(&marker).map_err(InfraError::external)?;
    fs::create_dir_all(index_owner_dir)?;
    let target = index_owner_dir.join(INDEX_OWNER_MARKER_FILE);
    let temporary = index_owner_dir.join(format!("{INDEX_OWNER_MARKER_FILE}.tmp"));
    fs::write(&temporary, payload)?;
    fs::rename(&temporary, &target)?;
    Ok(())
}

/// 读取归属标记；缺失、损坏或版本不认识统一返回 `None`。
pub fn read_index_owner_marker(index_owner_dir: &Path) -> Option<IndexOwnerMarker> {
    let raw = fs::read(index_owner_dir.join(INDEX_OWNER_MARKER_FILE)).ok()?;
    let marker: IndexOwnerMarker = serde_json::from_slice(&raw).ok()?;
    marker.is_supported().then_some(marker)
}

#[cfg(test)]
#[path = "ownership_tests.rs"]
mod tests;

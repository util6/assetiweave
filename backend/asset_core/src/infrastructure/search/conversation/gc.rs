//! 会话搜索索引的磁盘垃圾回收（GC）。
//!
//! 两条独立契约，都以「文件系统现状」为唯一判据，best-effort 且可重入：
//!
//! 1. [`cleanup_old_generations`]：同一索引根目录内的代际收敛。保留活跃代与上一代，
//!    其余（含中断重建遗留的 `generation-*.tmp`）回收；`.tmp` 额外受最小安全宽限期
//!    [`ORPHAN_TMP_TTL`] 保护，避免误删另一进程正在写入的重建临时代。
//! 2. [`reclaim_orphan_index_roots`]：数据库路径漂移后的兄弟哈希目录回收。只有
//!    「归属标记明确指向已消失的库文件」或「无标记且超过静默期
//!    [`ORPHAN_INDEX_ROOT_QUIET_TTL`]」才允许删除，目标库仍存在的目录一律保留。

use std::{
    fs,
    path::Path,
    time::{Duration, SystemTime},
};

use super::ownership::read_index_owner_marker;
use super::storage::{directory_size, index_root_owner_directory};

/// 代际目录统一前缀。
pub const GENERATION_PREFIX: &str = "generation-";
/// 重建中的临时代目录后缀。
pub const TEMPORARY_GENERATION_SUFFIX: &str = ".tmp";
/// 孤儿 `.tmp` 代际的最小安全宽限期。
pub const ORPHAN_TMP_TTL: Duration = Duration::from_secs(24 * 60 * 60);
/// 无归属标记的哈希根目录的安全静默期。
pub const ORPHAN_INDEX_ROOT_QUIET_TTL: Duration = Duration::from_secs(30 * 24 * 60 * 60);
/// 单次兄弟目录巡检的目录数上限，保证启动期回收有界。
pub const MAX_INDEX_ROOT_SIBLINGS_PER_SWEEP: usize = 64;
/// 哈希根目录名长度（`Sha256` 十六进制前缀的长度）。
pub const INDEX_ROOT_HASH_LEN: usize = 16;

/// 一次代际收敛的结果。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GenerationCleanupReport {
    /// 实际删除的代际目录数。
    pub removed_generations: usize,
    /// 实际删除的字节数（删除前统计）。
    pub removed_bytes: i64,
    /// 被保留的上一代目录名。
    pub retained_previous: Option<String>,
    /// 因未超过宽限期而被保护的 `.tmp` 代际数。
    pub protected_temporary_generations: usize,
}

impl GenerationCleanupReport {
    /// 是否发生了任何删除。
    pub fn removed_anything(&self) -> bool {
        self.removed_generations > 0
    }
}

/// 一次兄弟索引目录巡检的结果。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct IndexRootReclaimReport {
    /// 参与判定的一级目录数。
    pub scanned_roots: usize,
    /// 被回收的哈希目录名。
    pub removed_roots: Vec<String>,
    /// 被回收的字节数（删除前统计）。
    pub removed_bytes: i64,
    /// 因目标库仍存在或未达静默期而保留的目录数。
    pub retained_roots: usize,
    /// 因非索引目录命名或超出单次上限而跳过的目录数。
    pub skipped_roots: usize,
}

impl IndexRootReclaimReport {
    /// 是否发生了任何删除。
    pub fn removed_anything(&self) -> bool {
        !self.removed_roots.is_empty()
    }
}

/// 以当前时间为基准收敛代际。
pub fn cleanup_old_generations(root: &Path, active_generation: &str) -> GenerationCleanupReport {
    cleanup_old_generations_at(root, active_generation, SystemTime::now())
}

/// 以指定时间为基准收敛代际（时间可注入，便于验证宽限期）。
///
/// 保留规则：活跃代永不被删；非活跃、非临时的最新一代作为「上一代」保留；
/// 其余代际回收，其中 `.tmp` 仅在早于 `now - ORPHAN_TMP_TTL` 时才删除。
pub fn cleanup_old_generations_at(
    root: &Path,
    active_generation: &str,
    now: SystemTime,
) -> GenerationCleanupReport {
    let mut report = GenerationCleanupReport::default();
    let Ok(entries) = fs::read_dir(root) else {
        return report;
    };

    let mut generations = entries
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().to_string();
            if !name.starts_with(GENERATION_PREFIX) {
                return None;
            }
            let modified = entry
                .metadata()
                .and_then(|metadata| metadata.modified())
                .unwrap_or(SystemTime::UNIX_EPOCH);
            Some((name, entry.path(), modified))
        })
        .collect::<Vec<_>>();

    // 上一代只从「非活跃 + 非临时」里选最新，避免把另一个重建中的 .tmp 当成上一代。
    let previous = generations
        .iter()
        .filter(|(name, _, _)| name != active_generation && !is_temporary_generation(name))
        .max_by_key(|(_, _, modified)| *modified)
        .map(|(name, _, _)| name.clone());
    report.retained_previous = previous.clone();

    for (name, path, modified) in &generations {
        if name == active_generation || previous.as_ref() == Some(name) {
            continue;
        }
        if is_temporary_generation(name) {
            let age = now.duration_since(*modified).unwrap_or_default();
            if age < ORPHAN_TMP_TTL {
                report.protected_temporary_generations += 1;
                continue;
            }
        }
        let bytes = directory_size(path, None).unwrap_or(0);
        if fs::remove_dir_all(path).is_ok() {
            report.removed_generations += 1;
            report.removed_bytes = report.removed_bytes.saturating_add(bytes);
        }
    }
    generations.clear();
    report
}

/// 只回收超过宽限期的 `.tmp` 孤儿代际，绝不触碰任何已发布代际。
///
/// 这是重建失败/取消后的安全收口：此时无法确定谁是活跃代，删除非临时目录风险过高。
pub fn cleanup_orphan_temporary_generations(
    root: &Path,
    active_generation: Option<&str>,
    now: SystemTime,
) -> GenerationCleanupReport {
    let mut report = GenerationCleanupReport::default();
    let Ok(entries) = fs::read_dir(root) else {
        return report;
    };
    for entry in entries.filter_map(Result::ok) {
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if !file_type.is_dir() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_string();
        if !name.starts_with(GENERATION_PREFIX) || !is_temporary_generation(&name) {
            continue;
        }
        if active_generation == Some(name.as_str()) {
            continue;
        }
        let modified = entry
            .metadata()
            .and_then(|metadata| metadata.modified())
            .unwrap_or(SystemTime::UNIX_EPOCH);
        if now.duration_since(modified).unwrap_or_default() < ORPHAN_TMP_TTL {
            report.protected_temporary_generations += 1;
            continue;
        }
        let path = entry.path();
        let bytes = directory_size(&path, None).unwrap_or(0);
        if fs::remove_dir_all(&path).is_ok() {
            report.removed_generations += 1;
            report.removed_bytes = report.removed_bytes.saturating_add(bytes);
        }
    }
    report
}

/// 以当前时间为基准巡检兄弟索引根目录。
pub fn reclaim_orphan_index_roots(
    index_base: &Path,
    current_db_path: &Path,
) -> IndexRootReclaimReport {
    reclaim_orphan_index_roots_at(index_base, current_db_path, SystemTime::now())
}

/// 以指定时间为基准巡检兄弟索引根目录（时间可注入）。
///
/// 删除条件（全部满足才删）：
/// - 目录名是合法哈希名（16 位十六进制），否则跳过；
/// - 不是当前库自己的哈希目录；
/// - 有归属标记时：标记指向的库文件已不存在；
/// - 无归属标记时：目录 `mtime` 早于 `now - ORPHAN_INDEX_ROOT_QUIET_TTL`。
pub fn reclaim_orphan_index_roots_at(
    index_base: &Path,
    current_db_path: &Path,
    now: SystemTime,
) -> IndexRootReclaimReport {
    let mut report = IndexRootReclaimReport::default();
    let Ok(entries) = fs::read_dir(index_base) else {
        return report;
    };

    let current_root = index_root_owner_directory(current_db_path);
    let current_name = current_root
        .file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_default();

    let mut candidates = entries
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .map(|entry| {
            let name = entry.file_name().to_string_lossy().to_string();
            (name, entry.path())
        })
        .collect::<Vec<_>>();
    candidates.sort_by(|left, right| left.0.cmp(&right.0));

    for (name, path) in candidates {
        if report.scanned_roots >= MAX_INDEX_ROOT_SIBLINGS_PER_SWEEP {
            report.skipped_roots += 1;
            continue;
        }
        report.scanned_roots += 1;
        if name == current_name || !is_index_root_hash(&name) {
            report.retained_roots += 1;
            continue;
        }
        let removable = match read_index_owner_marker(&path) {
            Some(marker) => marker.is_orphaned(),
            None => is_past_quiet_period(&path, now),
        };
        if !removable {
            report.retained_roots += 1;
            continue;
        }
        let bytes = directory_size(&path, None).unwrap_or(0);
        if fs::remove_dir_all(&path).is_ok() {
            report.removed_roots.push(name);
            report.removed_bytes = report.removed_bytes.saturating_add(bytes);
        } else {
            report.retained_roots += 1;
        }
    }
    report
}

/// 目录是否超过无标记静默期。
fn is_past_quiet_period(path: &Path, now: SystemTime) -> bool {
    let modified = match fs::metadata(path).and_then(|metadata| metadata.modified()) {
        Ok(modified) => modified,
        Err(_) => return false,
    };
    now.duration_since(modified).unwrap_or_default() >= ORPHAN_INDEX_ROOT_QUIET_TTL
}

/// 是否是重建中遗留的临时目录名。
fn is_temporary_generation(name: &str) -> bool {
    name.ends_with(TEMPORARY_GENERATION_SUFFIX)
}

/// 是否是哈希根目录名：16 位小写十六进制。
fn is_index_root_hash(name: &str) -> bool {
    name.len() == INDEX_ROOT_HASH_LEN
        && name
            .chars()
            .all(|character| character.is_ascii_hexdigit() && !character.is_ascii_uppercase())
}

#[cfg(test)]
#[path = "gc_tests.rs"]
mod tests;

use std::{
    fs,
    path::{Path, PathBuf},
};

use sha2::{Digest, Sha256};
use uuid::Uuid;

use super::engine::{ConversationCardQuery, ConversationSearchDocument, DiskConversationIndex};
use crate::backend::{
    domain::ConversationSearchMatches,
    infrastructure::error::{InfraError, InfraResult},
};

#[derive(Clone, Debug)]
pub struct MaterializedGeneration {
    pub generation: String,
    pub generation_path: PathBuf,
    pub document_count: i64,
    pub size_bytes: i64,
}

/// 单个租户索引根目录的三口径磁盘占用。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct IndexDiskUsage {
    /// 当前活跃代目录内全部文件字节数。
    pub active_size_bytes: i64,
    /// 该租户索引根目录（含所有代际与 `.tmp`）全部文件字节数。
    pub total_disk_bytes: i64,
    /// 既非活跃代、也非保留上一代的 `generation-*` 目录数（含 `.tmp`）。
    pub orphan_generation_count: i64,
}

/// 会话搜索索引所在的基础目录（所有数据库哈希根目录的共同父级）。
pub fn conversation_search_index_base(db_path: &Path) -> PathBuf {
    db_path
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join("conversation-search-index")
}

/// 数据库路径对应的 16 位哈希前缀，同时用于目录命名与漂移巡检的自我识别。
pub fn conversation_search_index_hash(db_path: &Path) -> String {
    let digest = format!("{:x}", Sha256::digest(db_path.to_string_lossy().as_bytes()));
    digest[..16].to_string()
}

/// 该数据库拥有的哈希根目录（归属标记落在这里，同级是其它数据库的索引目录）。
pub fn index_root_owner_directory(db_path: &Path) -> PathBuf {
    conversation_search_index_base(db_path).join(conversation_search_index_hash(db_path))
}

/// 默认租户历史哈希目录名（`sha256("default")[..16]`），用于一次性无损接管。
const LEGACY_DEFAULT_TENANT_INDEX_DIR: &str = "37a8eec1ce19687d";
/// 去租户化后的固定扁平索引目录名。
const FLAT_INDEX_DIR: &str = "index";

pub fn conversation_search_index_root(db_path: &Path) -> PathBuf {
    index_root_owner_directory(db_path).join(FLAT_INDEX_DIR)
}

/// 若发现遗留默认租户哈希目录且目标扁平目录尚不存在，执行一次性幂等同盘原子重命名。
pub fn migrate_legacy_default_search_index_dir_if_needed(db_path: &Path) -> InfraResult<bool> {
    let owner_dir = index_root_owner_directory(db_path);
    let target = owner_dir.join(FLAT_INDEX_DIR);
    if target.exists() {
        return Ok(false);
    }
    let legacy = owner_dir.join(LEGACY_DEFAULT_TENANT_INDEX_DIR);
    if !legacy.is_dir() {
        return Ok(false);
    }
    match fs::rename(&legacy, &target) {
        Ok(()) => {
            tracing::info!(
                legacy = %legacy.display(),
                target = %target.display(),
                "Adopted legacy default-tenant conversation search index directory"
            );
            Ok(true)
        }
        Err(_) if target.exists() => Ok(false),
        Err(err) => Err(err.into()),
    }
}

pub fn set_private_directory_permissions(path: &Path) -> InfraResult<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

pub fn ensure_rebuild_not_cancelled(
    cancellation: Option<&tokio_util::sync::CancellationToken>,
) -> InfraResult<()> {
    if cancellation.is_some_and(tokio_util::sync::CancellationToken::is_cancelled) {
        return Err(InfraError::Cancelled(
            "conversation search index rebuild cancelled".to_string(),
        ));
    }
    Ok(())
}

pub fn directory_size(
    path: &Path,
    cancellation: Option<&tokio_util::sync::CancellationToken>,
) -> InfraResult<i64> {
    let mut size = 0_u64;
    for entry in walkdir::WalkDir::new(path) {
        ensure_rebuild_not_cancelled(cancellation)?;
        let entry = entry.map_err(|error| InfraError::External(error.to_string()))?;
        if entry.file_type().is_file() {
            size = size.saturating_add(
                entry
                    .metadata()
                    .map_err(|error| InfraError::External(error.to_string()))?
                    .len(),
            );
        }
    }
    i64::try_from(size)
        .map_err(|_| InfraError::External("conversation search index size overflow".to_string()))
}

/// 单个租户索引根目录的三口径磁盘度量。
///
/// 三个口径的语义是稳定的对外契约：
///
/// - `active_size_bytes`：当前活跃代目录内全部文件字节数；无活跃代或目录缺失时为 `0`。
///   这是历史上 `size_bytes` 一直想表达、但因缺少磁盘对账而不可信的口径。
/// - `total_disk_bytes`：该租户索引根目录（`<dbhash>/<tenanthash>`，含所有代际与
///   `.tmp` 临时代）全部文件字节数。
/// - `orphan_generation_count`：根目录下既非活跃代、也非「保留上一代」的
///   `generation-*` 目录数，`.tmp` 临时代计入其中。「保留上一代」与
///   [`cleanup_old_generations`](super::gc::cleanup_old_generations) 同规则：非活跃、
///   非临时的最新一代。
///
/// # 调用边界（重要）
///
/// 本函数会遍历目录，属于有界但非零成本的磁盘 I/O。只允许在索引重建、增量推进与
/// 显式维护收口处调用；状态读取接口必须读持久化投影，严禁把它接进
/// `get_conversation_search_index_status` 之类的廉价读路径。
pub fn measure_index_disk_usage(
    root: &Path,
    active_generation: Option<&str>,
    cancellation: Option<&tokio_util::sync::CancellationToken>,
) -> InfraResult<IndexDiskUsage> {
    if !root.is_dir() {
        return Ok(IndexDiskUsage::default());
    }
    let total_disk_bytes = directory_size(root, cancellation)?;
    let active_size_bytes = match active_generation {
        Some(generation) if root.join(generation).is_dir() => {
            directory_size(&root.join(generation), cancellation)?
        }
        _ => 0,
    };
    let orphan_generation_count = count_orphan_generations(root, active_generation)?;
    Ok(IndexDiskUsage {
        active_size_bytes,
        total_disk_bytes,
        orphan_generation_count,
    })
}

/// 统计既非活跃代、也非保留上一代的 `generation-*` 目录数（含 `.tmp`）。
fn count_orphan_generations(root: &Path, active_generation: Option<&str>) -> InfraResult<i64> {
    let entries = match fs::read_dir(root) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(0),
        Err(error) => return Err(error.into()),
    };
    let mut generations = Vec::new();
    for entry in entries {
        let entry = entry?;
        if !entry.file_type()?.is_dir() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_string();
        if !name.starts_with(super::gc::GENERATION_PREFIX) {
            continue;
        }
        let modified = entry
            .metadata()
            .and_then(|metadata| metadata.modified())
            .unwrap_or(std::time::SystemTime::UNIX_EPOCH);
        generations.push((name, modified));
    }
    // 与真实回收共用同一条"保留上一代"判定，避免观测口径与清理口径漂移。
    let previous = super::gc::retained_previous_generation(&generations, active_generation);
    let count = generations
        .iter()
        .filter(|(name, _)| {
            Some(name.as_str()) != active_generation && Some(name.as_str()) != previous.as_deref()
        })
        .count();
    i64::try_from(count).map_err(|_| {
        InfraError::External("conversation search index generation count overflow".to_string())
    })
}

pub async fn materialize_index_generation(
    root: &Path,
    documents: Vec<ConversationSearchDocument>,
    cancellation: Option<&tokio_util::sync::CancellationToken>,
) -> InfraResult<MaterializedGeneration> {
    ensure_rebuild_not_cancelled(cancellation)?;
    fs::create_dir_all(root)?;
    set_private_directory_permissions(root)?;
    let generation = format!("generation-{}", Uuid::new_v4());
    let temporary_path = root.join(format!("{generation}.tmp"));
    let generation_path = root.join(&generation);

    let cancellation_clone = cancellation.cloned();
    let temporary_path_clone = temporary_path.clone();
    let generation_path_clone = generation_path.clone();

    let build_result = tokio::task::spawn_blocking(move || {
        let index = DiskConversationIndex::create(&temporary_path_clone)?;
        set_private_directory_permissions(&temporary_path_clone)?;
        index.replace_documents_with_checkpoint(&documents, &mut || {
            ensure_rebuild_not_cancelled(cancellation_clone.as_ref())
        })?;
        drop(index);
        ensure_rebuild_not_cancelled(cancellation_clone.as_ref())?;
        fs::rename(&temporary_path_clone, &generation_path_clone)?;
        let size_bytes = directory_size(&generation_path_clone, cancellation_clone.as_ref())?;
        let document_count = i64::try_from(documents.len()).map_err(|_| {
            InfraError::External("conversation search document count overflow".to_string())
        })?;
        Ok::<_, InfraError>((document_count, size_bytes))
    })
    .await
    .map_err(|e| InfraError::External(e.to_string()))?;

    match build_result {
        Ok((document_count, size_bytes)) => Ok(MaterializedGeneration {
            generation,
            generation_path,
            document_count,
            size_bytes,
        }),
        Err(err) => {
            let _ = fs::remove_dir_all(&temporary_path);
            let _ = fs::remove_dir_all(&generation_path);
            Err(err)
        }
    }
}

pub fn search_generation_index(
    index_path: &Path,
    query: &ConversationCardQuery,
) -> InfraResult<ConversationSearchMatches> {
    let index = DiskConversationIndex::open(index_path)?;
    index.search_cards(query)
}

/// 在已发布的当代索引上按会话替换文档。
///
/// 调用方负责持有写者租约；本函数只做"删旧 + 写新 + 一次提交"，
/// 因此同一批会话重复推进是幂等的，未变化会话完全不被触碰。
pub fn apply_session_documents_to_generation(
    index_path: &Path,
    session_ids: &[String],
    documents: &[ConversationSearchDocument],
) -> InfraResult<(i64, i64)> {
    let index = DiskConversationIndex::open(index_path)?;
    let document_count = index.apply_session_documents(session_ids, documents)?;
    let size_bytes = directory_size(index_path, None)?;
    Ok((document_count, size_bytes))
}

pub fn search_generation_session_ids(
    index_path: &Path,
    query: &super::engine::ConversationSessionQuery,
) -> InfraResult<Vec<String>> {
    let index = DiskConversationIndex::open(index_path)?;
    index.search_session_ids(query)
}

#[cfg(test)]
#[path = "storage_tests.rs"]
mod tests;

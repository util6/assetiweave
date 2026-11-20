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

pub fn conversation_search_index_root(db_path: &Path, tenant_id: &str) -> PathBuf {
    let tenant_hash = format!("{:x}", Sha256::digest(tenant_id.as_bytes()));
    index_root_owner_directory(db_path).join(&tenant_hash[..16])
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

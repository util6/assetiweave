use crate::backend::application::prelude::AppResult;
use crate::backend::{
    domain::ConversationStream, infrastructure::path_utils::normalize_path_for_storage,
};
use sqlx::SqlitePool;

/// List the persisted conversation data streams.
///
/// A stream is the durable identity of a sync partition (`id`, `adapter_id`,
/// `location`, `config_json`). It no longer carries an `enabled` flag: whether a
/// plugin participates in sync is decided by SQLite `plugin_enablements` (#346), and history
/// lookups never filter on stream state, so disabling a plugin can never hide
/// already-imported sessions.
pub async fn list_sources(
    pool: &SqlitePool,
    tenant_id: &str,
) -> AppResult<Vec<ConversationStream>> {
    crate::backend::store::list_conversation_streams_sqlx(pool, tenant_id)
        .await?
        .into_iter()
        .map(normalize_source)
        .collect()
}

pub async fn load_source(
    pool: &SqlitePool,
    tenant_id: &str,
    source_id: &str,
) -> AppResult<Option<ConversationStream>> {
    crate::backend::store::load_conversation_stream_sqlx(pool, tenant_id, source_id)
        .await?
        .map(normalize_source)
        .transpose()
}

pub async fn save_source(
    pool: &SqlitePool,
    tenant_id: &str,
    source: &ConversationStream,
) -> AppResult<()> {
    let source = normalize_source(source.clone())?;
    Ok(crate::backend::store::upsert_conversation_stream_sqlx(pool, tenant_id, &source).await?)
}

fn normalize_source(mut source: ConversationStream) -> AppResult<ConversationStream> {
    if !source.location.contains("://") {
        source.location = normalize_path_for_storage(&source.location)?;
    }
    Ok(source)
}

/// Rewrite persisted stream locations into portable anchors.
///
/// Read paths already fold absolute host paths in memory, so a database that
/// still stores `/Users/<name>/...` looks healthy in the UI while the stored
/// truth stays non-portable. This pass repairs those rows once (startup) and is
/// a no-op afterwards; it never touches URI-style locations or sync watermarks.
pub async fn normalize_persisted_streams(pool: &SqlitePool, tenant_id: &str) -> AppResult<usize> {
    let mut repaired = 0;
    let streams = crate::backend::store::list_conversation_streams_sqlx(pool, tenant_id).await?;
    for mut stream in streams {
        if stream.location.contains("://") {
            continue;
        }
        let portable = normalize_path_for_storage(&stream.location)?;
        if portable == stream.location {
            continue;
        }
        stream.location = portable;
        crate::backend::store::upsert_conversation_stream_sqlx(pool, tenant_id, &stream).await?;
        repaired += 1;
    }
    Ok(repaired)
}

#[cfg(test)]
#[path = "conversation_streams_tests.rs"]
mod tests;

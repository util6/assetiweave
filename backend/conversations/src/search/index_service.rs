use crate::service::service::ConversationsService;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

use chrono::{Duration, Utc};
use sqlx::SqlitePool;
use uuid::Uuid;

use super::storage_maintenance::{
    cleanup_generations_async, persist_index_disk_metrics, refresh_index_owner_marker,
    report_generation_cleanup,
};
use crate::domain::{ConversationSearchIndexRebuildReport, ConversationSearchIndexStatus};
use crate::search::engine::apply_session_documents_to_generation;
use crate::search::engine::cleanup_orphan_temporary_generations;
use crate::search::engine::conversation_search_index_root;
use crate::search::engine::ensure_rebuild_not_cancelled;
use crate::search::engine::migrate_legacy_default_search_index_dir_if_needed;
use crate::search::engine::search_generation_index;
use crate::search::engine::search_generation_session_ids;
use crate::search::engine::ConversationCardQuery;
use crate::search::engine::ConversationSearchDocument;
use crate::search::engine::ConversationSessionQuery;
use crate::search::engine::StreamingIndexGeneration;
use crate::search::types::ConversationSearchMatches;
use asset_core::contracts::{AppError, AppResult};

const REBUILD_SESSION_BATCH_SIZE: usize = 50;

pub async fn rebuild_conversation_search_index(
    pool: &SqlitePool,
    db_path: &Path,
) -> AppResult<ConversationSearchIndexRebuildReport> {
    rebuild_conversation_search_index_with_pools(pool, pool, db_path, None, None).await
}

#[allow(dead_code)]
pub async fn rebuild_conversation_search_index_with_cancellation(
    pool: &SqlitePool,
    db_path: &Path,
    cancellation: Option<&tokio_util::sync::CancellationToken>,
) -> AppResult<ConversationSearchIndexRebuildReport> {
    rebuild_conversation_search_index_with_pools(pool, pool, db_path, None, cancellation).await
}

#[allow(dead_code)]
pub async fn rebuild_conversation_search_index_with_offset(
    pool: &SqlitePool,
    db_path: &Path,
    consumer_id: &str,
    last_seq: i64,
) -> AppResult<ConversationSearchIndexRebuildReport> {
    rebuild_conversation_search_index_with_pools(
        pool,
        pool,
        db_path,
        Some((consumer_id, last_seq)),
        None,
    )
    .await
}

pub async fn rebuild_conversation_search_index_with_pools(
    read_pool: &SqlitePool,
    write_pool: &SqlitePool,
    db_path: &Path,
    consumer_offset: Option<(&str, i64)>,
    cancellation: Option<&tokio_util::sync::CancellationToken>,
) -> AppResult<ConversationSearchIndexRebuildReport> {
    rebuild_conversation_search_index_inner(
        read_pool,
        write_pool,
        db_path,
        consumer_offset,
        cancellation,
    )
    .await
}

async fn rebuild_conversation_search_index_inner(
    read_pool: &SqlitePool,
    write_pool: &SqlitePool,
    db_path: &Path,
    consumer_offset: Option<(&str, i64)>,
    cancellation: Option<&tokio_util::sync::CancellationToken>,
) -> AppResult<ConversationSearchIndexRebuildReport> {
    if cancellation.is_some_and(tokio_util::sync::CancellationToken::is_cancelled) {
        return Err(AppError::Cancelled(
            "conversation search index rebuild cancelled".to_string(),
        ));
    }
    let started = Instant::now();
    let owner = format!("rebuild-{}", Uuid::new_v4());
    let now = Utc::now();
    let lease_expires_at = now + Duration::minutes(10);
    let acquired = crate::search::state_repo::try_acquire_conversation_search_writer_lease_sqlx(
        write_pool,
        &owner,
        &now.to_rfc3339(),
        &lease_expires_at.to_rfc3339(),
    )
    .await?;
    if !acquired {
        return Err(AppError::Conflict(
            "conversation search index is already being rebuilt".to_string(),
        ));
    }
    let _ = migrate_legacy_default_search_index_dir_if_needed(db_path);
    let root = conversation_search_index_root(db_path);
    refresh_index_owner_marker(db_path);
    let mut staged_path = None;

    let result: AppResult<ConversationSearchIndexRebuildReport> = async {
        let state =
            crate::search::state_repo::load_or_create_conversation_search_index_state_sqlx(write_pool).await?;
        let session_ids =
            crate::search::documents::load_all_conversation_search_session_ids_sqlx(read_pool).await?;

        let root_for_begin = root.clone();
        let mut builder = Some(
            tokio::task::spawn_blocking(move || StreamingIndexGeneration::create(&root_for_begin))
                .await
                .map_err(|err| AppError::external(err.to_string()))??,
        );

        for batch in session_ids.chunks(REBUILD_SESSION_BATCH_SIZE) {
            ensure_rebuild_not_cancelled(cancellation).map_err(AppError::from)?;
            let rows = crate::search::documents::load_conversation_search_index_documents_for_sessions_sqlx(
                read_pool, batch,
            )
            .await?;
            let documents = rows.into_iter().map(document_from_row).collect::<Vec<_>>();
            let mut active_builder = builder
                .take()
                .ok_or_else(|| AppError::external("streaming search builder missing"))?;
            builder = Some(
                tokio::task::spawn_blocking(move || {
                    active_builder.add_documents(&documents)?;
                    Ok::<_, asset_core::contracts::InfraError>(active_builder)
                })
                .await
                .map_err(|err| AppError::external(err.to_string()))??,
            );
        }

        let finish_builder = builder
            .take()
            .ok_or_else(|| AppError::external("streaming search builder missing"))?;
        let finish_cancel = cancellation.cloned();
        let materialized =
            tokio::task::spawn_blocking(move || finish_builder.finish(finish_cancel.as_ref()))
                .await
                .map_err(|err| AppError::external(err.to_string()))??;
        staged_path = Some(materialized.generation_path.clone());

        let published = crate::search::state_repo::complete_conversation_search_index_rebuild_with_offset_sqlx(
            write_pool,
            state.source_revision,
            &materialized.generation,
            materialized.document_count,
            materialized.size_bytes,
            consumer_offset,
        )
        .await?;
        if !published {
            let stale_path = materialized.generation_path;
            let _ = tokio::task::spawn_blocking(move || fs::remove_dir_all(stale_path)).await;
            return Err(AppError::Conflict(
                "conversation data changed during search index rebuild; rebuild again".to_string(),
            ));
        }

        let report = ConversationSearchIndexRebuildReport {
            generation: materialized.generation,
            indexed_revision: state.source_revision,
            document_count: materialized.document_count,
            size_bytes: materialized.size_bytes,
            duration_ms: started.elapsed().as_millis().try_into().unwrap_or(u64::MAX),
        };
        let cleanup = cleanup_generations_async(root.clone(), report.generation.clone()).await;
        report_generation_cleanup("rebuild", &cleanup);
        staged_path = None;
        if let Some(usage) =
            persist_index_disk_metrics(write_pool, db_path, Some(report.generation.clone())).await
        {
            tracing::info!(
                active_size_bytes = usage.active_size_bytes,
                total_disk_bytes = usage.total_disk_bytes,
                orphan_generation_count = usage.orphan_generation_count,
                document_count = report.document_count,
                "conversation search index disk usage"
            );
            // 活跃代为 0 但磁盘有占用时是"全是孤儿"的最坏情况，必须与超阈值同等告警：
            // 乘 2 的比值判据在 active == 0 时会假阴性。
            if usage.total_disk_bytes > usage.active_size_bytes.saturating_mul(2)
                || (usage.active_size_bytes == 0 && usage.total_disk_bytes > 0)
            {
                tracing::warn!(
                    active_size_bytes = usage.active_size_bytes,
                    total_disk_bytes = usage.total_disk_bytes,
                    orphan_generation_count = usage.orphan_generation_count,
                    "conversation search index disk usage exceeds twice the active generation"
                );
            }
        }
        Ok(report)
    }
    .await;

    if let Err(error) = &result {
        if let Some(path) = staged_path {
            let _ = tokio::task::spawn_blocking(move || fs::remove_dir_all(path)).await;
        }
        // 取消/中断可能让 `spawn_blocking` 里的临时目录来不及清理；这里只做
        // 受 TTL 保护的 `.tmp` 回收，绝不触碰任何已发布代际。
        let cleanup_root = root.clone();
        if let Ok(cleanup) = tokio::task::spawn_blocking(move || {
            cleanup_orphan_temporary_generations(&cleanup_root, None, std::time::SystemTime::now())
        })
        .await
        {
            report_generation_cleanup("rebuild-failure", &cleanup);
        }
        let error_str = error.to_string();
        let _ = crate::search::state_repo::fail_conversation_search_index_rebuild_sqlx(
            write_pool, &owner, &error_str,
        )
        .await;
    }
    result
}

/// 单行文档的统一构造。
///
/// 整代重建与增量推进必须产出同一形状的文档，否则同一个会话在两种路径下
/// 会有不同的可检索性。
fn document_from_row(
    row: crate::search::documents::ConversationSearchIndexDocumentRow,
) -> ConversationSearchDocument {
    let parent = (!row.parent_session_id.trim().is_empty())
        .then_some(row.parent_session_id.as_str())
        .map(str::to_string);
    ConversationSearchDocument::scoped_document(
        &row.document_kind,
        &row.record_kind,
        &row.session_id,
        &row.block_id,
        &row.card_kind,
        &row.semantic_role,
        &row.prompt_title,
        &row.content,
        &row.adapter_id,
        &row.source_id,
        &row.project_path,
        &row.turn_id,
        &row.part_id,
    )
    .with_session_scope(&row.session_title, parent.as_deref())
}

/// 一次增量推进最多处理的会话数。
///
/// 超过这个边界说明事件载荷已经不适合小步推进（例如整源首次导入），
/// 走受控整代重建比让索引长期落后更可靠。
const MAX_INCREMENTAL_SESSIONS: usize = 512;

/// 按变化会话推进当代索引。
///
/// 只读、只写列出的会话；索引不可用或批次过大时自动退回受控整代重建，
/// 绝不以"跳过"的方式让更新静默丢失。
#[allow(dead_code)]
pub async fn advance_conversation_search_index(
    pool: &SqlitePool,
    db_path: &Path,
    session_ids: &[String],
    consumer_offset: Option<(&str, i64)>,
) -> AppResult<()> {
    advance_conversation_search_index_with_pools(pool, pool, db_path, session_ids, consumer_offset)
        .await
}

pub async fn advance_conversation_search_index_with_pools(
    read_pool: &SqlitePool,
    write_pool: &SqlitePool,
    db_path: &Path,
    session_ids: &[String],
    consumer_offset: Option<(&str, i64)>,
) -> AppResult<()> {
    if session_ids.is_empty() {
        return Ok(());
    }
    if session_ids.len() > MAX_INCREMENTAL_SESSIONS {
        rebuild_conversation_search_index_inner(
            read_pool,
            write_pool,
            db_path,
            consumer_offset,
            None,
        )
        .await?;
        return Ok(());
    }
    let Some(state) =
        crate::search::state_repo::load_conversation_search_index_state_sqlx(read_pool).await?
    else {
        rebuild_conversation_search_index_inner(
            read_pool,
            write_pool,
            db_path,
            consumer_offset,
            None,
        )
        .await?;
        return Ok(());
    };
    let Some(generation) = state.active_generation.clone() else {
        rebuild_conversation_search_index_inner(
            read_pool,
            write_pool,
            db_path,
            consumer_offset,
            None,
        )
        .await?;
        return Ok(());
    };
    let _ = migrate_legacy_default_search_index_dir_if_needed(db_path);
    let root = conversation_search_index_root(db_path);
    if !state.is_compatible()
        || state.health.as_str() != "ready"
        || !root.join(&generation).is_dir()
    {
        rebuild_conversation_search_index_inner(
            read_pool,
            write_pool,
            db_path,
            consumer_offset,
            None,
        )
        .await?;
        return Ok(());
    }

    let owner = format!("advance-{}", Uuid::new_v4());
    let now = Utc::now();
    let expires_at = now + Duration::minutes(10);
    let acquired = crate::search::state_repo::try_acquire_conversation_search_writer_lease_sqlx(
        write_pool,
        &owner,
        &now.to_rfc3339(),
        &expires_at.to_rfc3339(),
    )
    .await?;
    if !acquired {
        return Err(AppError::Conflict(
            "conversation search index is already being written".to_string(),
        ));
    }

    let result: AppResult<()> = async {
        // 拿到租约后重新读状态：上一轮可能刚完成整代重建并换了 generation。
        let state = crate::search::state_repo::load_or_create_conversation_search_index_state_sqlx(
            write_pool,
        )
        .await?;
        let generation = state.active_generation.clone().ok_or_else(|| {
            AppError::Conflict("conversation search index generation is missing".to_string())
        })?;
        let rows =
            crate::search::documents::load_conversation_search_index_documents_for_sessions_sqlx(
                read_pool,
                session_ids,
            )
            .await?;
        let documents = rows.into_iter().map(document_from_row).collect::<Vec<_>>();
        let session_ids = session_ids.to_vec();
        let path = conversation_search_index_root(db_path).join(&generation);
        let (document_count, size_bytes) = tokio::task::spawn_blocking(move || {
            apply_session_documents_to_generation(&path, &session_ids, &documents)
        })
        .await
        .map_err(|error| AppError::external(error.to_string()))??;

        crate::search::state_repo::complete_conversation_search_index_advance_sqlx(
            write_pool,
            state.source_revision,
            &generation,
            document_count,
            size_bytes,
            consumer_offset,
        )
        .await?;
        persist_index_disk_metrics(write_pool, db_path, Some(generation)).await;
        Ok(())
    }
    .await;

    if let Err(error) = &result {
        let _ = crate::search::state_repo::fail_conversation_search_index_rebuild_sqlx(
            write_pool,
            &owner,
            &error.to_string(),
        )
        .await;
    }
    result
}

/// 用关键字检索会话身份。索引不可用时返回 `None`，由调用方走事实回退。
#[allow(clippy::too_many_arguments)]
#[allow(dead_code)]
pub async fn search_conversation_session_ids(
    pool: &SqlitePool,
    db_path: &Path,
    query: &str,
    record_kind: &str,
    adapter_id: Option<&str>,
    source_id: Option<&str>,
    project_path: Option<&str>,
    aggregate_to_parent: bool,
) -> AppResult<Option<Vec<String>>> {
    search_conversation_session_ids_with_pools(
        pool,
        Some(pool),
        db_path,
        query,
        record_kind,
        adapter_id,
        source_id,
        project_path,
        aggregate_to_parent,
    )
    .await
}

async fn resolve_ready_index_dir(
    read_pool: &SqlitePool,
    write_pool: Option<&SqlitePool>,
    db_path: &Path,
) -> AppResult<Option<PathBuf>> {
    let Some(state) =
        crate::search::state_repo::load_conversation_search_index_state_sqlx(read_pool).await?
    else {
        return Ok(None);
    };
    if state.health.as_str() != "ready" || state.indexed_revision != Some(state.source_revision) {
        return Ok(None);
    }
    if !state.is_compatible() {
        if let Some(wp) = write_pool {
            mark_index_unusable(
                wp,
                "conversation search index schema or tokenizer version is incompatible",
            )
            .await;
        }
        return Ok(None);
    }
    let Some(generation) = state.active_generation else {
        return Ok(None);
    };
    let _ = migrate_legacy_default_search_index_dir_if_needed(db_path);
    let path = conversation_search_index_root(db_path).join(generation);
    if !path.is_dir() {
        if let Some(wp) = write_pool {
            mark_index_unusable(wp, "active conversation search index generation is missing").await;
        }
        return Ok(None);
    }
    Ok(Some(path))
}

#[allow(clippy::too_many_arguments)]
pub async fn search_conversation_session_ids_with_pools(
    read_pool: &SqlitePool,
    write_pool: Option<&SqlitePool>,
    db_path: &Path,
    query: &str,
    record_kind: &str,
    adapter_id: Option<&str>,
    source_id: Option<&str>,
    project_path: Option<&str>,
    aggregate_to_parent: bool,
) -> AppResult<Option<Vec<String>>> {
    let Some(path) = resolve_ready_index_dir(read_pool, write_pool, db_path).await? else {
        return Ok(None);
    };
    let request = ConversationSessionQuery {
        query: query.to_string(),
        record_kind: record_kind.to_string(),
        adapter_id: adapter_id.map(str::to_string),
        source_id: source_id.map(str::to_string),
        project_path: project_path.map(str::to_string),
        aggregate_to_parent,
    };
    match search_generation_session_ids(&path, &request) {
        Ok(session_ids) => Ok(Some(session_ids)),
        // 查询本身不合法（空词、超长）不是索引故障：把它当成索引损坏会让一次
        // 糟糕的输入直接废掉整代索引。校验错误原样上抛。
        Err(asset_core::contracts::InfraError::Validation(message)) => {
            Err(AppError::Validation(message))
        }
        Err(error) => {
            crate::search::engine::evict_cached_index(&path);
            if let Some(wp) = write_pool {
                mark_index_unusable(
                    wp,
                    &format!("cannot open conversation search index: {error}"),
                )
                .await;
            }
            Ok(None)
        }
    }
}

#[allow(clippy::too_many_arguments)]
#[allow(dead_code)]
pub async fn search_ready_conversation_index(
    pool: &SqlitePool,
    db_path: &Path,
    query: String,
    record_kind: String,
    card_kinds: Vec<String>,
    semantic_roles: Vec<String>,
    include_prompts: bool,
    include_cards: bool,
    include_answers: bool,
    adapter_id: Option<String>,
    source_id: Option<String>,
    project_path: Option<String>,
    limit: usize,
    offset: usize,
) -> AppResult<Option<ConversationSearchMatches>> {
    search_ready_conversation_index_with_pools(
        pool,
        Some(pool),
        db_path,
        query,
        record_kind,
        card_kinds,
        semantic_roles,
        include_prompts,
        include_cards,
        include_answers,
        adapter_id,
        source_id,
        project_path,
        limit,
        offset,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
pub async fn search_ready_conversation_index_with_pools(
    read_pool: &SqlitePool,
    write_pool: Option<&SqlitePool>,
    db_path: &Path,
    query: String,
    record_kind: String,
    card_kinds: Vec<String>,
    semantic_roles: Vec<String>,
    include_prompts: bool,
    include_cards: bool,
    include_answers: bool,
    adapter_id: Option<String>,
    source_id: Option<String>,
    project_path: Option<String>,
    limit: usize,
    offset: usize,
) -> AppResult<Option<ConversationSearchMatches>> {
    let Some(path) = resolve_ready_index_dir(read_pool, write_pool, db_path).await? else {
        return Ok(None);
    };
    let card_query = ConversationCardQuery {
        query,
        record_kind,
        card_kinds,
        semantic_roles,
        include_prompts,
        include_cards,
        include_answers,
        limit,
        offset,
        adapter_id,
        source_id,
        project_path,
    };
    match search_generation_index(&path, &card_query) {
        Ok(matches) => Ok(Some(matches)),
        Err(asset_core::contracts::InfraError::Validation(message)) => {
            Err(AppError::Validation(message))
        }
        Err(error) => {
            crate::search::engine::evict_cached_index(&path);
            if let Some(wp) = write_pool {
                mark_index_unusable(
                    wp,
                    &format!("cannot open conversation search index: {error}"),
                )
                .await;
            }
            Ok(None)
        }
    }
}

async fn mark_index_unusable(pool: &SqlitePool, error: &str) {
    let _ =
        crate::search::state_repo::mark_conversation_search_index_unusable_sqlx(pool, error).await;
}

impl ConversationsService {
    pub async fn rebuild_conversation_search_index(
        &self,
    ) -> AppResult<ConversationSearchIndexRebuildReport> {
        self.rebuild_conversation_search_index_with_cancellation(None)
            .await
    }

    pub async fn rebuild_conversation_search_index_with_cancellation(
        &self,
        cancellation: Option<&tokio_util::sync::CancellationToken>,
    ) -> AppResult<ConversationSearchIndexRebuildReport> {
        let write_pool = self.kernel.write_pool()?;
        rebuild_conversation_search_index_with_pools(
            self.kernel.read_pool(),
            write_pool,
            self.kernel.db_path(),
            None,
            cancellation,
        )
        .await
    }

    pub async fn get_conversation_search_index_status(
        &self,
    ) -> AppResult<ConversationSearchIndexStatus> {
        if self.kernel.write_pool().is_err() {
            return Ok(
                match crate::search::state_repo::load_conversation_search_index_state_sqlx(
                    self.kernel.read_pool(),
                )
                .await?
                {
                    Some(state) => status_from_state(state),
                    None => ConversationSearchIndexStatus {
                        health: "missing".to_string(),
                        schema_version: 0,
                        tokenizer_version: String::new(),
                        source_revision: 0,
                        indexed_revision: None,
                        active_generation: None,
                        document_count: 0,
                        size_bytes: 0,
                        active_size_bytes: 0,
                        total_disk_bytes: 0,
                        orphan_generation_count: 0,
                        last_built_at: None,
                        last_error: None,
                        lease_owner: None,
                        lease_expires_at: None,
                        is_rebuilding: false,
                        updated_at: String::new(),
                        supported_modes: vec![crate::domain::SearchRetrievalMode::Lexical],
                    },
                },
            );
        }
        let state = crate::search::state_repo::load_or_create_conversation_search_index_state_sqlx(
            self.kernel.pool(),
        )
        .await?;

        Ok(status_from_state(state))
    }

    /// 受控整代重建，走统一后台任务流水线（ADR-0017）。
    ///
    /// 启动期修复与用户显式重建共用它：整代重建要装载全库语料并写一代新索引，
    /// 属于秒级长任务，不能裸跑在请求或裸 async 里。
    pub fn start_conversation_search_index_rebuild_task(
        &self,
    ) -> AppResult<asset_core::tasks::TaskHandle<ConversationSearchIndexRebuildReport>> {
        use asset_core::tasks;

        let pipeline = tasks::PipelineDescriptor::builder()
            .stage(tasks::stages::PREPARE, "检查索引代际与写者租约")
            .stage(tasks::stages::PERSIST_INDEX, "装载并发布索引代际")
            .stage(tasks::stages::VERIFY, "校验索引可用性")
            .build();
        let spec = tasks::TaskSpec::new(
            tasks::TaskKind::SearchIndexRebuild,
            Some("conversation-search-index".to_string()),
        )
        .with_pipeline(pipeline)
        .with_title("重建会话搜索索引");

        let service = self.clone();
        self.kernel
            .spawn_pipeline_task(spec, move |cx| async move {
                {
                    let stage = cx.enter_stage(tasks::stages::PREPARE);
                    stage.progress(0, None, Some("检查索引代际与租约".to_string()));
                }
                let report = rebuild_conversation_search_index(
                    service.kernel.pool(),
                    service.kernel.db_path(),
                )
                .await
                .map_err(|error| {
                    asset_core::contracts::infra_error::InfraError::external(error.to_string())
                })?;
                let summary = format!("会话搜索索引重建完成，共 {} 份文档", report.document_count);
                {
                    let mut stage = cx.enter_stage(tasks::stages::PERSIST_INDEX);
                    stage.record_metric(
                        "documents",
                        u64::try_from(report.document_count).unwrap_or(0),
                    );
                    stage.progress(1, Some(1), Some(summary.clone()));
                }
                {
                    let mut stage = cx.enter_stage(tasks::stages::VERIFY);
                    stage.record_metric(
                        "indexed_revision",
                        u64::try_from(report.indexed_revision).unwrap_or(0),
                    );
                    stage.progress(1, Some(1), Some("索引可用性已校验".to_string()));
                }
                Ok(tasks::TaskOutput::with_summary(report, summary))
            })
            .map_err(AppError::from)
    }

    /// 索引代际或语料口径落后时做一次受控整代重建。
    ///
    /// 判据只看"这一代索引是否还能对外服务"：模式代际/分词器/语料策略任一不一致，
    /// 或索引尚未追平已提交事实，就重建一代并原子发布。返回是否发生了重建。
    pub async fn ensure_conversation_search_index_current(&self) -> AppResult<bool> {
        let _ = migrate_legacy_default_search_index_dir_if_needed(self.kernel.db_path());
        let state = crate::search::state_repo::load_or_create_conversation_search_index_state_sqlx(
            self.kernel.pool(),
        )
        .await?;
        self.schedule_index_storage_reclaim(state.active_generation.clone())
            .await;
        let usable = state.is_compatible()
            && state.health.as_str() == "ready"
            && state.indexed_revision == Some(state.source_revision)
            && state.active_generation.is_some();
        if usable {
            return Ok(false);
        }
        self.start_conversation_search_index_rebuild_task()?;
        Ok(true)
    }
}

fn status_from_state(
    state: crate::search::state_repo::ConversationSearchIndexState,
) -> ConversationSearchIndexStatus {
    let supported_modes = state.supported_modes();
    let is_rebuilding = state.lease_owner.is_some();
    let compatible = state.is_compatible();
    ConversationSearchIndexStatus {
        health: if compatible {
            state.health.as_str().to_string()
        } else {
            "failed".to_string()
        },
        schema_version: state.schema_version,
        tokenizer_version: state.tokenizer_version,
        source_revision: state.source_revision,
        indexed_revision: state.indexed_revision,
        active_generation: state.active_generation,
        document_count: state.document_count,
        size_bytes: state.size_bytes,
        active_size_bytes: state.active_size_bytes,
        total_disk_bytes: state.total_disk_bytes,
        orphan_generation_count: state.orphan_generation_count,
        last_built_at: state.last_built_at,
        last_error: state.last_error.or_else(|| {
            (!compatible).then(|| {
                "conversation search index schema or tokenizer version is incompatible".to_string()
            })
        }),
        lease_owner: state.lease_owner,
        lease_expires_at: state.lease_expires_at,
        is_rebuilding,
        updated_at: state.updated_at,
        supported_modes,
    }
}

#[cfg(test)]
#[path = "index_service_tests.rs"]
mod tests;

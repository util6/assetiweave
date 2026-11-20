use std::fs;
use std::path::Path;
use std::time::Instant;

use chrono::{Duration, Utc};
use sqlx::SqlitePool;
use uuid::Uuid;

use crate::backend::application::prelude::*;
use crate::backend::application::{AppError, AppResult};
use crate::backend::domain::conversations::{
    ConversationSearchIndexRebuildReport, ConversationSearchIndexStatus,
};
use crate::backend::domain::ConversationSearchMatches;
use crate::backend::infrastructure::search::conversation::{
    apply_session_documents_to_generation, cleanup_old_generations,
    cleanup_orphan_temporary_generations, conversation_search_index_base,
    conversation_search_index_root, index_root_owner_directory, materialize_index_generation,
    reclaim_orphan_index_roots, search_generation_index, search_generation_session_ids,
    storage::{measure_index_disk_usage, IndexDiskUsage},
    write_index_owner_marker, ConversationCardQuery, ConversationSearchDocument,
    ConversationSessionQuery,
};

pub async fn rebuild_conversation_search_index(
    pool: &SqlitePool,
    db_path: &Path,
    tenant_id: &str,
) -> AppResult<ConversationSearchIndexRebuildReport> {
    rebuild_conversation_search_index_with_cancellation(pool, db_path, tenant_id, None).await
}

pub async fn rebuild_conversation_search_index_with_cancellation(
    pool: &SqlitePool,
    db_path: &Path,
    tenant_id: &str,
    cancellation: Option<&tokio_util::sync::CancellationToken>,
) -> AppResult<ConversationSearchIndexRebuildReport> {
    rebuild_conversation_search_index_inner(pool, db_path, tenant_id, None, cancellation).await
}

pub async fn rebuild_conversation_search_index_with_offset(
    pool: &SqlitePool,
    db_path: &Path,
    tenant_id: &str,
    consumer_id: &str,
    last_seq: i64,
) -> AppResult<ConversationSearchIndexRebuildReport> {
    rebuild_conversation_search_index_inner(
        pool,
        db_path,
        tenant_id,
        Some((consumer_id, last_seq)),
        None,
    )
    .await
}

async fn rebuild_conversation_search_index_inner(
    pool: &SqlitePool,
    db_path: &Path,
    tenant_id: &str,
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
    let acquired = crate::backend::store::try_acquire_conversation_search_writer_lease_sqlx(
        pool,
        tenant_id,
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
    let root = conversation_search_index_root(db_path, tenant_id);
    refresh_index_owner_marker(db_path);
    let mut staged_path = None;

    let result: AppResult<ConversationSearchIndexRebuildReport> = async {
        let state = crate::backend::store::load_or_create_conversation_search_index_state_sqlx(
            pool, tenant_id,
        )
        .await?;
        let rows =
            crate::backend::store::load_conversation_search_index_documents_sqlx(pool, tenant_id)
                .await?;
        let documents = rows.into_iter().map(document_from_row).collect::<Vec<_>>();

        let materialized = materialize_index_generation(&root, documents, cancellation).await?;
        staged_path = Some(materialized.generation_path.clone());

        let published =
            crate::backend::store::complete_conversation_search_index_rebuild_with_offset_sqlx(
                pool,
                tenant_id,
                state.source_revision,
                &materialized.generation,
                materialized.document_count,
                materialized.size_bytes,
                consumer_offset,
            )
            .await?;
        if !published {
            let _ = fs::remove_dir_all(&materialized.generation_path);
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
            persist_index_disk_metrics(pool, db_path, tenant_id, Some(report.generation.clone()))
                .await
        {
            tracing::info!(
                active_size_bytes = usage.active_size_bytes,
                total_disk_bytes = usage.total_disk_bytes,
                orphan_generation_count = usage.orphan_generation_count,
                document_count = report.document_count,
                "conversation search index disk usage"
            );
            if usage.total_disk_bytes > usage.active_size_bytes.saturating_mul(2) {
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
            let _ = fs::remove_dir_all(path);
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
        let _ = crate::backend::store::fail_conversation_search_index_rebuild_sqlx(
            pool, tenant_id, &owner, &error_str,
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
    row: crate::backend::store::ConversationSearchIndexDocumentRow,
) -> ConversationSearchDocument {
    let parent = (!row.parent_session_id.trim().is_empty())
        .then_some(row.parent_session_id.as_str())
        .map(str::to_string);
    ConversationSearchDocument::scoped_document(
        &row.document_kind,
        &row.record_kind,
        &row.session_id,
        &row.question_id,
        &row.block_id,
        &row.card_kind,
        &row.semantic_role,
        &row.question_title,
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
pub async fn advance_conversation_search_index(
    pool: &SqlitePool,
    db_path: &Path,
    tenant_id: &str,
    session_ids: &[String],
    consumer_offset: Option<(&str, i64)>,
) -> AppResult<()> {
    if session_ids.is_empty() {
        return Ok(());
    }
    if session_ids.len() > MAX_INCREMENTAL_SESSIONS {
        rebuild_conversation_search_index_inner(pool, db_path, tenant_id, consumer_offset, None)
            .await?;
        return Ok(());
    }
    let state =
        crate::backend::store::load_or_create_conversation_search_index_state_sqlx(pool, tenant_id)
            .await?;
    let Some(generation) = state.active_generation.clone() else {
        rebuild_conversation_search_index_inner(pool, db_path, tenant_id, consumer_offset, None)
            .await?;
        return Ok(());
    };
    let root = conversation_search_index_root(db_path, tenant_id);
    if !state.is_compatible()
        || state.health.as_str() != "ready"
        || !root.join(&generation).is_dir()
    {
        rebuild_conversation_search_index_inner(pool, db_path, tenant_id, consumer_offset, None)
            .await?;
        return Ok(());
    }

    let owner = format!("advance-{}", Uuid::new_v4());
    let now = Utc::now();
    let expires_at = now + Duration::minutes(10);
    let acquired = crate::backend::store::try_acquire_conversation_search_writer_lease_sqlx(
        pool,
        tenant_id,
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
        let state = crate::backend::store::load_or_create_conversation_search_index_state_sqlx(
            pool, tenant_id,
        )
        .await?;
        let generation = state.active_generation.clone().ok_or_else(|| {
            AppError::Conflict("conversation search index generation is missing".to_string())
        })?;
        let rows =
            crate::backend::store::load_conversation_search_index_documents_for_sessions_sqlx(
                pool,
                tenant_id,
                session_ids,
            )
            .await?;
        let documents = rows.into_iter().map(document_from_row).collect::<Vec<_>>();
        let session_ids = session_ids.to_vec();
        let path = conversation_search_index_root(db_path, tenant_id).join(&generation);
        let (document_count, size_bytes) = tokio::task::spawn_blocking(move || {
            apply_session_documents_to_generation(&path, &session_ids, &documents)
        })
        .await
        .map_err(|error| AppError::external(error.to_string()))??;

        crate::backend::store::complete_conversation_search_index_advance_sqlx(
            pool,
            tenant_id,
            state.source_revision,
            &generation,
            document_count,
            size_bytes,
            consumer_offset,
        )
        .await?;
        persist_index_disk_metrics(pool, db_path, tenant_id, Some(generation)).await;
        Ok(())
    }
    .await;

    if let Err(error) = &result {
        let _ = crate::backend::store::fail_conversation_search_index_rebuild_sqlx(
            pool,
            tenant_id,
            &owner,
            &error.to_string(),
        )
        .await;
    }
    result
}

/// 用关键字检索会话身份。索引不可用时返回 `None`，由调用方走事实回退。
pub async fn search_conversation_session_ids(
    pool: &SqlitePool,
    db_path: &Path,
    tenant_id: &str,
    query: &str,
    record_kind: &str,
    adapter_id: Option<&str>,
    source_id: Option<&str>,
    project_path: Option<&str>,
    aggregate_to_parent: bool,
) -> AppResult<Option<Vec<String>>> {
    let state =
        crate::backend::store::load_or_create_conversation_search_index_state_sqlx(pool, tenant_id)
            .await?;
    if state.health.as_str() != "ready" || state.indexed_revision != Some(state.source_revision) {
        return Ok(None);
    }
    if !state.is_compatible() {
        mark_index_unusable(
            pool,
            tenant_id,
            "conversation search index schema or tokenizer version is incompatible",
        )
        .await;
        return Ok(None);
    }
    let Some(generation) = state.active_generation else {
        return Ok(None);
    };
    let path = conversation_search_index_root(db_path, tenant_id).join(generation);
    if !path.is_dir() {
        mark_index_unusable(
            pool,
            tenant_id,
            "active conversation search index generation is missing",
        )
        .await;
        return Ok(None);
    }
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
        Err(crate::backend::infrastructure::InfraError::Validation(message)) => {
            Err(AppError::Validation(message))
        }
        Err(error) => {
            mark_index_unusable(
                pool,
                tenant_id,
                &format!("cannot open conversation search index: {error}"),
            )
            .await;
            Ok(None)
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub async fn search_ready_conversation_index(
    pool: &SqlitePool,
    db_path: &Path,
    tenant_id: &str,
    query: String,
    record_kind: String,
    card_kinds: Vec<String>,
    semantic_roles: Vec<String>,
    include_questions: bool,
    include_cards: bool,
    adapter_id: Option<String>,
    source_id: Option<String>,
    project_path: Option<String>,
    limit: usize,
    offset: usize,
) -> AppResult<Option<ConversationSearchMatches>> {
    let state =
        crate::backend::store::load_or_create_conversation_search_index_state_sqlx(pool, tenant_id)
            .await?;
    if state.health.as_str() != "ready" || state.indexed_revision != Some(state.source_revision) {
        return Ok(None);
    }
    if !state.is_compatible() {
        mark_index_unusable(
            pool,
            tenant_id,
            "conversation search index schema or tokenizer version is incompatible",
        )
        .await;
        return Ok(None);
    }
    let Some(generation) = state.active_generation else {
        return Ok(None);
    };
    let path = conversation_search_index_root(db_path, tenant_id).join(generation);
    if !path.is_dir() {
        mark_index_unusable(
            pool,
            tenant_id,
            "active conversation search index generation is missing",
        )
        .await;
        return Ok(None);
    }
    let card_query = ConversationCardQuery {
        query,
        record_kind,
        card_kinds,
        semantic_roles,
        include_questions,
        include_cards,
        limit,
        offset,
        adapter_id,
        source_id,
        project_path,
    };
    match search_generation_index(&path, &card_query) {
        Ok(matches) => Ok(Some(matches)),
        Err(crate::backend::infrastructure::InfraError::Validation(message)) => {
            Err(AppError::Validation(message))
        }
        Err(error) => {
            mark_index_unusable(
                pool,
                tenant_id,
                &format!("cannot open conversation search index: {error}"),
            )
            .await;
            Ok(None)
        }
    }
}

async fn mark_index_unusable(pool: &SqlitePool, tenant_id: &str, error: &str) {
    let _ =
        crate::backend::store::mark_conversation_search_index_unusable_sqlx(pool, tenant_id, error)
            .await;
}

impl AppService {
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
        rebuild_conversation_search_index_with_cancellation(
            self.pool(),
            &self.db_path,
            self.tenant_id(),
            cancellation,
        )
        .await
    }

    pub async fn get_conversation_search_index_status(
        &self,
    ) -> AppResult<ConversationSearchIndexStatus> {
        let state = crate::backend::store::load_or_create_conversation_search_index_state_sqlx(
            self.pool(),
            self.tenant_id(),
        )
        .await?;

        Ok(status_from_state(state))
    }

    /// 受控整代重建，走统一后台任务流水线（ADR-0017）。
    ///
    /// 启动期修复与用户显式重建共用它：整代重建要装载全租户语料并写一代新索引，
    /// 属于秒级长任务，不能裸跑在请求或裸 async 里。
    pub fn start_conversation_search_index_rebuild_task(
        &self,
    ) -> AppResult<
        crate::backend::infrastructure::tasks::TaskHandle<ConversationSearchIndexRebuildReport>,
    > {
        use crate::backend::infrastructure::tasks;

        let pipeline = tasks::PipelineDescriptor::builder()
            .stage(tasks::stages::PREPARE, "检查索引代际与写者租约")
            .stage(tasks::stages::PERSIST_INDEX, "装载并发布索引代际")
            .stage(tasks::stages::VERIFY, "校验索引可用性")
            .build();
        let spec = tasks::TaskSpec::new(
            tasks::TaskKind::SearchIndexRebuild,
            Some(format!("conversation-search-index:{}", self.tenant_id())),
        )
        .with_pipeline(pipeline)
        .with_title("重建会话搜索索引");

        let service = self.clone();
        self.spawn_pipeline_task(spec, move |cx| async move {
            {
                let stage = cx.enter_stage(tasks::stages::PREPARE);
                stage.progress(0, None, Some("检查索引代际与租约".to_string()));
            }
            let report = rebuild_conversation_search_index(
                service.pool(),
                &service.db_path,
                service.tenant_id(),
            )
            .await
            .map_err(|error| {
                crate::backend::infrastructure::error::InfraError::external(error.to_string())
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
    }

    /// 索引代际或语料口径落后时做一次受控整代重建。
    ///
    /// 判据只看"这一代索引是否还能对外服务"：模式代际/分词器/语料策略任一不一致，
    /// 或索引尚未追平已提交事实，就重建一代并原子发布。返回是否发生了重建。
    pub async fn ensure_conversation_search_index_current(&self) -> AppResult<bool> {
        let state = crate::backend::store::load_or_create_conversation_search_index_state_sqlx(
            self.pool(),
            self.tenant_id(),
        )
        .await?;
        self.spawn_index_storage_reclaim(state.active_generation.clone());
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

    /// 启动期收口：刷新归属标记，并在后台回收孤儿代际与漂移索引根目录。
    ///
    /// 为什么不 `await`：升级后首次启动可能要删除数十 GiB 的历史遗留孤儿代，
    /// 同步等待会把应用启动拖到秒级以上。回收是有界（单次最多
    /// [`MAX_INDEX_ROOT_SIBLINGS_PER_SWEEP`](crate::backend::infrastructure::search::conversation::gc::MAX_INDEX_ROOT_SIBLINGS_PER_SWEEP)
    /// 个兄弟目录）、幂等且不持有任何共享状态的纯文件系统动作，因此显式脱离
    /// 启动关键路径；失败只告警。
    fn spawn_index_storage_reclaim(&self, active_generation: Option<String>) {
        let db_path = self.db_path.clone();
        let db_path_for_metrics = db_path.clone();
        let tenant_id = self.tenant_id().to_string();
        let tenant_id_for_metrics = tenant_id.clone();
        let pool = self.pool().clone();
        let active_generation_for_metrics = active_generation.clone();
        tokio::spawn(async move {
            let result = tokio::task::spawn_blocking(move || {
                refresh_index_owner_marker(&db_path);
                let base = conversation_search_index_base(&db_path);
                let roots = reclaim_orphan_index_roots(&base, &db_path);
                let tenant_root = conversation_search_index_root(&db_path, &tenant_id);
                let generations = match active_generation.as_deref() {
                    Some(active) => cleanup_old_generations(&tenant_root, active),
                    None => cleanup_orphan_temporary_generations(
                        &tenant_root,
                        None,
                        std::time::SystemTime::now(),
                    ),
                };
                (roots, generations)
            })
            .await;
            match result {
                Ok((roots, generations)) => {
                    report_index_root_reclaim(&roots);
                    report_generation_cleanup("startup", &generations);
                    // 维护收口是刷新三口径指标的第三个入口：清理完孤儿代之后再度量，
                    // 投影记录的就是清理后的稳态，而不是清理前的历史遗留。
                    persist_index_disk_metrics(
                        &pool,
                        &db_path_for_metrics,
                        &tenant_id_for_metrics,
                        active_generation_for_metrics,
                    )
                    .await;
                }
                Err(error) => {
                    tracing::warn!(error = %error, "conversation search index storage reclaim aborted");
                }
            }
        });
    }
}

/// 在有界后台线程里收敛代际，避免在异步上下文里做可能长达数秒的目录遍历。
async fn cleanup_generations_async(
    root: std::path::PathBuf,
    active_generation: String,
) -> crate::backend::infrastructure::search::conversation::GenerationCleanupReport {
    tokio::task::spawn_blocking(move || cleanup_old_generations(&root, &active_generation))
        .await
        .unwrap_or_default()
}

/// 度量并持久化单个租户索引根目录的三口径磁盘指标（best-effort）。
///
/// # 为什么只能在这些地方调用
///
/// 度量需要遍历该租户的索引根目录，属于有界但非零成本的磁盘 I/O。本函数只服务于
/// 索引重建、增量推进与显式维护收口；状态读取接口
/// （[`AppService::get_conversation_search_index_status`]）必须只读持久化投影，
/// 严禁接上实时扫描，否则每次查状态都会拖慢 UI。
///
/// 度量或落库失败只告警，绝不让已经发布的索引代际因诊断信息失败而回滚。
async fn persist_index_disk_metrics(
    pool: &SqlitePool,
    db_path: &Path,
    tenant_id: &str,
    active_generation: Option<String>,
) -> Option<IndexDiskUsage> {
    let root = conversation_search_index_root(db_path, tenant_id);
    let usage = match tokio::task::spawn_blocking(move || {
        measure_index_disk_usage(&root, active_generation.as_deref(), None)
    })
    .await
    {
        Ok(Ok(usage)) => usage,
        Ok(Err(error)) => {
            tracing::warn!(
                error = %error,
                "cannot measure conversation search index disk usage"
            );
            return None;
        }
        Err(error) => {
            tracing::warn!(
                error = %error,
                "conversation search index disk usage measurement aborted"
            );
            return None;
        }
    };
    if let Err(error) = crate::backend::store::update_conversation_search_index_disk_metrics_sqlx(
        pool,
        tenant_id,
        usage.active_size_bytes,
        usage.total_disk_bytes,
        usage.orphan_generation_count,
    )
    .await
    {
        tracing::warn!(
            error = %error,
            "cannot persist conversation search index disk usage"
        );
    }
    Some(usage)
}

fn report_generation_cleanup(
    stage: &str,
    report: &crate::backend::infrastructure::search::conversation::GenerationCleanupReport,
) {
    if !report.removed_anything() {
        return;
    }
    tracing::info!(
        stage,
        removed_generations = report.removed_generations,
        removed_bytes = report.removed_bytes,
        protected_temporaries = report.protected_temporary_generations,
        retained_previous = report.retained_previous.as_deref().unwrap_or(""),
        "conversation search index generations reclaimed"
    );
}

fn report_index_root_reclaim(
    report: &crate::backend::infrastructure::search::conversation::IndexRootReclaimReport,
) {
    if !report.removed_anything() {
        return;
    }
    tracing::info!(
        removed_roots = report.removed_roots.len(),
        removed_bytes = report.removed_bytes,
        retained_roots = report.retained_roots,
        "drifted conversation search index roots reclaimed"
    );
}

/// 刷新哈希索引根目录的归属标记。
///
/// 标记只服务于后续漂移巡检，写入失败绝不能让索引重建失败。
fn refresh_index_owner_marker(db_path: &Path) {
    let owner_dir = index_root_owner_directory(db_path);
    if let Err(error) = write_index_owner_marker(&owner_dir, db_path, Utc::now()) {
        tracing::warn!(
            error = %error,
            owner_dir = %owner_dir.display(),
            "cannot write conversation search index owner marker"
        );
    }
}

fn status_from_state(
    state: crate::backend::store::ConversationSearchIndexState,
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
#[path = "conversation_search_tests.rs"]
mod tests;

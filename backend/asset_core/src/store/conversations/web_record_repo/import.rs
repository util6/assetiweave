use super::*;

pub async fn import_web_record_sessions_sqlx(
    pool: &SqlitePool,
    source: &ConversationStream,
    sessions: &[NormalizedConversationSession],
    dry_run: bool,
) -> StoreResult<ConversationImportResult> {
    let turn_count = sessions.iter().map(|session| session.turns.len()).sum();
    if dry_run {
        return Ok(ConversationImportResult {
            source_id: source.id.clone(),
            adapter_id: source.adapter_id.clone(),
            dry_run: true,
            sync_run_id: None,
            session_count: sessions.len(),
            skipped_session_count: 0,
            changed_session_count: 0,
            turn_count,
            warning_count: 0,
            warnings: Vec::new(),
            failed_session_count: 0,
            session_failures: Vec::new(),
            session_warnings: Vec::new(),
            status: crate::backend::domain::ConversationSyncStatus::Completed,
            succeeded_external_ids: Vec::new(),
        });
    }

    let now = Utc::now().to_rfc3339();
    let sync_run_id = stable_id("web-record-sync", &[&source.id, &now]);
    {
        let mut tx = crate::backend::store::begin_immediate(pool).await?;
        clear_legacy_conversation_records_for_source_sqlx_tx(&mut tx, &source.id).await?;
        tx.commit().await.map_err(StoreError::external)?;
    }

    let mut counters = WebRecordImportCounters::default();
    for batch in sessions.chunks(CONVERSATION_IMPORT_BATCH_SIZE) {
        let mut tx = crate::backend::store::begin_immediate(pool).await?;
        let batch_changed =
            import_web_record_batch_tx(&mut tx, source, batch, &now, &mut counters).await?;
        if batch_changed > 0 {
            crate::backend::store::bump_state_revision_sqlx(
                &mut tx,
                crate::backend::domain::StateDomain::Conversations,
            )
            .await?;
        }
        tx.commit().await.map_err(StoreError::external)?;
    }

    let mut tx = crate::backend::store::begin_immediate(pool).await?;
    crate::backend::store::record_conversation_sync_watermark_sqlx_tx(
        &mut tx,
        &source.id,
        &source.adapter_id,
        &now,
        "completed",
    )
    .await?;
    tx.commit().await.map_err(StoreError::external)?;

    Ok(build_web_record_import_result(
        source,
        sync_run_id,
        sessions,
        turn_count,
        counters,
    ))
}

/// 事务内网页会话入库（#410）。
///
/// 与 [`import_web_record_sessions_sqlx`] 语义等价，差别只有一处：全部写入都发生在
/// **调用方已经开启的 `BEGIN IMMEDIATE` 事务**里，因此调用方可以在同一个事务内
/// 额外推进 `accounts` 域修订——回滚的业务写不会留下任何 revision 变动。
///
/// 调用方负责 `commit` / `rollback`；本函数只推进 `conversations` 域修订
/// （恰好一次，与「一个逻辑写一次 bump」的约定一致）。
pub async fn import_web_record_sessions_sqlx_tx(
    tx: &mut Transaction<'_, Sqlite>,
    source: &ConversationStream,
    sessions: &[NormalizedConversationSession],
) -> StoreResult<ConversationImportResult> {
    let turn_count = sessions.iter().map(|session| session.turns.len()).sum();
    let now = Utc::now().to_rfc3339();
    let sync_run_id = stable_id("web-record-sync", &[&source.id, &now]);

    clear_legacy_conversation_records_for_source_sqlx_tx(tx, &source.id).await?;

    let mut counters = WebRecordImportCounters::default();
    let batch_changed =
        import_web_record_batch_tx(tx, source, sessions, &now, &mut counters).await?;
    if batch_changed > 0 {
        crate::backend::store::bump_state_revision_sqlx(
            tx,
            crate::backend::domain::StateDomain::Conversations,
        )
        .await?;
    }
    crate::backend::store::record_conversation_sync_watermark_sqlx_tx(
        tx,
        &source.id,
        &source.adapter_id,
        &now,
        "completed",
    )
    .await?;

    Ok(build_web_record_import_result(
        source,
        sync_run_id,
        sessions,
        turn_count,
        counters,
    ))
}

#[derive(Default)]
struct WebRecordImportCounters {
    warning_count: usize,
    skipped_session_count: usize,
    changed_session_count: usize,
}

async fn import_web_record_batch_tx(
    tx: &mut Transaction<'_, Sqlite>,
    source: &ConversationStream,
    batch: &[NormalizedConversationSession],
    now: &str,
    counters: &mut WebRecordImportCounters,
) -> StoreResult<usize> {
    let mut batch_changed = 0usize;
    for normalized in batch {
        let session = web_record_session_from_normalized(source, normalized, now);
        if web_record_session_is_unchanged_sqlx_tx(tx, &session).await? {
            counters.skipped_session_count += 1;
            continue;
        }
        counters.warning_count += normalized
            .turns
            .iter()
            .filter(|turn| turn.prompt.trim().is_empty())
            .count();
        let prepared = prepare_session_snapshot(
            ConversationRecordKind::Web,
            &source.id,
            &session.id,
            &session.adapter_id,
            None,
            session.started_at.as_deref(),
            session.updated_at.as_deref(),
            &normalized.turns,
            now,
        );
        upsert_web_record_session_sqlx_tx(tx, &session).await?;
        replace_session_snapshot_sqlx_tx(tx, ConversationRecordKind::Web, &session, &prepared)
            .await?;
        counters.changed_session_count += 1;
        batch_changed += 1;
    }
    Ok(batch_changed)
}

fn build_web_record_import_result(
    source: &ConversationStream,
    sync_run_id: String,
    sessions: &[NormalizedConversationSession],
    turn_count: usize,
    counters: WebRecordImportCounters,
) -> ConversationImportResult {
    ConversationImportResult {
        source_id: source.id.clone(),
        adapter_id: source.adapter_id.clone(),
        dry_run: false,
        sync_run_id: Some(sync_run_id),
        session_count: sessions.len(),
        skipped_session_count: counters.skipped_session_count,
        changed_session_count: counters.changed_session_count,
        turn_count,
        warning_count: counters.warning_count,
        warnings: Vec::new(),
        failed_session_count: 0,
        session_failures: Vec::new(),
        session_warnings: Vec::new(),
        status: crate::backend::domain::ConversationSyncStatus::Completed,
        succeeded_external_ids: sessions.iter().map(|s| s.external_id.clone()).collect(),
    }
}

/// Web 记录会话是否未发生变化：同样只比较不透明版本令牌。
pub async fn web_record_session_is_unchanged_sqlx_tx(
    tx: &mut Transaction<'_, Sqlite>,
    session: &ConversationSession,
) -> StoreResult<bool> {
    let Some(discovered) = session.source_fingerprint.as_deref() else {
        return Ok(false);
    };
    let (session_id, _) = crate::backend::domain::conversations::id::split_session_id_for_storage(
        &session.id,
        &session.source_id,
        &session.external_id,
    );
    let stored: Option<Option<String>> = sqlx::query_scalar(
        r#"
        SELECT source_fingerprint
        FROM web_record_sessions
        WHERE session_id = ?1
        "#,
    )
    .bind(session_id.as_slice())
    .fetch_optional(&mut **tx)
    .await
    .map_err(StoreError::external)?;

    Ok(stored.flatten().as_deref() == Some(discovered))
}

pub async fn upsert_web_record_session_sqlx_tx(
    tx: &mut Transaction<'_, Sqlite>,
    session: &ConversationSession,
) -> StoreResult<()> {
    let (session_id, id_hash_tail) =
        crate::backend::domain::conversations::id::split_session_id_for_storage(
            &session.id,
            &session.source_id,
            &session.external_id,
        );
    sqlx::query(
        r#"
        INSERT INTO web_record_sessions (
            session_id, id_hash_tail, source_id, adapter_id, external_id, title, started_at,
            updated_at, source_locator, source_fingerprint, missing, created_at, imported_at
        )
        VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)
        ON CONFLICT(source_id, external_id) DO UPDATE SET
            adapter_id = excluded.adapter_id,
            title = excluded.title,
            started_at = excluded.started_at,
            updated_at = excluded.updated_at,
            source_locator = excluded.source_locator,
            source_fingerprint = excluded.source_fingerprint,
            missing = 0,
            imported_at = excluded.imported_at
        "#,
    )
    .bind(session_id.as_slice())
    .bind(id_hash_tail.as_slice())
    .bind(&session.source_id)
    .bind(&session.adapter_id)
    .bind(&session.external_id)
    .bind(&session.title)
    .bind(&session.started_at)
    .bind(&session.updated_at)
    .bind(&session.source_locator)
    .bind(&session.source_fingerprint)
    .bind(if session.missing { 1_i64 } else { 0_i64 })
    .bind(&session.created_at)
    .bind(&session.imported_at)
    .execute(&mut **tx)
    .await
    .map_err(StoreError::external)?;
    Ok(())
}

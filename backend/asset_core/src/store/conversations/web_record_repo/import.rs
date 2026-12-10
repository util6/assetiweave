use super::*;

pub async fn import_web_record_sessions_sqlx(
    pool: &SqlitePool,
    tenant_id: &str,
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
        clear_legacy_conversation_records_for_source_sqlx_tx(&mut tx, tenant_id, &source.id)
            .await?;
        tx.commit().await.map_err(StoreError::external)?;
    }

    let mut warning_count = 0usize;
    let mut skipped_session_count = 0usize;
    let mut changed_session_count = 0usize;
    for batch in sessions.chunks(CONVERSATION_IMPORT_BATCH_SIZE) {
        let mut tx = crate::backend::store::begin_immediate(pool).await?;
        let mut batch_changed = 0usize;
        for normalized in batch {
            let session = web_record_session_from_normalized(source, normalized, &now);
            if web_record_session_is_unchanged_sqlx_tx(&mut tx, tenant_id, &session).await? {
                skipped_session_count += 1;
                continue;
            }
            warning_count += normalized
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
                &now,
            );
            upsert_web_record_session_sqlx_tx(&mut tx, tenant_id, &session).await?;
            replace_session_snapshot_sqlx_tx(
                &mut tx,
                tenant_id,
                ConversationRecordKind::Web,
                &session,
                &prepared,
            )
            .await?;
            changed_session_count += 1;
            batch_changed += 1;
        }
        if batch_changed > 0 {
            crate::backend::store::bump_state_revision_sqlx(
                &mut tx,
                tenant_id,
                crate::backend::domain::StateDomain::Conversations,
            )
            .await?;
        }
        tx.commit().await.map_err(StoreError::external)?;
    }

    let mut tx = crate::backend::store::begin_immediate(pool).await?;
    crate::backend::store::record_conversation_sync_watermark_sqlx_tx(
        &mut tx,
        tenant_id,
        &source.id,
        &source.adapter_id,
        &now,
        "completed",
    )
    .await?;
    tx.commit().await.map_err(StoreError::external)?;

    Ok(ConversationImportResult {
        source_id: source.id.clone(),
        adapter_id: source.adapter_id.clone(),
        dry_run: false,
        sync_run_id: Some(sync_run_id),
        session_count: sessions.len(),
        skipped_session_count,
        changed_session_count,
        turn_count,
        warning_count,
        warnings: Vec::new(),
        failed_session_count: 0,
        session_failures: Vec::new(),
        session_warnings: Vec::new(),
        status: crate::backend::domain::ConversationSyncStatus::Completed,
        succeeded_external_ids: sessions.iter().map(|s| s.external_id.clone()).collect(),
    })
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
    tenant_id: &str,
    source: &ConversationStream,
    sessions: &[NormalizedConversationSession],
) -> StoreResult<ConversationImportResult> {
    let turn_count = sessions.iter().map(|session| session.turns.len()).sum();
    let now = Utc::now().to_rfc3339();
    let sync_run_id = stable_id("web-record-sync", &[&source.id, &now]);

    clear_legacy_conversation_records_for_source_sqlx_tx(tx, tenant_id, &source.id).await?;

    let mut warning_count = 0usize;
    let mut skipped_session_count = 0usize;
    let mut changed_session_count = 0usize;
    for normalized in sessions {
        let session = web_record_session_from_normalized(source, normalized, &now);
        if web_record_session_is_unchanged_sqlx_tx(tx, tenant_id, &session).await? {
            skipped_session_count += 1;
            continue;
        }
        warning_count += normalized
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
            &now,
        );
        upsert_web_record_session_sqlx_tx(tx, tenant_id, &session).await?;
        replace_session_snapshot_sqlx_tx(
            tx,
            tenant_id,
            ConversationRecordKind::Web,
            &session,
            &prepared,
        )
        .await?;
        changed_session_count += 1;
    }
    if changed_session_count > 0 {
        crate::backend::store::bump_state_revision_sqlx(
            tx,
            tenant_id,
            crate::backend::domain::StateDomain::Conversations,
        )
        .await?;
    }
    crate::backend::store::record_conversation_sync_watermark_sqlx_tx(
        tx,
        tenant_id,
        &source.id,
        &source.adapter_id,
        &now,
        "completed",
    )
    .await?;

    Ok(ConversationImportResult {
        source_id: source.id.clone(),
        adapter_id: source.adapter_id.clone(),
        dry_run: false,
        sync_run_id: Some(sync_run_id),
        session_count: sessions.len(),
        skipped_session_count,
        changed_session_count,
        turn_count,
        warning_count,
        warnings: Vec::new(),
        failed_session_count: 0,
        session_failures: Vec::new(),
        session_warnings: Vec::new(),
        status: crate::backend::domain::ConversationSyncStatus::Completed,
        succeeded_external_ids: sessions.iter().map(|s| s.external_id.clone()).collect(),
    })
}

/// Web 记录会话是否未发生变化：同样只比较不透明版本令牌。
pub async fn web_record_session_is_unchanged_sqlx_tx(
    tx: &mut Transaction<'_, Sqlite>,
    tenant_id: &str,
    session: &ConversationSession,
) -> StoreResult<bool> {
    let Some(discovered) = session.source_fingerprint.as_deref() else {
        return Ok(false);
    };
    let stored: Option<Option<String>> = sqlx::query_scalar(
        r#"
        SELECT source_fingerprint
        FROM web_record_sessions
        WHERE tenant_id = ?1 AND id = ?2
        "#,
    )
    .bind(tenant_id)
    .bind(&session.id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(StoreError::external)?;

    Ok(stored.flatten().as_deref() == Some(discovered))
}

pub async fn upsert_web_record_session_sqlx_tx(
    tx: &mut Transaction<'_, Sqlite>,
    tenant_id: &str,
    session: &ConversationSession,
) -> StoreResult<()> {
    sqlx::query(
        r#"
        INSERT INTO web_record_sessions (
            tenant_id, id, source_id, adapter_id, external_id, title, started_at,
            updated_at, source_locator, source_fingerprint, missing, created_at, imported_at
        )
        VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)
        ON CONFLICT(tenant_id, source_id, external_id) DO UPDATE SET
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
    .bind(tenant_id)
    .bind(&session.id)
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

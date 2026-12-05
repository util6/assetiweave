use super::import_prune::*;
use super::import_single::*;
use super::*;

#[allow(clippy::too_many_arguments)]
pub async fn import_conversation_sessions_advanced_sqlx(
    pool: &SqlitePool,
    tenant_id: &str,
    source: &ConversationStream,
    sessions: &[NormalizedConversationSession],
    discovered_external_ids: Option<&BTreeSet<String>>,
    mut session_failures: Vec<crate::backend::domain::SessionSyncFailure>,
    session_warnings: Vec<crate::backend::domain::SessionSyncWarning>,
    adapter_content_hash: Option<&str>,
    card_contract_version: Option<u32>,
    payload_policy_version: u32,
    projection_version: Option<u32>,
    sync_mode: crate::backend::domain::ConversationSyncMode,
    dry_run: bool,
    cancellation: Option<&tokio_util::sync::CancellationToken>,
    on_progress: &mut impl FnMut(usize, usize),
) -> StoreResult<ConversationImportResult> {
    ensure_sync_import_active(cancellation)?;
    on_progress(0, sessions.len());
    ensure_sync_import_active(cancellation)?;
    let turn_count = sessions.iter().map(|session| session.turns.len()).sum();
    let initial_failed_count = session_failures.len();
    if dry_run {
        on_progress(sessions.len(), sessions.len());
        ensure_sync_import_active(cancellation)?;
        let status = if !session_failures.is_empty() {
            if !sessions.is_empty() {
                ConversationSyncStatus::PartialSuccess
            } else {
                ConversationSyncStatus::Failed
            }
        } else {
            ConversationSyncStatus::Completed
        };
        return Ok(ConversationImportResult {
            source_id: source.id.clone(),
            adapter_id: source.adapter_id.clone(),
            dry_run: true,
            sync_run_id: None,
            session_count: sessions.len() + initial_failed_count,
            skipped_session_count: 0,
            changed_session_count: 0,
            failed_session_count: initial_failed_count,
            turn_count,
            warning_count: session_warnings.len(),
            warnings: session_warnings.iter().map(|w| w.message.clone()).collect(),
            session_failures,
            session_warnings,
            status,
            succeeded_external_ids: Vec::new(),
        });
    }

    let now = Utc::now().to_rfc3339();

    // #347：解析契约的比对只认游标表，旧表列仅为兼容读取面而镜像回写。
    let stored_contract = load_conversation_sync_cursor_sqlx(pool, tenant_id, &source.id).await?;
    let (stored_card_contract_version, stored_payload_policy_version, stored_projection_version) =
        match stored_contract {
            Some(cursor) => (
                cursor.synced_card_contract_version,
                cursor.synced_payload_policy_version,
                cursor.synced_projection_version,
            ),
            None => (None, None, None),
        };
    let contract_drifted = stored_payload_policy_version != Some(i64::from(payload_policy_version))
        || stored_card_contract_version != card_contract_version.map(i64::from)
        || stored_projection_version != projection_version.map(i64::from);
    // 全量同步或语义版本（payload_policy / card_contract / projection）变更时强制重解析；
    // 纯脚本字节 Hash 变化不强制重解析未变动会话。
    let force_reparse = matches!(
        sync_mode,
        crate::backend::domain::ConversationSyncMode::Full
    ) || contract_drifted;
    let sync_run_id = stable_id("conversation-sync", &[&source.id, &now]);
    let mut skipped_session_count = 0usize;
    let mut changed_session_count = 0usize;

    // 读取阶段失败的会话直接清空版本指纹，这是下一轮差集重新纳入它们的唯一信号
    for failure in &session_failures {
        let _ = record_conversation_session_failure_sqlx(
            pool,
            tenant_id,
            &source.id,
            "session",
            &failure.session_external_id,
        )
        .await;
    }

    // 本轮"发现到"的会话集合 = 发现阶段的描述符 + 本批真正读回来的会话。
    //
    // 内联子代理会话只会随父会话的定向读取返回，从不单独出现在描述符里；只看描述符
    // 会把它们全部误判为源端消失。两者取并集才能表达"这一轮确实见过它"。
    let mut incoming_session_ids = discovered_external_ids
        .map(|external_ids| {
            external_ids
                .iter()
                .map(|external_id| stable_id("conversation-session", &[&source.id, external_id]))
                .collect::<BTreeSet<_>>()
        })
        .unwrap_or_default();
    for session in sessions {
        incoming_session_ids.insert(stable_id(
            "conversation-session",
            &[&source.id, &session.external_id],
        ));
    }
    for failure in &session_failures {
        incoming_session_ids.insert(stable_id(
            "conversation-session",
            &[&source.id, &failure.session_external_id],
        ));
    }

    let mut completed_session_count = 0;
    let mut all_changed_session_ids = Vec::new();
    let mut succeeded_external_ids = Vec::new();
    const SESSION_IMPORT_BATCH_SIZE: usize = 25;

    for chunk in sessions.chunks(SESSION_IMPORT_BATCH_SIZE) {
        ensure_sync_import_active(cancellation)?;

        // 优先尝试以批量事务导入当前批次，减少 SQLite 写锁争抢与频繁磁盘 fsync
        let mut batch_success = false;
        if let Ok(mut batch_tx) = begin_immediate_with_retry(pool, 8).await {
            let mut chunk_changed = Vec::new();
            let mut chunk_skipped = 0usize;
            let mut chunk_ok = true;

            for normalized in chunk {
                let session = conversation_session_from_normalized(source, normalized, &now);
                if is_droppable_internal_session(normalized, &session) {
                    chunk_skipped += 1;
                    continue;
                }
                match import_single_session_sqlx_tx(
                    &mut batch_tx,
                    tenant_id,
                    source,
                    normalized,
                    &session,
                    &now,
                    &sync_run_id,
                    force_reparse,
                )
                .await
                {
                    Ok(Some(changed_id)) => {
                        chunk_changed.push(changed_id);
                    }
                    Ok(None) => {
                        chunk_skipped += 1;
                    }
                    Err(_) => {
                        chunk_ok = false;
                        break;
                    }
                }
            }

            if chunk_ok
                && !chunk_changed.is_empty()
                && crate::backend::store::bump_state_revision_sqlx(
                    &mut batch_tx,
                    tenant_id,
                    crate::backend::domain::StateDomain::Conversations,
                )
                .await
                .is_err()
            {
                chunk_ok = false;
            }

            if chunk_ok && batch_tx.commit().await.is_ok() {
                batch_success = true;
                changed_session_count += chunk_changed.len();
                skipped_session_count += chunk_skipped;
                all_changed_session_ids.extend(chunk_changed);
                for normalized in chunk {
                    succeeded_external_ids.push(normalized.external_id.clone());
                }
                completed_session_count += chunk.len();
                on_progress(completed_session_count, sessions.len());
                tokio::task::yield_now().await;
            }
        }

        // 若批量事务失败（如遇到异常数据），平滑回滚并降级为逐条事务处理，确保精确定位故障并隔离错误
        if !batch_success {
            for normalized in chunk {
                ensure_sync_import_active(cancellation)?;
                let session = conversation_session_from_normalized(source, normalized, &now);
                if is_droppable_internal_session(normalized, &session) {
                    skipped_session_count += 1;
                    succeeded_external_ids.push(normalized.external_id.clone());
                    completed_session_count += 1;
                    on_progress(completed_session_count, sessions.len());
                    continue;
                }
                let mut tx = match begin_immediate_with_retry(pool, 8).await {
                    Ok(tx) => tx,
                    Err(err) => {
                        let sanitized = sanitize_store_sync_error_message(&err.to_string());
                        session_failures.push(crate::backend::domain::SessionSyncFailure {
                            session_external_id: normalized.external_id.clone(),
                            stage: "storage".to_string(),
                            error_code: "transaction_begin_failed".to_string(),
                            error_message: sanitized.clone(),
                            retryable: true,
                        });
                        let _ = record_conversation_session_failure_sqlx(
                            pool,
                            tenant_id,
                            &source.id,
                            "session",
                            &normalized.external_id,
                        )
                        .await;
                        completed_session_count += 1;
                        on_progress(completed_session_count, sessions.len());
                        continue;
                    }
                };

                let session_res = import_single_session_sqlx_tx(
                    &mut tx,
                    tenant_id,
                    source,
                    normalized,
                    &session,
                    &now,
                    &sync_run_id,
                    force_reparse,
                )
                .await;

                match session_res {
                    Ok(changed_opt) => {
                        let bump_res = if changed_opt.is_some() {
                            crate::backend::store::bump_state_revision_sqlx(
                                &mut tx,
                                tenant_id,
                                crate::backend::domain::StateDomain::Conversations,
                            )
                            .await
                        } else {
                            Ok(0)
                        };
                        let commit_res = match bump_res {
                            Ok(_) => tx.commit().await.map_err(StoreError::external),
                            Err(err) => Err(err),
                        };
                        if let Err(err) = commit_res {
                            let sanitized = sanitize_store_sync_error_message(&err.to_string());
                            session_failures.push(crate::backend::domain::SessionSyncFailure {
                                session_external_id: normalized.external_id.clone(),
                                stage: "storage".to_string(),
                                error_code: "transaction_commit_failed".to_string(),
                                error_message: sanitized.clone(),
                                retryable: true,
                            });
                        } else {
                            succeeded_external_ids.push(normalized.external_id.clone());
                            match changed_opt {
                                Some(changed_id) => {
                                    changed_session_count += 1;
                                    all_changed_session_ids.push(changed_id);
                                }
                                None => {
                                    skipped_session_count += 1;
                                }
                            }
                        }
                    }
                    Err(err) => {
                        let err_str = err.to_string();
                        let sanitized = sanitize_store_sync_error_message(&err_str);
                        session_failures.push(crate::backend::domain::SessionSyncFailure {
                            session_external_id: session.external_id.clone(),
                            stage: "storage".to_string(),
                            error_code: "storage_error".to_string(),
                            error_message: sanitized.clone(),
                            retryable: true,
                        });
                        let _ = record_conversation_session_failure_sqlx(
                            pool,
                            tenant_id,
                            &source.id,
                            "session",
                            &session.external_id,
                        )
                        .await;
                    }
                }
                completed_session_count += 1;
                on_progress(completed_session_count, sessions.len());
            }
        }
    }

    let is_cancelled = cancellation.is_some_and(tokio_util::sync::CancellationToken::is_cancelled);

    // 冷热分离（ADR-0023）：缺失 / 复活对账是显式全量同步与完整性体检才做的低频维护，
    // 日常增量严禁为"揪出谁被删了"去枚举全盘。取消时同样不执行，避免把未处理会话误判为 missing。
    let missing_or_restored_session_ids =
        if !is_cancelled && sync_mode.reconciles_missing_sessions() {
            let mut tx = begin_immediate_with_retry(pool, 8).await?;
            let missing_ids = mark_missing_conversation_sessions_sqlx_tx(
                &mut tx,
                tenant_id,
                &source.id,
                &incoming_session_ids,
                &sync_run_id,
                &now,
            )
            .await?;
            if !missing_ids.is_empty() {
                crate::backend::store::bump_state_revision_sqlx(
                    &mut tx,
                    tenant_id,
                    crate::backend::domain::StateDomain::Conversations,
                )
                .await?;
            }
            tx.commit().await.map_err(StoreError::external)?;
            missing_ids
        } else {
            Vec::new()
        };

    let total_failed = session_failures.len();
    let status = if is_cancelled {
        ConversationSyncStatus::Cancelled
    } else if total_failed > 0 {
        if changed_session_count > 0 || skipped_session_count > 0 {
            ConversationSyncStatus::PartialSuccess
        } else {
            ConversationSyncStatus::Failed
        }
    } else {
        ConversationSyncStatus::Completed
    };

    let status_str = match status {
        ConversationSyncStatus::Completed => "completed",
        ConversationSyncStatus::PartialSuccess => "partial_success",
        ConversationSyncStatus::Failed => "failed",
        ConversationSyncStatus::Cancelled => "cancelled",
        ConversationSyncStatus::Running => "running",
    };

    let _error_summary = if total_failed > 0 {
        Some(format!("{total_failed} session(s) failed during sync"))
    } else {
        None
    };

    // 收尾事务同样要抗锁竞争：派生索引维护是并发的旁路写入，不能让它把一次已经
    // 成功入库的同步判成失败。
    let mut final_tx = begin_immediate_with_retry(pool, 8).await?;
    record_conversation_sync_completion_sqlx_tx(
        &mut final_tx,
        ConversationStreamRef::new(tenant_id, &source.id, &source.adapter_id),
        &now,
        status_str,
        ConversationSyncContract {
            adapter_content_hash,
            card_contract_version,
            payload_policy_version,
            projection_version,
        },
    )
    .await?;

    if !all_changed_session_ids.is_empty() || !missing_or_restored_session_ids.is_empty() {
        let revision =
            super::bump_conversation_search_source_revision_sqlx_tx(&mut final_tx, tenant_id)
                .await?;
        let mut affected = all_changed_session_ids;
        affected.extend(missing_or_restored_session_ids);
        crate::backend::store::append_outbox_event_sqlx_tx(
            &mut final_tx,
            &DomainEvent::conversation_source_committed(
                tenant_id,
                &sync_run_id,
                &source.id,
                revision,
                affected,
            ),
        )
        .await?;
    }
    final_tx.commit().await.map_err(StoreError::external)?;

    let string_warnings = session_warnings.iter().map(|w| w.message.clone()).collect();
    Ok(ConversationImportResult {
        source_id: source.id.clone(),
        adapter_id: source.adapter_id.clone(),
        dry_run: false,
        sync_run_id: Some(sync_run_id),
        session_count: sessions.len() + initial_failed_count,
        skipped_session_count,
        changed_session_count,
        failed_session_count: total_failed,
        turn_count,
        warning_count: session_warnings.len(),
        warnings: string_warnings,
        session_failures,
        session_warnings,
        status,
        succeeded_external_ids,
    })
}

fn sanitize_store_sync_error_message(message: &str) -> String {
    let mut home_paths = Vec::new();
    let home = std::env::var("HOME").ok();
    let userprofile = std::env::var("USERPROFILE").ok();
    if let Some(h) = home.as_deref() {
        home_paths.push(h);
    }
    if let Some(u) = userprofile.as_deref() {
        home_paths.push(u);
    }
    crate::backend::domain::sanitize_sync_error_message(message, &home_paths)
}

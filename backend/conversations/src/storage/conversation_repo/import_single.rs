use super::*;
use crate::maintenance::cleanup_repo::conversation_cleanup_tombstone_exists_sqlx_tx;
use crate::storage::snapshot::{
    load_existing_session_snapshot_sqlx_tx, prepare_session_snapshot, preserve_qa_and_translations,
};
use crate::storage::snapshot_incremental::{
    apply_incremental_session_snapshot_sqlx_tx, compute_incremental_turn_diff,
};

#[allow(clippy::too_many_arguments)]
pub(super) async fn import_single_session_sqlx_tx(
    conn: &mut sqlx::SqliteConnection,
    source: &ConversationStream,
    normalized: &NormalizedConversationSession,
    session: &ConversationSession,
    now: &str,
    _sync_run_id: &str,
    // 载荷解析策略版本发生上移、契约变化或 Full 同步时，源文件指纹不会变化，
    // 仅靠会话级 unchanged 判定会跳过存量会话，此时强制重解析并写回新结构。
    force_reparse: bool,
) -> StoreResult<Option<String>> {
    let mut effective_session;
    let session = match crate::sync::birth_certificates::get_birth_certificate_tx(
        &mut *conn,
        &source.adapter_id,
        &normalized.external_id,
    )
    .await?
    {
        Some(cert)
            if cert.disposition == crate::sync::birth_certificates::BIRTH_DISPOSITION_DROP =>
        {
            return Ok(None);
        }
        Some(cert) => {
            effective_session = session.clone();
            crate::sync::birth_certificates::apply_birth_certificate_to_session(
                &mut effective_session,
                &cert,
            );
            &effective_session
        }
        None => session,
    };
    if is_droppable_internal_session(normalized, session) {
        return Ok(None);
    }
    // 人工清理过的会话不再复活：墓碑与删除同事务落库，这里只读判定。
    if conversation_cleanup_tombstone_exists_sqlx_tx(
        &mut *conn,
        &source.id,
        &normalized.external_id,
    )
    .await?
    {
        return Ok(None);
    }
    if !force_reparse && conversation_session_is_unchanged_sqlx_tx(&mut *conn, session).await? {
        return Ok(None);
    }

    let (existing_source_fp, existing_turns) = load_existing_session_snapshot_sqlx_tx(
        &mut *conn,
        ConversationRecordKind::Session,
        &session.id,
    )
    .await?;

    let mut prepared = prepare_session_snapshot(
        ConversationRecordKind::Session,
        &source.id,
        &session.id,
        &session.adapter_id,
        normalized.execution_origin.as_deref(),
        session.user_visible,
        session.started_at.as_deref(),
        session.updated_at.as_deref(),
        &normalized.turns,
        now,
    );
    preserve_qa_and_translations(
        existing_source_fp.as_deref(),
        session.source_fingerprint.as_deref(),
        force_reparse,
        &existing_turns,
        &mut prepared,
    );
    let (sid_bytes, _) = crate::model::id::split_session_id_for_storage(
        &session.id,
        &source.id,
        &session.external_id,
    );
    let force_reparse_invocations = (session.user_visible && force_reparse).then(|| {
        let mut all_invocations = Vec::new();
        for entry in &prepared {
            all_invocations.extend(
                crate::storage::skill_invocations::prepare_turn_skill_invocations(
                    sid_bytes,
                    entry.turn.turn_index,
                    &entry.turn.prompt,
                    &entry.skill_mentions,
                ),
            );
        }
        all_invocations
    });
    let diff =
        compute_incremental_turn_diff(ConversationRecordKind::Session, &existing_turns, prepared);

    upsert_conversation_session_sqlx_tx(&mut *conn, session).await?;
    apply_incremental_session_snapshot_sqlx_tx(&mut *conn, ConversationRecordKind::Session, &diff)
        .await?;
    if !session.user_visible {
        crate::storage::skill_invocations::delete_session_skill_invocations_tx(
            &mut *conn, sid_bytes,
        )
        .await?;
    } else if let Some(all_invocations) = force_reparse_invocations {
        crate::storage::skill_invocations::replace_session_skill_invocations_tx(
            &mut *conn,
            sid_bytes,
            &all_invocations,
        )
        .await?;
    }

    let last_cwd = derive_session_last_cwd(&normalized.turns);
    update_conversation_session_last_cwd_sqlx_tx(&mut *conn, &session.id, last_cwd.as_deref())
        .await?;

    Ok(Some(session.id.clone()))
}

use super::*;
use crate::backend::application::AppService;
use crate::backend::domain::conversations::{
    ConversationAdapter, ConversationAdapterKind, ConversationAdapterTrustState,
    ConversationPartKind, ConversationPartRole, ConversationSourceKind, ConversationStream,
    ConversationSyncMode, NormalizedConversationPart, NormalizedConversationSession,
    NormalizedConversationTurn,
};
use crate::backend::store::conversations::conversation_repo::{
    import_conversation_sessions_advanced_with_pools_sqlx, upsert_conversation_adapter_sqlx,
};
use crate::backend::store::database_pool::{
    begin_immediate, begin_read_snapshot, open_migrated_database, DatabasePoolProfile,
};
use crate::backend::store::state_revisions::load_state_revisions_sqlx;
use std::time::{Duration, Instant};

fn temp_db_path(label: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!(
        "assetiweave-snap-inc-{label}-{}.db",
        uuid::Uuid::new_v4()
    ))
}

fn cleanup_db(path: &std::path::Path) {
    let _ = std::fs::remove_file(path);
    let _ = std::fs::remove_file(path.with_extension("db-wal"));
    let _ = std::fs::remove_file(path.with_extension("db-shm"));
}

fn sample_adapter() -> ConversationAdapter {
    ConversationAdapter {
        id: "inc-adapter".to_string(),
        name: "Incremental Test".to_string(),
        kind: ConversationAdapterKind::External,
        version: "1.0.0".to_string(),
        enabled: true,
        manifest_path: None,
        executable_path: None,
        content_hash: None,
        trusted_hash: None,
        trust_state: ConversationAdapterTrustState::Trusted,
        protocol_version: None,
        capabilities: vec!["conversations.read".to_string()],
        input_kinds: vec![ConversationSourceKind::Directory],
        card_contract_version: None,
        card_kinds: Vec::new(),
        projection_version: None,
        app_kind: None,
        created_at: "2026-12-20T00:00:00Z".to_string(),
        updated_at: "2026-12-20T00:00:00Z".to_string(),
    }
}

fn sample_stream() -> ConversationStream {
    ConversationStream {
        id: "inc-stream".to_string(),
        adapter_id: "inc-adapter".to_string(),
        name: "Incremental Stream".to_string(),
        kind: ConversationSourceKind::Directory,
        location: "/tmp/inc".to_string(),
        config_json: None,
        created_at: "2026-12-20T00:00:00Z".to_string(),
        updated_at: "2026-12-20T00:00:00Z".to_string(),
    }
}

fn make_turn(index: i64, label: &str) -> NormalizedConversationTurn {
    NormalizedConversationTurn {
        external_id: None,
        parent_external_id: None,
        turn_index: index,
        prompt: format!("Prompt {index}: {label}"),
        title: None,
        started_at: Some(format!("2026-12-20T00:{:02}:00Z", index % 60)),
        ended_at: None,
        model: Some("gpt-test".to_string()),
        turn_kind: None,
        agent_role: None,
        prompt_kind: None,
        prompt_tag: None,
        usage: None,
        parts: vec![
            NormalizedConversationPart {
                role: ConversationPartRole::Tool,
                kind: ConversationPartKind::Command,
                text: Some(format!("cmd-{index}")),
                language: None,
                command: Some(format!("echo {index} {label}")),
                cwd: None,
                status: Some("ok".to_string()),
                exit_code: Some(0),
                command_label: Some("echo".to_string()),
                source_execution_id: None,
                content_card: None,
                metadata_json: None,
            },
            NormalizedConversationPart {
                role: ConversationPartRole::Assistant,
                kind: ConversationPartKind::Text,
                text: Some(format!("Answer {index}: {label}")),
                language: None,
                command: None,
                cwd: None,
                status: None,
                exit_code: None,
                command_label: None,
                source_execution_id: None,
                content_card: None,
                metadata_json: None,
            },
        ],
    }
}

fn make_session(
    ext: &str,
    fp: &str,
    turns: Vec<NormalizedConversationTurn>,
) -> NormalizedConversationSession {
    NormalizedConversationSession {
        external_id: ext.to_string(),
        title: Some(format!("Session {ext}")),
        project_path: None,
        started_at: Some("2026-12-20T00:00:00Z".to_string()),
        updated_at: Some("2026-12-20T01:00:00Z".to_string()),
        source_locator: None,
        source_fingerprint: Some(fp.to_string()),
        execution_origin: None,
        execution_purpose: None,
        user_visible: Some(true),
        turns,
    }
}

async fn install_mutation_audit_triggers(pool: &SqlitePool) {
    sqlx::query("CREATE TABLE _audit_events (tbl TEXT NOT NULL, op TEXT NOT NULL, turn_idx INTEGER, turn_id TEXT)")
        .execute(pool)
        .await
        .expect("create audit table");
    sqlx::query(
        "CREATE TRIGGER _trg_turn_del BEFORE DELETE ON conversation_turns \
         BEGIN INSERT INTO _audit_events VALUES ('turns', 'DELETE', OLD.turn_index, hex(OLD.id_key)); END",
    )
    .execute(pool)
    .await
    .expect("create turn del trigger");
    sqlx::query(
        "CREATE TRIGGER _trg_turn_upd BEFORE UPDATE ON conversation_turns \
         BEGIN INSERT INTO _audit_events VALUES ('turns', 'UPDATE', OLD.turn_index, hex(OLD.id_key)); END",
    )
    .execute(pool)
    .await
    .expect("create turn upd trigger");
    sqlx::query(
        "CREATE TRIGGER _trg_part_del BEFORE DELETE ON conversation_part_index \
         BEGIN INSERT INTO _audit_events VALUES ('parts', 'DELETE', OLD.turn_index, hex(OLD.id_key)); END",
    )
    .execute(pool)
    .await
    .expect("create part del trigger");
    sqlx::query(
        "CREATE TRIGGER _trg_part_upd BEFORE UPDATE ON conversation_part_index \
         BEGIN INSERT INTO _audit_events VALUES ('parts', 'UPDATE', OLD.turn_index, hex(OLD.id_key)); END",
    )
    .execute(pool)
    .await
    .expect("create part upd trigger");
}

#[tokio::test]
async fn appending_turn_21_issues_zero_deletes_and_zero_updates_on_turns_0_to_19() {
    let db_path = temp_db_path("append-20-21");
    let db = open_migrated_database(&db_path, DatabasePoolProfile::ResidentHost)
        .await
        .expect("open db");
    let wpool = db.write_pool().expect("write pool");
    let rpool = db.read_pool();
    upsert_conversation_adapter_sqlx(wpool, &sample_adapter())
        .await
        .expect("upsert adapter");
    let source = sample_stream();

    let turns_20: Vec<_> = (0..20).map(|i| make_turn(i, "v1")).collect();
    import_conversation_sessions_advanced_with_pools_sqlx(
        rpool,
        wpool,
        &source,
        &[make_session("s-20", "fp-20", turns_20.clone())],
        None,
        Vec::new(),
        Vec::new(),
        None,
        None,
        1,
        None,
        ConversationSyncMode::Incremental,
        false,
        None,
        &mut |_, _| {},
    )
    .await
    .expect("import 20 turns");

    install_mutation_audit_triggers(wpool).await;

    let mut turns_21 = turns_20;
    turns_21.push(make_turn(20, "v1"));
    import_conversation_sessions_advanced_with_pools_sqlx(
        rpool,
        wpool,
        &source,
        &[make_session("s-20", "fp-21", turns_21)],
        None,
        Vec::new(),
        Vec::new(),
        None,
        None,
        1,
        None,
        ConversationSyncMode::Incremental,
        false,
        None,
        &mut |_, _| {},
    )
    .await
    .expect("append turn 21");

    let mutated: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM _audit_events")
        .fetch_one(rpool)
        .await
        .expect("count mutations");
    assert_eq!(
        mutated, 0,
        "appending turn 21 must perform 0 DELETE and 0 UPDATE on turns 0..20 and their parts"
    );
    let total_turns: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM conversation_turns")
        .fetch_one(rpool)
        .await
        .expect("count turns");
    assert_eq!(total_turns, 21);

    db.read_pool().close().await;
    wpool.close().await;
    cleanup_db(&db_path);
}

#[tokio::test]
async fn mid_history_edit_and_tail_truncation_leave_unchanged_turns_untouched() {
    let db_path = temp_db_path("mid-edit-truncate");
    let db = open_migrated_database(&db_path, DatabasePoolProfile::ResidentHost)
        .await
        .expect("open db");
    let wpool = db.write_pool().expect("write pool");
    let rpool = db.read_pool();
    upsert_conversation_adapter_sqlx(wpool, &sample_adapter())
        .await
        .expect("upsert adapter");
    let source = sample_stream();

    let turns_21: Vec<_> = (0..21).map(|i| make_turn(i, "orig")).collect();
    import_conversation_sessions_advanced_with_pools_sqlx(
        rpool,
        wpool,
        &source,
        &[make_session("s-edit", "fp-1", turns_21.clone())],
        None,
        Vec::new(),
        Vec::new(),
        None,
        None,
        1,
        None,
        ConversationSyncMode::Incremental,
        false,
        None,
        &mut |_, _| {},
    )
    .await
    .expect("initial import");

    install_mutation_audit_triggers(wpool).await;

    let mut revised: Vec<_> = turns_21.into_iter().take(18).collect();
    revised[5] = make_turn(5, "edited");
    import_conversation_sessions_advanced_with_pools_sqlx(
        rpool,
        wpool,
        &source,
        &[make_session("s-edit", "fp-2", revised)],
        None,
        Vec::new(),
        Vec::new(),
        None,
        None,
        1,
        None,
        ConversationSyncMode::Incremental,
        false,
        None,
        &mut |_, _| {},
    )
    .await
    .expect("edit+truncate import");

    let touched_indices: Vec<i64> = sqlx::query_scalar(
        "SELECT DISTINCT turn_idx FROM _audit_events WHERE tbl = 'turns' ORDER BY turn_idx ASC",
    )
    .fetch_all(rpool)
    .await
    .expect("query touched turns");
    assert_eq!(
        touched_indices,
        vec![5, 18, 19, 20],
        "only edited turn 5 and truncated turns 18..=20 may be mutated"
    );

    let remaining_turns: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM conversation_turns")
        .fetch_one(rpool)
        .await
        .expect("count turns");
    assert_eq!(remaining_turns, 18);

    let turn_5_qa_row =
        sqlx::query("SELECT codec, qa_blob FROM conversation_turn_qa WHERE turn_index = 5")
            .fetch_one(rpool)
            .await
            .expect("read turn 5");
    let turn_5_resp =
        crate::backend::store::conversations::three_tier::decode_turn_qa_row(&turn_5_qa_row)
            .expect("decode turn 5 qa")
            .r
            .unwrap_or_default();
    assert!(turn_5_resp.contains("edited"));

    let stale_keys: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM conversation_part_index k \
         WHERE NOT EXISTS (SELECT 1 FROM conversation_turns t \
                           WHERE t.session_id = k.session_id AND t.turn_index = k.turn_index)",
    )
    .fetch_one(rpool)
    .await
    .expect("count orphan part index keys");
    assert_eq!(
        stale_keys, 0,
        "truncated turn part index keys must be deleted"
    );

    db.read_pool().close().await;
    wpool.close().await;
    cleanup_db(&db_path);
}

#[tokio::test]
async fn batch_100_import_runs_concurrently_with_reads_and_writes_without_busy_517() {
    let db_path = temp_db_path("batch-100-concurrency");
    let db = open_migrated_database(&db_path, DatabasePoolProfile::ResidentHost)
        .await
        .expect("open db");
    let wpool = db.write_pool().expect("write pool").clone();
    let rpool = db.read_pool().clone();
    upsert_conversation_adapter_sqlx(&wpool, &sample_adapter())
        .await
        .expect("upsert adapter");
    let source = sample_stream();

    let rev_before = load_state_revisions_sqlx(&rpool)
        .await
        .expect("load revisions before")
        .revision(crate::backend::domain::StateDomain::Conversations);

    let sessions: Vec<_> = (0..100)
        .map(|i| {
            let turns: Vec<_> = (0..3).map(|t| make_turn(t, &format!("s{i}"))).collect();
            make_session(&format!("batch-sess-{i}"), "fp-init", turns)
        })
        .collect();

    let reader_pool = rpool.clone();
    let done = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let done_reader = done.clone();
    let reader_task = tokio::spawn(async move {
        let mut reads = 0usize;
        while !done_reader.load(std::sync::atomic::Ordering::Relaxed) {
            let _count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM conversation_sessions")
                .fetch_one(&reader_pool)
                .await
                .expect("concurrent read must never hit 517");
            reads += 1;
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
        reads
    });

    let writer_pool = wpool.clone();
    let done_writer = done.clone();
    let side_writer_task = tokio::spawn(async move {
        let mut writes = 0usize;
        while !done_writer.load(std::sync::atomic::Ordering::Relaxed) {
            let mut tx = begin_immediate(&writer_pool)
                .await
                .expect("interleaved write must not hit 517");
            sqlx::query(
                "INSERT INTO app_settings (settings_id, schema_version, settings_json, updated_at) \
                 VALUES ('concurrent-probe', 1, '{}', 'now') \
                 ON CONFLICT(settings_id) DO UPDATE SET updated_at = 'now'",
            )
            .execute(&mut *tx)
            .await
            .expect("side write execute");
            tx.commit().await.expect("side write commit");
            writes += 1;
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        writes
    });

    let started = Instant::now();
    let result = import_conversation_sessions_advanced_with_pools_sqlx(
        &rpool,
        &wpool,
        &source,
        &sessions,
        None,
        Vec::new(),
        Vec::new(),
        None,
        None,
        1,
        None,
        ConversationSyncMode::Incremental,
        false,
        None,
        &mut |_, _| {},
    )
    .await
    .expect("import 100 sessions");
    let elapsed = started.elapsed();
    done.store(true, std::sync::atomic::Ordering::Relaxed);

    let reads = reader_task.await.expect("join reader");
    let writes = side_writer_task.await.expect("join side writer");
    assert_eq!(result.changed_session_count, 100);
    assert_eq!(result.failed_session_count, 0);
    assert!(
        reads > 0 && writes > 0,
        "expected concurrent traffic: reads={reads} writes={writes}"
    );
    assert!(
        elapsed < Duration::from_secs(15),
        "100-session import unexpectedly slow: {elapsed:?}"
    );

    let rev_after = load_state_revisions_sqlx(&rpool)
        .await
        .expect("load revisions after")
        .revision(crate::backend::domain::StateDomain::Conversations);
    assert!(
        rev_after > rev_before,
        "state_revisions.conversations must increment on import ({rev_before} -> {rev_after})"
    );
    let outbox_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM domain_event_outbox WHERE event_type = 'conversation_source_committed'",
    )
    .fetch_one(&rpool)
    .await
    .expect("count outbox events");
    assert!(
        outbox_count >= 10,
        "expected per-micro-batch outbox events, got {outbox_count}"
    );

    rpool.close().await;
    wpool.close().await;
    cleanup_db(&db_path);
}

#[tokio::test]
async fn idle_maintenance_is_non_blocking_under_read_snapshot_and_skips_when_import_busy() {
    let db_path = temp_db_path("idle-maint");
    let runtime = AppService::bootstrap_runtime_isolated(
        db_path.clone(),
        crate::backend::infrastructure::runtime::RuntimeRole::ResidentHost,
    )
    .await
    .expect("bootstrap runtime");
    let service = AppService::from_runtime(&runtime);

    // 1. Hold an active read snapshot on read_pool: passive checkpoint + vacuum must not block.
    let read_tx = begin_read_snapshot(service.read_pool())
        .await
        .expect("begin read snapshot");
    let report = service
        .run_idle_database_maintenance()
        .await
        .expect("idle maintenance under read snapshot");
    assert!(!report.skipped_busy);
    read_tx.rollback().await.expect("release read snapshot");

    // 2. Hold conversation_import_gate: idle maintenance must skip immediately.
    let _import_guard = runtime.conversation_import_gate().lock().await;
    let skipped = service
        .run_idle_database_maintenance()
        .await
        .expect("idle maintenance when gate busy");
    assert!(skipped.skipped_busy);

    drop(_import_guard);
    service.read_pool().close().await;
    service.pool().close().await;
    cleanup_db(&db_path);
}

#[tokio::test]
async fn idle_maintenance_skips_when_write_pool_connection_is_held() {
    let db_path = temp_db_path("idle-maint-writer-busy");
    let db = open_migrated_database(&db_path, DatabasePoolProfile::ResidentHost)
        .await
        .expect("open db");
    let wpool = db.write_pool().expect("write pool");
    let held = wpool.acquire().await.expect("hold single write conn");
    let report = crate::backend::store::database_pool::run_idle_maintenance_on_write_pool(wpool)
        .await
        .expect("idle maintenance must skip instead of blocking");
    assert!(report.skipped_busy);
    drop(held);
    db.read_pool().close().await;
    wpool.close().await;
    cleanup_db(&db_path);
}

#[tokio::test]
async fn snapshot_batch_load_preserves_translation_and_honors_tombstone() {
    let db_path = temp_db_path("snap-batch-consistency");
    let db = open_migrated_database(&db_path, DatabasePoolProfile::ResidentHost)
        .await
        .expect("open db");
    let wpool = db.write_pool().expect("write pool");
    let rpool = db.read_pool();
    upsert_conversation_adapter_sqlx(wpool, &sample_adapter())
        .await
        .expect("upsert adapter");
    let source = sample_stream();

    let turns: Vec<_> = (0..3).map(|i| make_turn(i, "orig")).collect();
    import_conversation_sessions_advanced_with_pools_sqlx(
        rpool,
        wpool,
        &source,
        &[make_session("s-sig", "fp-1", turns)],
        None,
        Vec::new(),
        Vec::new(),
        None,
        None,
        1,
        None,
        ConversationSyncMode::Incremental,
        false,
        None,
        &mut |_, _| {},
    )
    .await
    .expect("seed session");

    let sid = crate::backend::store::test_support::load_canonical_session_id_by_external_sqlx(
        rpool,
        ConversationRecordKind::Session,
        "s-sig",
    )
    .await
    .expect("fetch session id");
    let (sid_bytes, _) =
        crate::backend::domain::conversations::id::parse_canonical_session_id_parts(&sid)
            .expect("canonical sid");

    // Simulate a concurrent translation update via the #492 content-addressed sidecar
    // without changing source_fingerprint.
    let detail_before = crate::backend::store::load_conversation_session_detail_sqlx(rpool, &sid)
        .await
        .expect("load session detail");
    let part_id = detail_before.turns[0].parts[0].id.clone();
    crate::backend::store::conversations::update_conversation_part_translation_sqlx(
        wpool,
        &part_id,
        "保留译文",
    )
    .await
    .expect("add sidecar translation");

    let loaded = load_existing_session_snapshots_batch_sqlx(
        rpool,
        ConversationRecordKind::Session,
        std::slice::from_ref(&sid),
    )
    .await
    .expect("batch load snapshot");
    let (fp, existing_turns) = loaded.get(&sid).expect("session snapshot present");
    assert_eq!(fp.as_deref(), Some("fp-1"));
    assert_eq!(existing_turns.len(), 3);
    assert!(
        detail_before.turns[0].parts.iter().any(|p| p.id == part_id),
        "expected part present before translation"
    );
    let detail_translated =
        crate::backend::store::load_conversation_session_detail_sqlx(rpool, &sid)
            .await
            .expect("load translated session detail");
    assert!(
        detail_translated.turns[0]
            .parts
            .iter()
            .any(|p| p.translated_text.as_deref() == Some("保留译文")),
        "expected sidecar translation hydrated on detail read"
    );

    // Re-importing with updated source_fingerprint must preserve existing sidecar translation.
    let mut turns_new = (0..3).map(|i| make_turn(i, "orig")).collect::<Vec<_>>();
    turns_new.push(make_turn(3, "appended"));
    import_conversation_sessions_advanced_with_pools_sqlx(
        rpool,
        wpool,
        &source,
        &[make_session("s-sig", "fp-2", turns_new)],
        None,
        Vec::new(),
        Vec::new(),
        None,
        None,
        1,
        None,
        ConversationSyncMode::Incremental,
        false,
        None,
        &mut |_, _| {},
    )
    .await
    .expect("append turn 3");
    let preserved: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM conversation_translations \
         WHERE session_id = ?1 AND translated_text = '保留译文'",
    )
    .bind(sid_bytes.as_slice())
    .fetch_one(rpool)
    .await
    .expect("count preserved translation");
    assert!(preserved >= 1, "concurrent translation must remain intact");

    // Verify a tombstoned non-existent session is skipped cleanly.
    sqlx::query(
        "INSERT INTO conversation_cleanup_tombstones (source_id, external_id, session_id, category, reason, cleaned_at) \
         VALUES (?1, 's-tomb', 'conversation-session-tomb', 'noise', 'cleanup', '2026-12-20T00:00:00Z')",
    )
    .bind(&source.id)
    .execute(wpool)
    .await
    .expect("insert tombstone");
    let tomb_res = import_conversation_sessions_advanced_with_pools_sqlx(
        rpool,
        wpool,
        &source,
        &[make_session("s-tomb", "fp-tomb", vec![make_turn(0, "x")])],
        None,
        Vec::new(),
        Vec::new(),
        None,
        None,
        1,
        None,
        ConversationSyncMode::Incremental,
        false,
        None,
        &mut |_, _| {},
    )
    .await
    .expect("import tombstoned session");
    assert_eq!(tomb_res.skipped_session_count, 1);
    assert_eq!(tomb_res.changed_session_count, 0);

    rpool.close().await;
    wpool.close().await;
    cleanup_db(&db_path);
}

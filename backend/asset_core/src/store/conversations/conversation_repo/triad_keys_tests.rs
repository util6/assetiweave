use super::*;
use crate::backend::domain::conversations::{
    ConversationPartKind, ConversationPartRole, ConversationSourceKind, ConversationStream,
    NormalizedConversationPart, NormalizedConversationSession, NormalizedConversationTurn,
};
use crate::backend::store::conversations::conversation_repo::{
    block_details::load_conversation_block_detail_sqlx,
    cleanup::delete_conversation_sessions_cascade_sqlx_tx,
    import::import_conversation_sessions_sqlx,
    outline::{resolve_outline_target_sqlx, ResolvedOutlineTarget},
    prefixes::text_prefix_bounds,
    triad_locator::{load_triad_block_detail, query_triad_parts_by_prefix},
    triad_update::update_triad_part_translation,
    upsert_conversation_adapter_sqlx,
};
use crate::backend::store::database_pool::{open_migrated_database, DatabasePoolProfile};
use sqlx::Row;

fn temp_db_path(label: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!(
        "assetiweave-triad-keys-{label}-{}.db",
        uuid::Uuid::new_v4()
    ))
}

fn cleanup_db(path: &std::path::Path) {
    let _ = std::fs::remove_file(path);
    let _ = std::fs::remove_file(path.with_extension("db-wal"));
    let _ = std::fs::remove_file(path.with_extension("db-shm"));
}

async fn explain_plan_details(pool: &SqlitePool, sql: &str, binds: &[&str]) -> Vec<String> {
    let mut query = sqlx::query(AssertSqlSafe(format!("EXPLAIN QUERY PLAN {sql}")));
    for b in binds {
        query = query.bind(*b);
    }
    query
        .fetch_all(pool)
        .await
        .expect("explain query plan")
        .into_iter()
        .map(|row| row.get::<String, _>("detail"))
        .collect()
}

#[tokio::test]
async fn range_prefix_and_triad_key_queries_use_index_search_without_table_scans() {
    let db_path = temp_db_path("eqp");
    let db = open_migrated_database(&db_path, DatabasePoolProfile::Cli)
        .await
        .expect("open db");

    let (sess_lo, sess_hi) =
        text_prefix_bounds("conversation-session-deadbeef").expect("prefix bounds");
    let sess_plan = explain_plan_details(
        db.read_pool(),
        "SELECT id FROM conversation_sessions WHERE id >= ?1 AND id < ?2 LIMIT 11",
        &[&sess_lo, &sess_hi],
    )
    .await;
    assert!(
        sess_plan.iter().any(|d| d.contains("SEARCH"))
            && !sess_plan.iter().any(|d| d.contains("SCAN conversation_sessions")),
        "session prefix query must use index SEARCH: {sess_plan:?}"
    );

    let (turn_lo, turn_hi) =
        text_prefix_bounds("conversation-turn-deadbeef").expect("prefix bounds");
    let turn_plan = explain_plan_details(
        db.read_pool(),
        "SELECT id, session_id FROM conversation_turns WHERE id >= ?1 AND id < ?2 LIMIT 11",
        &[&turn_lo, &turn_hi],
    )
    .await;
    assert!(
        turn_plan.iter().any(|d| d.contains("SEARCH"))
            && !turn_plan.iter().any(|d| d.contains("SCAN conversation_turns")),
        "turn prefix query must use index SEARCH: {turn_plan:?}"
    );

    let triad_plan: Vec<String> = sqlx::query(
        "EXPLAIN QUERY PLAN \
         SELECT record_kind, id_key, session_id, turn_id, part_index, is_response \
         FROM conversation_triad_part_keys \
         WHERE record_kind = ?1 AND id_key >= ?2 AND id_key < ?3 LIMIT 11",
    )
    .bind("session")
    .bind([0xdeu8, 0xad, 0xbe, 0xef, 0, 0, 0, 0].as_slice())
    .bind([0xdeu8, 0xad, 0xbe, 0xf0, 0, 0, 0, 0].as_slice())
    .fetch_all(db.read_pool())
    .await
    .expect("explain triad query")
    .into_iter()
    .map(|row| row.get::<String, _>("detail"))
    .collect();
    assert!(
        triad_plan.iter().any(|d| d.contains("SEARCH"))
            && !triad_plan
                .iter()
                .any(|d| d.contains("SCAN conversation_triad_part_keys")),
        "triad key lookup must use clustered PK SEARCH: {triad_plan:?}"
    );

    db.read_pool().close().await;
    db.write_pool().expect("write pool").close().await;
    cleanup_db(&db_path);
}

#[tokio::test]
async fn triad_keys_support_import_lookup_translate_backfill_and_cleanup() {
    let db_path = temp_db_path("lifecycle");
    let db = open_migrated_database(&db_path, DatabasePoolProfile::Cli)
        .await
        .expect("open db");
    let wpool = db.write_pool().expect("write pool");

    let adapter = crate::backend::domain::ConversationAdapter {
        id: "test-triad-adapter".to_string(),
        name: "Test Triad".to_string(),
        kind: crate::backend::domain::ConversationAdapterKind::External,
        version: "1.0.0".to_string(),
        enabled: true,
        manifest_path: None,
        executable_path: None,
        content_hash: None,
        trusted_hash: None,
        trust_state: crate::backend::domain::ConversationAdapterTrustState::Trusted,
        protocol_version: None,
        capabilities: vec!["conversations.read".to_string()],
        input_kinds: vec![ConversationSourceKind::Directory],
        card_contract_version: None,
        card_kinds: Vec::new(),
        projection_version: None,
        app_kind: None,
        created_at: "2026-12-20T00:00:00Z".to_string(),
        updated_at: "2026-12-20T00:00:00Z".to_string(),
    };
    upsert_conversation_adapter_sqlx(wpool, &adapter)
        .await
        .expect("upsert adapter");

    let source = ConversationStream {
        id: "test-triad-stream".to_string(),
        adapter_id: adapter.id.clone(),
        name: "Test Stream".to_string(),
        kind: ConversationSourceKind::Directory,
        location: "/tmp/triad".to_string(),
        config_json: None,
        created_at: "2026-12-20T00:00:00Z".to_string(),
        updated_at: "2026-12-20T00:00:00Z".to_string(),
    };
    let sessions = vec![NormalizedConversationSession {
        external_id: "ext-triad-1".to_string(),
        title: Some("Triad Session".to_string()),
        project_path: None,
        started_at: Some("2026-12-20T00:00:00Z".to_string()),
        updated_at: Some("2026-12-20T00:01:00Z".to_string()),
        source_locator: None,
        source_fingerprint: Some("fp-1".to_string()),
        execution_origin: None,
        execution_purpose: None,
        user_visible: Some(true),
        turns: vec![NormalizedConversationTurn {
            external_id: None,
            turn_index: 0,
            parent_external_id: None,
            prompt: "Run cargo check".to_string(),
            title: None,
            started_at: Some("2026-12-20T00:00:00Z".to_string()),
            ended_at: None,
            model: Some("gpt".to_string()),
            turn_kind: None,
            agent_role: None,
            prompt_kind: None,
            prompt_tag: None,
            usage: None,
            parts: vec![
                NormalizedConversationPart {
                    role: ConversationPartRole::Tool,
                    kind: ConversationPartKind::Command,
                    text: Some("cargo check".to_string()),
                    language: None,
                    command: Some("cargo check".to_string()),
                    cwd: None,
                    status: Some("ok".to_string()),
                    exit_code: Some(0),
                    command_label: Some("check".to_string()),
                    source_execution_id: None,
                    content_card: None,
                    metadata_json: None,
                },
                NormalizedConversationPart {
                    role: ConversationPartRole::Assistant,
                    kind: ConversationPartKind::Text,
                    text: Some("All checks passed cleanly.".to_string()),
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
        }],
    }];
    import_conversation_sessions_sqlx(wpool, &source, &sessions, false)
        .await
        .expect("import session");

    let (session_id, turn_id, process_json, response): (String, String, Option<String>, Option<String>) =
        sqlx::query_as("SELECT session_id, id, process, response FROM conversation_turns LIMIT 1")
            .fetch_one(db.read_pool())
            .await
            .expect("read turn");
    let expected_keys = extract_triad_part_key_rows(
        ConversationRecordKind::Session,
        &session_id,
        &turn_id,
        process_json.as_deref(),
        response.as_deref(),
    );
    assert!(
        expected_keys.iter().any(|k| k.is_response),
        "response key must be indexed: {expected_keys:?}"
    );
    assert!(
        expected_keys.iter().any(|k| !k.is_response),
        "command process item key must be indexed: {expected_keys:?}"
    );

    let cmd_key = expected_keys.iter().find(|k| !k.is_response).expect("cmd key");
    let resp_key = expected_keys.iter().find(|k| k.is_response).expect("resp key");
    let cmd_full_id = derive_conversation_part_id(&turn_id, cmd_key.part_index);
    let resp_full_id = derive_conversation_part_id(&turn_id, resp_key.part_index);
    let cmd_short = cmd_full_id
        .strip_prefix("conversation-part-")
        .unwrap()[..10]
        .to_string();
    let resp_short = resp_full_id
        .strip_prefix("conversation-part-")
        .unwrap()[..10]
        .to_string();

    // 1. Short prefix query resolves command & response cards via triad index.
    let cmd_cands = query_triad_parts_by_prefix(db.read_pool(), &cmd_short, true, false)
        .await
        .expect("lookup cmd");
    assert_eq!(cmd_cands.len(), 1);
    assert_eq!(cmd_cands[0].full_id, cmd_full_id);

    let resp_cands = query_triad_parts_by_prefix(db.read_pool(), &resp_short, true, false)
        .await
        .expect("lookup resp");
    assert_eq!(resp_cands.len(), 1);
    assert_eq!(resp_cands[0].full_id, resp_full_id);
    assert!(resp_cands[0].is_response);

    // 2. Outline target & single-card detail lookup resolve directly via index.
    let target = resolve_outline_target_sqlx(db.read_pool(), &resp_short)
        .await
        .expect("resolve outline");
    assert!(matches!(target, ResolvedOutlineTarget::Card { .. }));
    let block_detail = load_conversation_block_detail_sqlx(
        db.read_pool(),
        ConversationRecordKind::Session,
        &resp_short,
    )
    .await
    .expect("load block detail");
    assert!(block_detail.content.contains("All checks passed cleanly."));

    // 3. Translation update writes straight to the owning turn and is readable back.
    let updated = update_triad_part_translation(
        wpool,
        ConversationRecordKind::Session,
        &resp_full_id,
        "所有检查都已通过。",
    )
    .await
    .expect("update translation");
    assert!(updated);
    let detail = load_triad_block_detail(
        db.read_pool(),
        ConversationRecordKind::Session,
        &resp_full_id,
        &resp_full_id,
    )
    .await
    .expect("load triad detail")
    .expect("some detail");
    assert_eq!(detail.translated_content.as_deref(), Some("所有检查都已通过。"));

    // 4. Clearing table + marker triggers one-time paginated backfill and second call short-circuits.
    sqlx::query("DELETE FROM conversation_triad_part_keys")
        .execute(wpool)
        .await
        .expect("clear keys");
    sqlx::query("DELETE FROM app_settings WHERE settings_id = 'conversation.triad_part_keys_backfill_v1'")
        .execute(wpool)
        .await
        .expect("clear marker");
    let inserted = backfill_conversation_triad_part_keys(wpool)
        .await
        .expect("backfill");
    assert_eq!(inserted, expected_keys.len());
    let second = backfill_conversation_triad_part_keys(wpool)
        .await
        .expect("backfill short-circuit");
    assert_eq!(second, 0);

    // 5. Deleting session cleans up its derived triad part keys.
    let mut tx = begin_immediate(wpool).await.expect("begin tx");
    delete_conversation_sessions_cascade_sqlx_tx(&mut tx, &[session_id], None, None)
        .await
        .expect("delete session");
    tx.commit().await.expect("commit delete");
    let remaining: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM conversation_triad_part_keys")
        .fetch_one(db.read_pool())
        .await
        .expect("count remaining");
    assert_eq!(remaining, 0);

    db.read_pool().close().await;
    db.write_pool().expect("write pool").close().await;
    cleanup_db(&db_path);
}

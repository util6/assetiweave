use super::*;
use crate::backend::domain::conversations::id::{
    derive_session_id_parts, format_canonical_session_id,
};
use crate::backend::store::test_support::create_test_pool;

const TENANT: &str = "session-model-tags-tenant";

async fn seed_session(pool: &SqlitePool, _tenant_id: &str, session_id: &str) -> String {
    let (head, tail) = derive_session_id_parts("src", session_id);
    sqlx::query(
        "INSERT INTO conversation_sessions (session_id, id_hash_tail, source_id, adapter_id, external_id, \
            title, started_at, updated_at, missing, created_at, imported_at, execution_origin, \
            user_visible) \
         VALUES (?1, ?2, 'src', 'adapter', ?3, 'S', '2026-11-01T00:00:00Z', \
            '2026-11-01T00:00:00Z', 0, '2026-11-01T00:00:00Z', '2026-11-01T00:00:00Z', 'user', 1)",
    )
    .bind(head.as_slice())
    .bind(tail.as_slice())
    .bind(session_id)
    .execute(pool)
    .await
    .expect("seed session");
    format_canonical_session_id(ConversationRecordKind::Session, &head, &tail)
}

async fn seed_turn(
    pool: &SqlitePool,
    _tenant_id: &str,
    session_id: &str,
    turn_index: i64,
    model: Option<&str>,
    prompt_kind: Option<&str>,
) {
    let (head, _) = derive_session_id_parts("src", session_id);
    let id_key = (turn_index as u64).to_be_bytes();
    let content_hash = [turn_index as u8; 32];
    sqlx::query(
        "INSERT INTO conversation_turns (session_id, turn_index, id_key, prompt_kind, \
            started_at, imported_at, model, content_hash) \
         VALUES (?1, ?2, ?3, ?4, '2026-11-01T00:00:00Z', '2026-11-01T00:00:00Z', ?5, ?6)",
    )
    .bind(head.as_slice())
    .bind(turn_index)
    .bind(id_key.as_slice())
    .bind(prompt_kind)
    .bind(model)
    .bind(content_hash.as_slice())
    .execute(pool)
    .await
    .expect("seed turn");
}

async fn seed_web_session(pool: &SqlitePool, session_id: &str) -> String {
    let (head, tail) = derive_session_id_parts("web-src", session_id);
    sqlx::query(
        "INSERT INTO web_record_sessions (session_id, id_hash_tail, source_id, adapter_id, external_id, \
            title, missing, created_at, imported_at) \
         VALUES (?1, ?2, 'web-src', 'web-adapter', ?3, 'W', 0, \
            '2026-11-01T00:00:00Z', '2026-11-01T00:00:00Z')",
    )
    .bind(head.as_slice())
    .bind(tail.as_slice())
    .bind(session_id)
    .execute(pool)
    .await
    .expect("seed web session");
    format_canonical_session_id(ConversationRecordKind::Web, &head, &tail)
}

async fn seed_web_turn(
    pool: &SqlitePool,
    session_id: &str,
    turn_index: i64,
    model: Option<&str>,
    prompt_kind: Option<&str>,
) {
    let (head, _) = derive_session_id_parts("web-src", session_id);
    let id_key = (turn_index as u64).to_be_bytes();
    let content_hash = [turn_index as u8; 32];
    sqlx::query(
        "INSERT INTO web_record_turns (session_id, turn_index, id_key, prompt_kind, \
            started_at, imported_at, model, content_hash) \
         VALUES (?1, ?2, ?3, ?4, '2026-11-01T00:00:00Z', '2026-11-01T00:00:00Z', ?5, ?6)",
    )
    .bind(head.as_slice())
    .bind(turn_index)
    .bind(id_key.as_slice())
    .bind(prompt_kind)
    .bind(model)
    .bind(content_hash.as_slice())
    .execute(pool)
    .await
    .expect("seed web turn");
}

#[tokio::test]
async fn splits_system_and_non_system_counts_and_trims_model_names() {
    let pool = create_test_pool().await;
    let sid_a = seed_session(&pool, TENANT, "session-a").await;
    seed_turn(&pool, TENANT, "session-a", 0, Some(" GPT-5 "), None).await;
    seed_turn(&pool, TENANT, "session-a", 1, Some("GPT-5"), None).await;
    seed_turn(&pool, TENANT, "session-a", 2, Some("GPT-5"), Some("system")).await;
    seed_turn(&pool, TENANT, "session-a", 3, Some("   "), None).await;
    seed_turn(&pool, TENANT, "session-a", 4, None, None).await;

    let counts = load_session_model_turn_counts_sqlx(
        &pool,
        ConversationRecordKind::Session,
        std::slice::from_ref(&sid_a),
    )
    .await
    .expect("load counts");

    assert_eq!(
        counts.get(&sid_a),
        Some(&vec![SessionModelTurnCount {
            session_id: sid_a.clone(),
            raw_model: "GPT-5".to_string(),
            non_system_count: 2,
            total_count: 3,
        }])
    );
}

#[tokio::test]
async fn scopes_to_requested_sessions() {
    let pool = create_test_pool().await;
    let sid_a = seed_session(&pool, TENANT, "session-a").await;
    seed_session(&pool, TENANT, "session-b").await;
    seed_turn(&pool, TENANT, "session-a", 0, Some("gpt-5"), None).await;
    seed_turn(&pool, TENANT, "session-b", 0, Some("gpt-5"), None).await;

    let counts = load_session_model_turn_counts_sqlx(
        &pool,
        ConversationRecordKind::Session,
        std::slice::from_ref(&sid_a),
    )
    .await
    .expect("load counts");

    assert_eq!(counts.len(), 1);
    assert_eq!(counts[&sid_a][0].total_count, 1);

    let empty = load_session_model_turn_counts_sqlx(&pool, ConversationRecordKind::Session, &[])
        .await
        .expect("empty ids short circuit");
    assert!(empty.is_empty());
}

#[tokio::test]
async fn web_record_kind_reads_web_tables() {
    let pool = create_test_pool().await;
    let web_id = seed_web_session(&pool, "web-1").await;
    seed_web_turn(&pool, "web-1", 0, Some("qwen3-max"), None).await;
    seed_web_turn(&pool, "web-1", 1, Some("qwen3-max"), Some("system")).await;
    seed_session(&pool, TENANT, "web-1").await;
    seed_turn(&pool, TENANT, "web-1", 0, Some("claude-opus-4-6"), None).await;

    let counts = load_session_model_turn_counts_sqlx(
        &pool,
        ConversationRecordKind::Web,
        std::slice::from_ref(&web_id),
    )
    .await
    .expect("load web counts");

    assert_eq!(
        counts.get(&web_id),
        Some(&vec![SessionModelTurnCount {
            session_id: web_id.clone(),
            raw_model: "qwen3-max".to_string(),
            non_system_count: 1,
            total_count: 2,
        }])
    );
}

#[tokio::test]
async fn chunks_session_id_lists_beyond_the_bind_limit() {
    let pool = create_test_pool().await;
    let sid_first = seed_session(&pool, TENANT, "session-first").await;
    let sid_last = seed_session(&pool, TENANT, "session-last").await;
    seed_turn(&pool, TENANT, "session-first", 0, Some("gpt-5"), None).await;
    seed_turn(
        &pool,
        TENANT,
        "session-last",
        0,
        Some("gpt-5"),
        Some("system"),
    )
    .await;

    let mut session_ids: Vec<String> = (0..500).map(|i| format!("missing-{i}")).collect();
    session_ids.insert(0, sid_first.clone());
    session_ids.push(sid_last.clone());

    let counts =
        load_session_model_turn_counts_sqlx(&pool, ConversationRecordKind::Session, &session_ids)
            .await
            .expect("load chunked counts");

    assert_eq!(counts.len(), 2);
    assert_eq!(counts[&sid_first][0].non_system_count, 1);
    assert_eq!(counts[&sid_last][0].non_system_count, 0);
    assert_eq!(counts[&sid_last][0].total_count, 1);
}

use super::*;
use crate::backend::store::test_support::create_test_pool;

const TENANT: &str = "session-model-tags-tenant";

async fn seed_session(pool: &SqlitePool, tenant_id: &str, session_id: &str) {
    sqlx::query(
        "INSERT INTO conversation_sessions (tenant_id, id, source_id, adapter_id, external_id, \
            title, started_at, updated_at, missing, created_at, imported_at, execution_origin, \
            user_visible) \
         VALUES (?1, ?2, 'src', 'adapter', ?2, 'S', '2026-11-01T00:00:00Z', \
            '2026-11-01T00:00:00Z', 0, '2026-11-01T00:00:00Z', '2026-11-01T00:00:00Z', 'user', 1)",
    )
    .bind(tenant_id)
    .bind(session_id)
    .execute(pool)
    .await
    .expect("seed session");
}

async fn seed_turn(
    pool: &SqlitePool,
    tenant_id: &str,
    session_id: &str,
    turn_index: i64,
    model: Option<&str>,
    prompt_kind: Option<&str>,
) {
    let process = prompt_kind.map(|kind| format!(r#"{{"prompt_kind":"{kind}"}}"#));
    sqlx::query(
        "INSERT INTO conversation_turns (tenant_id, id, session_id, turn_index, prompt, process, \
            started_at, imported_at, model) \
         VALUES (?1, ?2, ?3, ?4, 'q', ?5, '2026-11-01T00:00:00Z', '2026-11-01T00:00:00Z', ?6)",
    )
    .bind(tenant_id)
    .bind(format!("turn-{session_id}-{turn_index}"))
    .bind(session_id)
    .bind(turn_index)
    .bind(process)
    .bind(model)
    .execute(pool)
    .await
    .expect("seed turn");
}

async fn seed_web_session(pool: &SqlitePool, session_id: &str) {
    sqlx::query(
        "INSERT INTO web_record_sessions (tenant_id, id, source_id, adapter_id, external_id, \
            title, missing, created_at, imported_at) \
         VALUES (?1, ?2, 'web-src', 'web-adapter', ?2, 'W', 0, \
            '2026-11-01T00:00:00Z', '2026-11-01T00:00:00Z')",
    )
    .bind(TENANT)
    .bind(session_id)
    .execute(pool)
    .await
    .expect("seed web session");
}

async fn seed_web_turn(
    pool: &SqlitePool,
    session_id: &str,
    turn_index: i64,
    model: Option<&str>,
    prompt_kind: Option<&str>,
) {
    let process = prompt_kind.map(|kind| format!(r#"{{"prompt_kind":"{kind}"}}"#));
    sqlx::query(
        "INSERT INTO web_record_turns (tenant_id, id, session_id, turn_index, prompt, process, \
            started_at, imported_at, model) \
         VALUES (?1, ?2, ?3, ?4, 'q', ?5, '2026-11-01T00:00:00Z', '2026-11-01T00:00:00Z', ?6)",
    )
    .bind(TENANT)
    .bind(format!("wturn-{session_id}-{turn_index}"))
    .bind(session_id)
    .bind(turn_index)
    .bind(process)
    .bind(model)
    .execute(pool)
    .await
    .expect("seed web turn");
}

#[tokio::test]
async fn splits_system_and_non_system_counts_and_trims_model_names() {
    let pool = create_test_pool().await;
    seed_session(&pool, TENANT, "session-a").await;
    // 常规轮 2 次 + 系统轮 1 次，同一个规范化模型名。
    seed_turn(&pool, TENANT, "session-a", 0, Some(" GPT-5 "), None).await;
    seed_turn(&pool, TENANT, "session-a", 1, Some("GPT-5"), None).await;
    seed_turn(&pool, TENANT, "session-a", 2, Some("GPT-5"), Some("system")).await;
    // 空模型与 NULL 模型不参与分组。
    seed_turn(&pool, TENANT, "session-a", 3, Some("   "), None).await;
    seed_turn(&pool, TENANT, "session-a", 4, None, None).await;

    let counts = load_session_model_turn_counts_sqlx(
        &pool,
        TENANT,
        ConversationRecordKind::Session,
        &["session-a".to_string()],
    )
    .await
    .expect("load counts");

    assert_eq!(
        counts.get("session-a"),
        Some(&vec![SessionModelTurnCount {
            session_id: "session-a".to_string(),
            raw_model: "GPT-5".to_string(),
            non_system_count: 2,
            total_count: 3,
        }])
    );
}

#[tokio::test]
async fn scopes_to_requested_sessions_and_tenant() {
    let pool = create_test_pool().await;
    seed_session(&pool, TENANT, "session-a").await;
    seed_session(&pool, TENANT, "session-b").await;
    seed_turn(&pool, TENANT, "session-a", 0, Some("gpt-5"), None).await;
    seed_turn(&pool, TENANT, "session-b", 0, Some("gpt-5"), None).await;
    seed_turn(&pool, "other-tenant", "session-a", 0, Some("gpt-5"), None).await;

    let counts = load_session_model_turn_counts_sqlx(
        &pool,
        TENANT,
        ConversationRecordKind::Session,
        &["session-a".to_string()],
    )
    .await
    .expect("load counts");

    assert_eq!(counts.len(), 1);
    assert_eq!(counts["session-a"][0].total_count, 1);

    let empty =
        load_session_model_turn_counts_sqlx(&pool, TENANT, ConversationRecordKind::Session, &[])
            .await
            .expect("empty ids short circuit");
    assert!(empty.is_empty());
}

#[tokio::test]
async fn web_record_kind_reads_web_tables() {
    let pool = create_test_pool().await;
    seed_web_session(&pool, "web-1").await;
    seed_web_turn(&pool, "web-1", 0, Some("qwen3-max"), None).await;
    seed_web_turn(&pool, "web-1", 1, Some("qwen3-max"), Some("system")).await;
    // Session 表同名 id 不得串表。
    seed_session(&pool, TENANT, "web-1").await;
    seed_turn(&pool, TENANT, "web-1", 0, Some("claude-opus-4-6"), None).await;

    let counts = load_session_model_turn_counts_sqlx(
        &pool,
        TENANT,
        ConversationRecordKind::Web,
        &["web-1".to_string()],
    )
    .await
    .expect("load web counts");

    assert_eq!(
        counts.get("web-1"),
        Some(&vec![SessionModelTurnCount {
            session_id: "web-1".to_string(),
            raw_model: "qwen3-max".to_string(),
            non_system_count: 1,
            total_count: 2,
        }])
    );
}

#[tokio::test]
async fn chunks_session_id_lists_beyond_the_bind_limit() {
    let pool = create_test_pool().await;
    seed_session(&pool, TENANT, "session-first").await;
    seed_session(&pool, TENANT, "session-last").await;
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
    session_ids.insert(0, "session-first".to_string());
    session_ids.push("session-last".to_string());

    let counts = load_session_model_turn_counts_sqlx(
        &pool,
        TENANT,
        ConversationRecordKind::Session,
        &session_ids,
    )
    .await
    .expect("load chunked counts");

    assert_eq!(counts.len(), 2);
    assert_eq!(counts["session-first"][0].non_system_count, 1);
    assert_eq!(counts["session-last"][0].non_system_count, 0);
    assert_eq!(counts["session-last"][0].total_count, 1);
}

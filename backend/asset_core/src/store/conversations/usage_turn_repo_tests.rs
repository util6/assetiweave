use super::*;
use crate::backend::store::test_support::create_test_pool;
use sqlx::Row as _;

async fn seed_session(pool: &SqlitePool, session_id: &str) -> String {
    let (head, tail) =
        crate::backend::domain::conversations::id::derive_session_id_parts("src", session_id);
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
    crate::backend::domain::conversations::id::format_canonical_session_id(
        ConversationRecordKind::Session,
        &head,
        &tail,
    )
}

async fn seed_turn(
    pool: &SqlitePool,
    session_id: &str,
    turn_index: i64,
    model: Option<&str>,
    usage_json: Option<&str>,
) {
    let (head, _) =
        crate::backend::domain::conversations::id::derive_session_id_parts("src", session_id);
    let id_key = (turn_index as u64).to_be_bytes();
    let content_hash = [turn_index as u8; 32];
    sqlx::query(
        "INSERT INTO conversation_turns (session_id, turn_index, id_key, \
            started_at, imported_at, model, usage_json, content_hash) \
         VALUES (?1, ?2, ?3, '2026-11-01T00:00:00Z', '2026-11-01T00:00:00Z', ?4, ?5, ?6)",
    )
    .bind(head.as_slice())
    .bind(turn_index)
    .bind(id_key.as_slice())
    .bind(model)
    .bind(usage_json)
    .bind(content_hash.as_slice())
    .execute(pool)
    .await
    .expect("seed turn");
}

#[tokio::test]
async fn session_filter_uses_literal_binds_instead_of_a_json_table_scan() {
    let pool = create_test_pool().await;
    seed_session(&pool, "session-a").await;
    seed_turn(
        &pool,
        "session-a",
        0,
        Some("gpt-5"),
        Some(r#"{"in":10,"out":5,"p":"openai"}"#),
    )
    .await;

    let (head_a, tail_a) =
        crate::backend::domain::conversations::id::derive_session_id_parts("src", "session-a");
    let canonical_a = crate::backend::domain::conversations::id::format_canonical_session_id(
        ConversationRecordKind::Session,
        &head_a,
        &tail_a,
    );
    let session_ids = vec![
        canonical_a.clone(),
        "sess'); DROP TABLE conversation_turns; --".to_string(),
    ];
    let bin_ids = vec![head_a];
    let builder = build_usage_provider_models_for_sessions_query(&bin_ids);
    let explain = format!("EXPLAIN QUERY PLAN {}", builder.sql().as_ref());
    let plan = sqlx::query(sqlx::AssertSqlSafe(explain))
        .bind(head_a.as_slice())
        .fetch_all(&pool)
        .await
        .expect("explain query plan")
        .into_iter()
        .map(|row| row.get::<String, _>("detail"))
        .collect::<Vec<_>>()
        .join(" | ");
    assert!(
        !plan.contains("json_each"),
        "session filter must not scan a json_each subquery: {plan}"
    );
    assert!(
        plan.contains("SEARCH t USING PRIMARY KEY")
            || (plan.contains("conversation_turns") && plan.contains("PRIMARY KEY")),
        "session filter should use the clustered WITHOUT ROWID primary key: {plan}"
    );

    // 绑定而非拼接：注入样式的 id 不会破坏表，真实会话仍正常返回模型。
    let rows = load_usage_provider_models_for_sessions_sqlx(&pool, &session_ids)
        .await
        .expect("load usage provider models");
    assert_eq!(rows, vec![("openai".to_string(), "gpt-5".to_string())]);
}

#[tokio::test]
async fn returns_distinct_provider_models_for_requested_sessions_only() {
    let pool = create_test_pool().await;
    let sid_a = seed_session(&pool, "session-a").await;
    let sid_b = seed_session(&pool, "session-b").await;

    seed_turn(
        &pool,
        "session-a",
        0,
        Some("gpt-5"),
        Some(r#"{"in":10,"out":5,"p":"openai"}"#),
    )
    .await;
    // 同一 (provider, model) 必须去重。
    seed_turn(
        &pool,
        "session-a",
        1,
        Some("gpt-5"),
        Some(r#"{"in":1,"out":1,"p":"openai"}"#),
    )
    .await;
    // 缺 provider：按空串归组，交给定价层用 ("", model) 处理。
    seed_turn(
        &pool,
        "session-a",
        2,
        Some("claude-sonnet-4"),
        Some(r#"{"in":3,"out":2}"#),
    )
    .await;
    // 没有 usage_json 的轮次不参与查价。
    seed_turn(&pool, "session-a", 3, Some("unused-model"), None).await;
    // 空 model 无法算费。
    seed_turn(
        &pool,
        "session-a",
        4,
        Some("   "),
        Some(r#"{"in":1,"out":1,"p":"openai"}"#),
    )
    .await;
    // 未在本次同步列表里的会话不得混入。
    seed_turn(
        &pool,
        "session-b",
        0,
        Some("gemini-3"),
        Some(r#"{"in":1,"out":1,"p":"google"}"#),
    )
    .await;

    let rows = load_usage_provider_models_for_sessions_sqlx(&pool, std::slice::from_ref(&sid_a))
        .await
        .expect("load usage provider models");
    assert_eq!(
        rows,
        vec![
            ("".to_string(), "claude-sonnet-4".to_string()),
            ("openai".to_string(), "gpt-5".to_string()),
        ]
    );

    let both = load_usage_provider_models_for_sessions_sqlx(&pool, &[sid_a, sid_b])
        .await
        .expect("load usage provider models for both sessions");
    assert!(both.contains(&("google".to_string(), "gemini-3".to_string())));

    let none = load_usage_provider_models_for_sessions_sqlx(&pool, &[])
        .await
        .expect("empty session list");
    assert!(none.is_empty());
}

async fn seed_web_session(pool: &SqlitePool, session_id: &str) -> String {
    let (head, tail) =
        crate::backend::domain::conversations::id::derive_session_id_parts("src-web", session_id);
    sqlx::query(
        "INSERT INTO web_record_sessions (session_id, id_hash_tail, source_id, adapter_id, external_id, \
            title, started_at, updated_at, missing, created_at, imported_at) \
         VALUES (?1, ?2, 'src-web', 'web-adapter', ?3, 'W', '2026-11-01T00:00:00Z', \
            '2026-11-01T00:00:00Z', 0, '2026-11-01T00:00:00Z', '2026-11-01T00:00:00Z')",
    )
    .bind(head.as_slice())
    .bind(tail.as_slice())
    .bind(session_id)
    .execute(pool)
    .await
    .expect("seed web session");
    crate::backend::domain::conversations::id::format_canonical_session_id(
        ConversationRecordKind::Web,
        &head,
        &tail,
    )
}

async fn seed_web_turn(pool: &SqlitePool, session_id: &str, turn_index: i64, model: Option<&str>) {
    let (head, _) =
        crate::backend::domain::conversations::id::derive_session_id_parts("src-web", session_id);
    let id_key = (turn_index as u64).to_be_bytes();
    let content_hash = [turn_index as u8; 32];
    sqlx::query(
        "INSERT INTO web_record_turns (session_id, turn_index, id_key, \
            started_at, imported_at, model, content_hash) \
         VALUES (?1, ?2, ?3, '2026-11-01T00:00:00Z', '2026-11-01T00:00:00Z', ?4, ?5)",
    )
    .bind(head.as_slice())
    .bind(turn_index)
    .bind(id_key.as_slice())
    .bind(model)
    .bind(content_hash.as_slice())
    .execute(pool)
    .await
    .expect("seed web turn");
}

#[tokio::test]
async fn observed_models_include_turns_without_usage_and_web_records_preserving_provider() {
    let pool = create_test_pool().await;
    let sid_obs = seed_session(&pool, "session-obs").await;
    let web_obs = seed_web_session(&pool, "web-obs").await;

    // 既有无 usage 的本地轮次，又有带 usage_json.p 的同模型本地轮次 + 网页轮次
    seed_turn(&pool, "session-obs", 0, Some("claude-opus-4-6"), None).await;
    seed_turn(
        &pool,
        "session-obs",
        1,
        Some(" claude-opus-4-6 "),
        Some(r#"{"in":10,"out":5,"p":"anthropic"}"#),
    )
    .await;
    seed_turn(&pool, "session-obs", 2, Some("legacy-no-usage"), None).await;
    seed_web_turn(&pool, "web-obs", 0, Some("chatgpt-web-o3")).await;
    seed_web_turn(&pool, "web-obs", 1, Some("claude-opus-4-6")).await;
    seed_web_turn(&pool, "web-obs", 2, Some("  ")).await;

    // 原有计费接口仍只看带 usage_json 的记录
    let usage_only = load_distinct_usage_provider_models_sqlx(&pool)
        .await
        .expect("usage only");
    assert_eq!(
        usage_only,
        vec![DistinctUsageModelInfo {
            provider: "anthropic".to_string(),
            model: " claude-opus-4-6 ".to_string(),
        }]
    );

    // 全量观测接口包含无用量轮次与网页记录，且对同一模型保留非空 provider
    let observed = load_distinct_observed_provider_models_sqlx(&pool)
        .await
        .expect("observed models");
    assert_eq!(
        observed,
        vec![
            DistinctUsageModelInfo {
                provider: "".to_string(),
                model: "chatgpt-web-o3".to_string(),
            },
            DistinctUsageModelInfo {
                provider: "".to_string(),
                model: "legacy-no-usage".to_string(),
            },
            DistinctUsageModelInfo {
                provider: "anthropic".to_string(),
                model: "claude-opus-4-6".to_string(),
            },
        ]
    );

    let session_observed = load_observed_provider_models_for_sessions_sqlx(
        &pool,
        std::slice::from_ref(&sid_obs),
        ConversationRecordKind::Session,
    )
    .await
    .expect("session observed");
    assert_eq!(
        session_observed,
        vec![
            ("".to_string(), "claude-opus-4-6".to_string()),
            ("".to_string(), "legacy-no-usage".to_string()),
            ("anthropic".to_string(), "claude-opus-4-6".to_string()),
        ]
    );

    let web_observed = load_observed_provider_models_for_sessions_sqlx(
        &pool,
        std::slice::from_ref(&web_obs),
        ConversationRecordKind::Web,
    )
    .await
    .expect("web observed");
    assert_eq!(
        web_observed,
        vec![
            ("".to_string(), "chatgpt-web-o3".to_string()),
            ("".to_string(), "claude-opus-4-6".to_string()),
        ]
    );
}

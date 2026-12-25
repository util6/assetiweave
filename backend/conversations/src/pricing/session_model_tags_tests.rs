use super::*;
use crate::model::{ConversationSession, ConversationTurn, ConversationTurnDetail};
use crate::pricing::local_pricing_repo::upsert_local_model_tag_ids_sqlx;
use crate::pricing::model_tag_repo::save_model_tags_sqlx;
use crate::pricing::model_tags::{ModelTagDefinitionDto, ModelTagTone};
use crate::test_support::create_test_pool;

fn tag(id: &str, name: &str) -> ModelTagDefinitionDto {
    ModelTagDefinitionDto {
        id: id.to_string(),
        name: name.to_string(),
        color_tone: ModelTagTone::Primary,
    }
}

async fn seed_turn(
    pool: &SqlitePool,
    session_id: &str,
    turn_index: i64,
    model: &str,
    prompt_kind: Option<&str>,
) {
    let (head, tail) =
        crate::model::id::split_session_id_for_storage(session_id, "src", session_id);
    let canonical = crate::model::id::format_canonical_session_id(
        crate::model::ConversationRecordKind::Session,
        &head,
        &tail,
    );
    let exists: Option<i64> =
        sqlx::query_scalar("SELECT 1 FROM conversation_sessions WHERE session_id = ?1 LIMIT 1")
            .bind(head.as_slice())
            .fetch_optional(pool)
            .await
            .expect("check session");
    if exists.is_none() {
        crate::test_support::seed_three_tier_session_sqlx(
            pool,
            &crate::test_support::SeedSessionRow {
                kind: crate::model::ConversationRecordKind::Session,
                id_hint: session_id,
                source_id: "src",
                adapter_id: "adapter",
                external_id: session_id,
                title: session_id,
                created_at: "2026-11-01T00:00:00Z",
                imported_at: "2026-11-01T00:00:00Z",
                ..Default::default()
            },
        )
        .await
        .expect("seed session");
    }
    let process = prompt_kind.map(|kind| format!(r#"{{"prompt_kind":"{kind}"}}"#));
    crate::test_support::seed_three_tier_turn_sqlx(
        pool,
        &crate::test_support::SeedTurnRow {
            kind: crate::model::ConversationRecordKind::Session,
            session_id: head,
            canonical_session_id: &canonical,
            turn_index,
            prompt: "q",
            process_json: process.as_deref(),
            prompt_kind,
            started_at: "2026-11-01T00:00:00Z",
            imported_at: "2026-11-01T00:00:00Z",
            model: Some(model),
            ..Default::default()
        },
    )
    .await
    .expect("seed turn");
}

async fn seed_rebind(pool: &SqlitePool, raw_model: &str, target_base: &str) {
    sqlx::query(
        "INSERT INTO local_model_bindings (raw_model_norm, raw_model, provider, action, \
            target_base_model_id, created_at, updated_at) \
         VALUES (?1, ?2, '', 'rebind', ?3, '2026-11-01T00:00:00Z', '2026-11-01T00:00:00Z')",
    )
    .bind(raw_model.trim().to_ascii_lowercase())
    .bind(raw_model)
    .bind(target_base)
    .execute(pool)
    .await
    .expect("seed binding");
}

fn list_item(session_id: &str) -> ConversationSessionListItem {
    ConversationSessionListItem {
        session: ConversationSession {
            id: session_id.to_string(),
            source_id: "src".to_string(),
            adapter_id: "adapter".to_string(),
            external_id: session_id.to_string(),
            title: "S".to_string(),
            project_path: None,
            started_at: None,
            updated_at: None,
            source_locator: None,
            source_fingerprint: None,
            missing: false,
            created_at: "2026-11-01T00:00:00Z".to_string(),
            imported_at: "2026-11-01T00:00:00Z".to_string(),
            execution_origin: "user".to_string(),
            execution_purpose: None,
            user_visible: true,
            last_cwd: None,
        },
        short_id: String::new(),
        turn_count: 0,
        latest_prompt: None,
        window_turn_count: None,
        window_start_turn_index: None,
        window_start_prompt: None,
        window_end_turn_index: None,
        window_end_prompt: None,
        model_tags: Vec::new(),
    }
}

fn turn_detail(session_id: &str, index: i64, model: &str) -> ConversationTurnDetail {
    ConversationTurnDetail {
        turn: ConversationTurn {
            id: format!("turn-{session_id}-{index}"),
            session_id: session_id.to_string(),
            turn_index: index,
            prompt: "q".to_string(),
            started_at: "2026-11-01T00:00:00Z".to_string(),
            imported_at: "2026-11-01T00:00:00Z".to_string(),
            model: Some(model.to_string()),
            ..Default::default()
        },
        parts: Vec::new(),
        projected_content_nodes: Vec::new(),
        resolved_skill_mentions: Vec::new(),
    }
}

fn session_detail(
    session_id: &str,
    turns: Vec<ConversationTurnDetail>,
) -> ConversationSessionDetail {
    ConversationSessionDetail {
        session: list_item(session_id).session,
        short_id: String::new(),
        turns,
        resolved_model_tags: BTreeMap::new(),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn resolve_matching_raw_models_requires_requested_tags() {
    let pool = create_test_pool().await;
    save_model_tags_sqlx(&pool, &[tag("tag_plan", "规划")])
        .await
        .expect("save catalog");

    assert!(resolve_matching_raw_models_for_tags(&pool, None)
        .await
        .expect("no request")
        .is_none());
    assert_eq!(
        resolve_matching_raw_models_for_tags(&pool, Some(&["  ".to_string()]))
            .await
            .expect("blank ids"),
        None
    );
    assert_eq!(
        resolve_matching_raw_models_for_tags(&pool, Some(&["tag_missing".to_string()]))
            .await
            .expect("unknown tag"),
        Some(Vec::new())
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn resolve_matching_raw_models_reverses_tags_into_normalized_models() {
    let pool = create_test_pool().await;
    save_model_tags_sqlx(&pool, &[tag("tag_plan", "规划")])
        .await
        .expect("save catalog");
    upsert_local_model_tag_ids_sqlx(&pool, "gemini-4-neon", &["tag_plan".to_string()])
        .await
        .expect("tag base");
    // 观测到的原始拼写（大小写/空白变体）必须被反推出来并规范化。
    seed_turn(&pool, "session-a", 0, "Gemini-4-Neon", None).await;
    seed_turn(&pool, "session-a", 1, "gpt-5", None).await;
    // 只在改绑台账里出现过、从未落过轮次的原始名也要覆盖。
    seed_rebind(&pool, "Planning Model", "gemini-4-neon").await;

    let models = resolve_matching_raw_models_for_tags(&pool, Some(&["tag_plan".to_string()]))
        .await
        .expect("resolve")
        .expect("filtering requested");

    assert_eq!(
        models,
        vec!["gemini-4-neon".to_string(), "planning model".to_string()]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn resolve_matching_raw_models_is_empty_without_any_catalog() {
    let pool = create_test_pool().await;
    seed_turn(&pool, "session-a", 0, "gemini-4-neon", None).await;

    assert_eq!(
        resolve_matching_raw_models_for_tags(&pool, Some(&["tag_plan".to_string()]))
            .await
            .expect("resolve"),
        Some(Vec::new())
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn list_hydration_prefers_non_system_turns_and_falls_back_to_all() {
    let pool = create_test_pool().await;
    save_model_tags_sqlx(&pool, &[tag("tag_plan", "规划")])
        .await
        .expect("save catalog");
    upsert_local_model_tag_ids_sqlx(&pool, "gemini-4-neon", &["tag_plan".to_string()])
        .await
        .expect("tag base");

    // 混合会话：1 条常规轮 + 1 条系统轮 → 只统计常规轮。
    seed_turn(&pool, "session-mixed", 0, "gemini-4-neon", None).await;
    seed_turn(&pool, "session-mixed", 1, "gemini-4-neon", Some("system")).await;
    // 全系统会话：回退统计全部轮。
    seed_turn(&pool, "session-system", 0, "gemini-4-neon", Some("system")).await;
    seed_turn(&pool, "session-system", 1, "gemini-4-neon", Some("system")).await;
    // 无标签模型的会话：保持空。
    seed_turn(&pool, "session-plain", 0, "gpt-5", None).await;

    let mut items = vec![
        list_item(&canonical_id("session-mixed")),
        list_item(&canonical_id("session-system")),
        list_item(&canonical_id("session-plain")),
    ];
    hydrate_session_list_model_tags(&pool, ConversationRecordKind::Session, &mut items)
        .await
        .expect("hydrate list");

    assert_eq!(items[0].model_tags.len(), 1);
    assert_eq!(items[0].model_tags[0].id, "tag_plan");
    assert_eq!(items[0].model_tags[0].turn_count, 1);
    assert_eq!(
        items[0].model_tags[0].matched_models,
        vec!["gemini-4-neon".to_string()]
    );
    assert_eq!(items[1].model_tags[0].turn_count, 2);
    assert!(items[2].model_tags.is_empty());
}

fn canonical_id(id_hint: &str) -> String {
    let (head, tail) = crate::model::id::split_session_id_for_storage(id_hint, "src", id_hint);
    crate::model::id::format_canonical_session_id(ConversationRecordKind::Session, &head, &tail)
}

#[tokio::test(flavor = "multi_thread")]
async fn list_hydration_is_a_noop_without_catalog() {
    let pool = create_test_pool().await;
    seed_turn(&pool, "session-a", 0, "gemini-4-neon", None).await;
    let mut items = vec![list_item("session-a")];

    hydrate_session_list_model_tags(&pool, ConversationRecordKind::Session, &mut items)
        .await
        .expect("hydrate list");

    assert!(items[0].model_tags.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn detail_hydration_builds_a_trimmed_deduplicated_dictionary() {
    let pool = create_test_pool().await;
    save_model_tags_sqlx(&pool, &[tag("tag_plan", "规划"), tag("tag_exec", "执行")])
        .await
        .expect("save catalog");
    upsert_local_model_tag_ids_sqlx(&pool, "gemini-4-neon", &["tag_plan".to_string()])
        .await
        .expect("tag base");
    upsert_local_model_tag_ids_sqlx(&pool, "gpt-5", &["tag_exec".to_string()])
        .await
        .expect("tag exec");

    let mut detail = session_detail(
        "session-a",
        vec![
            turn_detail("session-a", 0, "gemini-4-neon"),
            turn_detail("session-a", 1, " gemini-4-neon "),
            turn_detail("session-a", 2, "gpt-5"),
            turn_detail("session-a", 3, "claude-opus-4-6"),
        ],
    );
    hydrate_session_detail_model_tags(&pool, &mut detail)
        .await
        .expect("hydrate detail");

    assert_eq!(detail.resolved_model_tags.len(), 2);
    assert_eq!(
        detail
            .resolved_model_tags
            .get("gemini-4-neon")
            .expect("gemini tags"),
        &vec![tag("tag_plan", "规划")]
    );
    assert_eq!(
        detail.resolved_model_tags.get("gpt-5").expect("gpt tags"),
        &vec![tag("tag_exec", "执行")]
    );
    assert!(!detail.resolved_model_tags.contains_key("claude-opus-4-6"));
}

#[tokio::test(flavor = "multi_thread")]
async fn dated_base_tag_display_and_filter_stay_consistent() {
    let pool = create_test_pool().await;
    save_model_tags_sqlx(&pool, &[tag("tag_dated", "日期模型")])
        .await
        .expect("save catalog");
    upsert_local_model_tag_ids_sqlx(&pool, "custom-rebind-20260501", &["tag_dated".to_string()])
        .await
        .expect("tag dated base");
    seed_turn(&pool, "session-dated", 0, "custom-rebind", None).await;

    let mut items = vec![list_item(&canonical_id("session-dated"))];
    hydrate_session_list_model_tags(&pool, ConversationRecordKind::Session, &mut items)
        .await
        .expect("hydrate list");
    assert_eq!(items[0].model_tags.len(), 1);
    assert_eq!(items[0].model_tags[0].id, "tag_dated");

    let filtered = resolve_matching_raw_models_for_tags(&pool, Some(&["tag_dated".to_string()]))
        .await
        .expect("filter dated tag")
        .expect("filtering requested");
    assert_eq!(filtered, vec!["custom-rebind".to_string()]);
}

use super::*;
use crate::backend::domain::conversations::id::{
    derive_session_id_parts, derive_turn_id, format_canonical_session_id,
};
use crate::backend::domain::conversations::triad::TriadPart;
use crate::backend::domain::ConversationRecordKind;
use crate::backend::store::test_support::{
    create_test_pool, seed_three_tier_session_sqlx, seed_three_tier_turn_sqlx, SeedSessionRow,
    SeedTurnRow,
};
use sqlx::AssertSqlSafe;

const ADAPTER: &str = "adp-1";
const SOURCE: &str = "src-1";

async fn seed_source(pool: &SqlitePool) {
    sqlx::query(AssertSqlSafe(format!(
        "INSERT INTO conversation_streams (id, adapter_id, name, kind, location, created_at, updated_at) \
         VALUES ('{SOURCE}', '{ADAPTER}', 'Source', 'fs', '/path', '2026-10-01T00:00:00Z', '2026-10-01T00:00:00Z')"
    )))
    .execute(pool)
    .await
    .expect("seed source");
}

fn canonical_sid(kind: ConversationRecordKind, label: &str) -> String {
    let ext = format!("ext-{label}");
    let (head, tail) = derive_session_id_parts(SOURCE, &ext);
    format_canonical_session_id(kind, &head, &tail)
}

fn canonical_tid(kind: ConversationRecordKind, label: &str, turn_index: i64) -> String {
    let prefix = match kind {
        ConversationRecordKind::Session => "conversation-turn",
        ConversationRecordKind::Web => "web-record-turn",
    };
    derive_turn_id(prefix, &canonical_sid(kind, label), turn_index)
}

async fn seed_session(pool: &SqlitePool, label: &str, imported_at: &str) -> String {
    let ext = format!("ext-{label}");
    let title = format!("Title {label}");
    let (canonical, _) = seed_three_tier_session_sqlx(
        pool,
        &SeedSessionRow {
            kind: ConversationRecordKind::Session,
            source_id: SOURCE,
            adapter_id: ADAPTER,
            external_id: &ext,
            title: &title,
            project_path: Some("/path/project"),
            created_at: imported_at,
            imported_at,
            ..Default::default()
        },
    )
    .await
    .expect("seed session");
    canonical
}

async fn seed_web_session(pool: &SqlitePool, label: &str, imported_at: &str) -> String {
    let ext = format!("ext-{label}");
    let title = format!("Title {label}");
    let (canonical, _) = seed_three_tier_session_sqlx(
        pool,
        &SeedSessionRow {
            kind: ConversationRecordKind::Web,
            source_id: SOURCE,
            adapter_id: ADAPTER,
            external_id: &ext,
            title: &title,
            created_at: imported_at,
            imported_at,
            ..Default::default()
        },
    )
    .await
    .expect("seed web session");
    canonical
}

async fn seed_turn(
    pool: &SqlitePool,
    kind: ConversationRecordKind,
    label: &str,
    turn_index: i64,
    started_at: Option<&str>,
    imported_at: &str,
    parts: Vec<TriadPart>,
) -> String {
    let ext = format!("ext-{label}");
    let (head, tail) = derive_session_id_parts(SOURCE, &ext);
    let canonical = format_canonical_session_id(kind, &head, &tail);
    let prompt = format!("prompt {label} {turn_index}");
    seed_three_tier_turn_sqlx(
        pool,
        &SeedTurnRow {
            kind,
            session_id: head,
            canonical_session_id: &canonical,
            turn_index,
            prompt: &prompt,
            started_at: started_at.unwrap_or(imported_at),
            imported_at,
            parts,
            ..Default::default()
        },
    )
    .await
    .expect("seed turn")
}

fn scope() -> MemoryScope {
    MemoryScope {
        app_id: None,
        source_id: None,
        project_path: None,
        session_id: None,
    }
}

async fn recall(
    pool: &SqlitePool,
    scope: &MemoryScope,
    since: Option<&str>,
    until: Option<&str>,
    limit: usize,
    offset: usize,
) -> (usize, Vec<MemoryRecallTurnRef>) {
    list_memory_recall_turn_refs_sqlx(pool, scope, since, until, true, limit, offset)
        .await
        .expect("list recall refs")
}

#[tokio::test]
async fn recall_units_locate_by_first_turn_started_at_not_import_time() {
    let pool = create_test_pool().await;
    seed_source(&pool).await;
    seed_session(&pool, "s-1", "2026-10-23T00:00:00Z").await;
    let q1 = seed_turn(
        &pool,
        ConversationRecordKind::Session,
        "s-1",
        0,
        Some("2026-10-20T09:00:00Z"),
        "2026-10-23T00:00:00Z",
        Vec::new(),
    )
    .await;

    let (total, refs) = recall(&pool, &scope(), Some("2026-10-21T00:00:00Z"), None, 10, 0).await;
    assert_eq!(total, 0);
    assert!(refs.is_empty());

    let (total, refs) = recall(&pool, &scope(), Some("2026-10-20T09:00:00Z"), None, 10, 0).await;
    assert_eq!(total, 1);
    assert_eq!(refs.len(), 1);
    assert_eq!(refs[0].turn_id, q1);
}

#[tokio::test]
async fn recall_units_are_positioned_by_started_at_and_count_each_group_once() {
    let pool = create_test_pool().await;
    seed_source(&pool).await;
    seed_session(&pool, "s-1", "2026-10-22T10:00:00Z").await;
    let qa = seed_turn(
        &pool,
        ConversationRecordKind::Session,
        "s-1",
        0,
        Some("2026-10-22T10:00:00Z"),
        "2026-10-22T10:00:00Z",
        Vec::new(),
    )
    .await;
    let qb = seed_turn(
        &pool,
        ConversationRecordKind::Session,
        "s-1",
        1,
        Some("2026-10-22T11:00:00Z"),
        "2026-10-22T10:00:00Z",
        Vec::new(),
    )
    .await;
    let qc = seed_turn(
        &pool,
        ConversationRecordKind::Session,
        "s-1",
        2,
        Some("2026-10-22T12:00:00Z"),
        "2026-10-22T10:00:00Z",
        Vec::new(),
    )
    .await;

    let (total, refs) = recall(
        &pool,
        &scope(),
        Some("2026-10-22T00:00:00Z"),
        Some("2026-10-23T00:00:00Z"),
        10,
        0,
    )
    .await;
    assert_eq!(total, 3);
    assert_eq!(refs.len(), 3);
    assert_eq!(refs[0].turn_id, qc);
    assert_eq!(refs[0].turn_index, 2);
    assert_eq!(refs[1].turn_id, qb);
    assert_eq!(refs[1].turn_index, 1);
    assert_eq!(refs[2].turn_id, qa);
    assert_eq!(refs[2].turn_index, 0);

    let (total, refs) = recall(&pool, &scope(), None, Some("2026-10-22T09:59:59Z"), 10, 0).await;
    assert_eq!(total, 0);
    assert!(refs.is_empty());
}

#[tokio::test]
async fn recall_window_bounds_are_inclusive_on_both_ends() {
    let pool = create_test_pool().await;
    seed_source(&pool).await;
    seed_session(&pool, "s-1", "2026-10-23T00:00:00Z").await;
    seed_turn(
        &pool,
        ConversationRecordKind::Session,
        "s-1",
        0,
        Some("2026-10-20T09:00:00Z"),
        "2026-10-23T00:00:00Z",
        Vec::new(),
    )
    .await;

    let (total, _) = recall(
        &pool,
        &scope(),
        Some("2026-10-20T09:00:00Z"),
        Some("2026-10-20T09:00:00Z"),
        10,
        0,
    )
    .await;
    assert_eq!(total, 1, "边界值本身应命中");

    let (total, _) = recall(&pool, &scope(), Some("2026-10-20T09:00:01Z"), None, 10, 0).await;
    assert_eq!(total, 0, "窗口起点之后不命中");

    let (total, _) = recall(&pool, &scope(), None, Some("2026-10-20T08:59:59Z"), 10, 0).await;
    assert_eq!(total, 0, "窗口终点之前不命中");
}

#[tokio::test]
async fn recall_window_compares_normalized_utc_instants() {
    let pool = create_test_pool().await;
    seed_source(&pool).await;
    seed_session(&pool, "s-utc", "2026-10-23T00:00:00Z").await;
    seed_session(&pool, "s-offset", "2026-10-23T00:00:00Z").await;
    let q_utc = seed_turn(
        &pool,
        ConversationRecordKind::Session,
        "s-utc",
        0,
        Some("2026-10-20T09:00:00+08:00"),
        "2026-10-23T00:00:00Z",
        Vec::new(),
    )
    .await;
    let q_offset = seed_turn(
        &pool,
        ConversationRecordKind::Session,
        "s-offset",
        0,
        Some("2026-10-20T00:30:00+08:00"),
        "2026-10-23T00:00:00Z",
        Vec::new(),
    )
    .await;

    let (total, refs) = recall(
        &pool,
        &scope(),
        Some("2026-10-20T01:00:00Z"),
        Some("2026-10-20T01:00:00Z"),
        10,
        0,
    )
    .await;
    assert_eq!(total, 1);
    assert_eq!(refs[0].turn_id, q_utc);

    let (total, refs) = recall(
        &pool,
        &scope(),
        Some("2026-10-19T16:30:00Z"),
        Some("2026-10-19T16:30:00Z"),
        10,
        0,
    )
    .await;
    assert_eq!(total, 1);
    assert_eq!(refs[0].turn_id, q_offset);

    let (total, _) = recall(&pool, &scope(), Some("2026-10-20T00:00:00Z"), None, 10, 0).await;
    assert_eq!(total, 1, "偏移时刻归一后只有 s-utc 落在 10-20 之后");
}

#[tokio::test]
async fn recall_pagination_is_stable_for_same_second_units() {
    let pool = create_test_pool().await;
    seed_source(&pool).await;
    let sa = seed_session(&pool, "s-a", "2026-10-23T00:00:00Z").await;
    let sb = seed_session(&pool, "s-b", "2026-10-23T00:00:00Z").await;
    let sc = seed_session(&pool, "s-c", "2026-10-23T00:00:00Z").await;
    for label in ["s-b", "s-a", "s-c"] {
        seed_turn(
            &pool,
            ConversationRecordKind::Session,
            label,
            0,
            Some("2026-10-20T09:00:00Z"),
            "2026-10-23T00:00:00Z",
            Vec::new(),
        )
        .await;
    }

    let (total, first) = recall(&pool, &scope(), None, None, 2, 0).await;
    assert_eq!(total, 3);
    let (_, second) = recall(&pool, &scope(), None, None, 2, 2).await;
    let (_, repeated) = recall(&pool, &scope(), None, None, 2, 0).await;

    let mut expected_all = [sa, sb, sc];
    expected_all.sort();
    let order = |refs: &[MemoryRecallTurnRef]| {
        refs.iter()
            .map(|item| item.session_id.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(order(&first), expected_all[..2].to_vec());
    assert_eq!(order(&second), expected_all[2..].to_vec());
    assert_eq!(
        order(&first),
        order(&repeated),
        "同一秒并列时分页顺序必须稳定"
    );
}

#[tokio::test]
async fn recall_enumerates_web_records_symmetrically_and_skips_them_for_project_scope() {
    let pool = create_test_pool().await;
    seed_source(&pool).await;
    let s1 = seed_session(&pool, "s-1", "2026-10-23T00:00:00Z").await;
    seed_turn(
        &pool,
        ConversationRecordKind::Session,
        "s-1",
        0,
        Some("2026-10-20T09:00:00Z"),
        "2026-10-23T00:00:00Z",
        Vec::new(),
    )
    .await;
    seed_web_session(&pool, "w-1", "2026-10-23T00:00:00Z").await;
    let q_web = seed_turn(
        &pool,
        ConversationRecordKind::Web,
        "w-1",
        0,
        Some("2026-10-21T09:00:00Z"),
        "2026-10-23T00:00:00Z",
        Vec::new(),
    )
    .await;

    let (total, refs) = recall(&pool, &scope(), None, None, 10, 0).await;
    assert_eq!(total, 2);
    assert_eq!(refs[0].record_kind, MemoryRecordKind::Web);
    assert_eq!(refs[0].turn_id, q_web);
    assert_eq!(refs[1].record_kind, MemoryRecordKind::Session);

    let project_scope = MemoryScope {
        project_path: Some("/path/project".to_string()),
        ..scope()
    };
    let (total, refs) = recall(&pool, &project_scope, None, None, 10, 0).await;
    assert_eq!(total, 1);
    assert_eq!(refs[0].session_id, s1);
}

#[tokio::test]
async fn load_recall_parts_matches_turn_ids_for_both_session_and_web() {
    let pool = create_test_pool().await;
    seed_source(&pool).await;
    seed_session(&pool, "s-parts", "2026-10-23T00:00:00Z").await;
    let s_tid = seed_turn(
        &pool,
        ConversationRecordKind::Session,
        "s-parts",
        0,
        Some("2026-10-20T09:00:00Z"),
        "2026-10-23T00:00:00Z",
        vec![TriadPart {
            part_index: 0,
            kind: "text".to_string(),
            content: Some("hello world".to_string()),
            attrs_json: Some("{}".to_string()),
            translated_text: None,
        }],
    )
    .await;
    seed_web_session(&pool, "w-parts", "2026-10-23T00:00:00Z").await;
    let w_tid = seed_turn(
        &pool,
        ConversationRecordKind::Web,
        "w-parts",
        0,
        Some("2026-10-21T09:00:00Z"),
        "2026-10-23T00:00:00Z",
        vec![TriadPart {
            part_index: 0,
            kind: "answer".to_string(),
            content: Some("web response".to_string()),
            attrs_json: None,
            translated_text: None,
        }],
    )
    .await;

    let parts = load_recall_parts_for_turns_sqlx(
        &pool,
        MemoryRecordKind::Session,
        std::slice::from_ref(&s_tid),
    )
    .await
    .expect("load session recall parts");
    assert_eq!(parts.len(), 1);
    assert_eq!(parts[0].turn_id, s_tid);
    assert_eq!(parts[0].text.as_deref(), Some("hello world"));

    let web_parts = load_recall_parts_for_turns_sqlx(
        &pool,
        MemoryRecordKind::Web,
        std::slice::from_ref(&w_tid),
    )
    .await
    .expect("load web recall parts");
    assert_eq!(web_parts.len(), 1);
    assert_eq!(web_parts[0].turn_id, w_tid);
    assert_eq!(web_parts[0].text.as_deref(), Some("web response"));

    let (_, refs) = recall(&pool, &scope(), None, None, 10, 0).await;
    let turn_ids: Vec<_> = refs.iter().map(|r| r.turn_id.as_str()).collect();
    assert!(
        turn_ids.contains(&canonical_tid(ConversationRecordKind::Session, "s-parts", 0).as_str())
    );
    assert!(turn_ids.contains(&canonical_tid(ConversationRecordKind::Web, "w-parts", 0).as_str()));
}

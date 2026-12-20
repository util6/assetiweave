use super::*;
use crate::backend::store::conversations::conversation_repo::outline::resolve_outline_target_sqlx;
use crate::backend::store::database_pool::{open_migrated_database, DatabasePoolProfile};

fn temp_db_path(label: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!(
        "assetiweave-short-id-{label}-{}.db",
        uuid::Uuid::new_v4()
    ))
}

fn cleanup_db(path: &std::path::Path) {
    let _ = std::fs::remove_file(path);
    let _ = std::fs::remove_file(path.with_extension("db-wal"));
    let _ = std::fs::remove_file(path.with_extension("db-shm"));
}

async fn seed_session(pool: &SqlitePool, id: &str, ext: &str, title: &str) {
    let (head, tail) =
        crate::backend::domain::conversations::id::parse_canonical_session_id_parts(id)
            .expect("canonical session id");
    sqlx::query(
        "INSERT INTO conversation_adapters \
         (id, name, kind, version, enabled, trust_state, capabilities, input_kinds, card_kinds_json, created_at, updated_at) \
         VALUES ('sid-ad', 'SID', 'external', '1.0.0', 1, 'trusted', '[]', '[]', '[]', '2026-12-20T00:00:00Z', '2026-12-20T00:00:00Z') \
         ON CONFLICT(id) DO NOTHING",
    )
    .execute(pool)
    .await
    .expect("seed adapter");
    sqlx::query(
        "INSERT INTO conversation_streams \
         (id, adapter_id, name, kind, location, created_at, updated_at) \
         VALUES ('sid-src', 'sid-ad', 'SID', 'directory', '/tmp/sid', '2026-12-20T00:00:00Z', '2026-12-20T00:00:00Z') \
         ON CONFLICT(id) DO NOTHING",
    )
    .execute(pool)
    .await
    .expect("seed stream");
    sqlx::query(
        "INSERT INTO conversation_sessions \
         (session_id, id_hash_tail, source_id, adapter_id, external_id, title, missing, created_at, imported_at, execution_origin, user_visible) \
         VALUES (?1, ?2, 'sid-src', 'sid-ad', ?3, ?4, 0, '2026-12-20T00:00:00Z', '2026-12-20T00:00:00Z', 'user', 1)",
    )
    .bind(head.as_slice())
    .bind(tail.as_slice())
    .bind(ext)
    .bind(title)
    .execute(pool)
    .await
    .expect("seed session");
}

#[tokio::test]
async fn colliding_8_hex_sessions_auto_extend_only_colliding_entries_and_emit_ambiguous_id() {
    let db_path = temp_db_path("session-collision");
    let db = open_migrated_database(&db_path, DatabasePoolProfile::ResidentHost)
        .await
        .expect("open db");
    let wpool = db.write_pool().expect("write pool");
    let rpool = db.read_pool();

    let s_a = format!("conversation-session-deadbeef01{}", "a".repeat(54));
    let s_b = format!("conversation-session-deadbeef02{}", "b".repeat(54));
    let s_clean = format!("conversation-session-1234567890{}", "c".repeat(54));

    seed_session(wpool, &s_a, "ext-a", "Alpha Collision Session").await;
    seed_session(wpool, &s_b, "ext-b", "Beta Collision Session").await;
    seed_session(wpool, &s_clean, "ext-c", "Clean Unique Session").await;

    let map = resolve_unique_short_ids_for_table_sqlx(
        rpool,
        "conversation_sessions",
        "conversation-session-",
        &[s_a.clone(), s_b.clone(), s_clean.clone()],
        SESSION_SHORT_ID_BASE_LEN,
    )
    .await
    .expect("resolve short ids");

    assert_eq!(map.get(&s_a).map(String::as_str), Some("deadbeef01"));
    assert_eq!(map.get(&s_b).map(String::as_str), Some("deadbeef02"));
    assert_eq!(
        map.get(&s_clean).map(String::as_str),
        Some("12345678"),
        "non-colliding sibling must remain 8 chars"
    );

    let err = resolve_outline_target_sqlx(rpool, "deadbeef")
        .await
        .expect_err("ambiguous prefix must error");
    match err {
        StoreError::AmbiguousId { candidates, .. } => {
            assert_eq!(candidates.len(), 2);
            let mut prefixes: Vec<_> = candidates
                .iter()
                .map(|c| c.min_unique_prefix.as_str())
                .collect();
            prefixes.sort();
            assert_eq!(prefixes, vec!["deadbeef01", "deadbeef02"]);
            assert!(candidates
                .iter()
                .any(|c| c.title.as_deref() == Some("Alpha Collision Session")));
            assert!(candidates
                .iter()
                .any(|c| c.title.as_deref() == Some("Beta Collision Session")));
        }
        other => panic!("expected StoreError::AmbiguousId, got {other:?}"),
    }

    // 6-char unambiguous prefix resolves cleanly.
    let resolved = resolve_outline_target_sqlx(rpool, "123456")
        .await
        .expect("6-char prefix should resolve");
    assert_eq!(
        resolved,
        super::super::outline::ResolvedOutlineTarget::Session {
            record_kind: crate::backend::domain::ConversationRecordKind::Session,
            session_id: s_clean,
        }
    );

    // < 6-char hex prefix is rejected explicitly.
    let too_short = resolve_outline_target_sqlx(rpool, "12345")
        .await
        .expect_err("5-char hex prefix must fail validation");
    assert!(matches!(too_short, StoreError::Validation(_)));

    rpool.close().await;
    wpool.close().await;
    cleanup_db(&db_path);
}

#[tokio::test]
async fn card_short_id_defaults_to_12_hex_and_extends_on_12_hex_collision() {
    let db_path = temp_db_path("card-collision");
    let db = open_migrated_database(&db_path, DatabasePoolProfile::ResidentHost)
        .await
        .expect("open db");
    let wpool = db.write_pool().expect("write pool");
    let rpool = db.read_pool();

    let sid = format!("conversation-session-abcdef01{}", "0".repeat(56));
    seed_session(wpool, &sid, "ext-card", "Card Test").await;
    let tid1 = crate::backend::domain::derive_conversation_turn_id(&sid, 0);
    let tid2 = crate::backend::domain::derive_conversation_turn_id(&sid, 1);
    let (head, _) =
        crate::backend::domain::conversations::id::parse_canonical_session_id_parts(&sid)
            .expect("canonical sid");
    for (tid, idx) in [(&tid1, 0i64), (&tid2, 1i64)] {
        let id_key = crate::backend::domain::conversations::id::derive_turn_id_key(tid).unwrap();
        let ch = [idx as u8; 32];
        sqlx::query(
            "INSERT INTO conversation_turns \
             (session_id, turn_index, id_key, started_at, imported_at, content_hash) \
             VALUES (?1, ?2, ?3, '2026-12-20T00:00:00Z', '2026-12-20T00:00:00Z', ?4)",
        )
        .bind(head.as_slice())
        .bind(idx)
        .bind(id_key.as_slice())
        .bind(ch.as_slice())
        .execute(wpool)
        .await
        .expect("seed turn");
    }

    let c1 = crate::backend::domain::derive_conversation_part_id(&tid1, 0);
    let c2 = crate::backend::domain::derive_conversation_part_id(&tid2, 0);
    let k1 = crate::backend::domain::derive_part_id_key(&c1).expect("k1");
    let k2 = crate::backend::domain::derive_part_id_key(&c2).expect("k2");
    for (turn_index, k) in [(0i64, k1), (1i64, k2)] {
        sqlx::query(
            "INSERT INTO conversation_part_index (id_key, session_id, turn_index, part_index) \
             VALUES (?1, ?2, ?3, 0)",
        )
        .bind(k.as_slice())
        .bind(head.as_slice())
        .bind(turn_index)
        .execute(wpool)
        .await
        .expect("seed part index");
    }

    let s1 = resolve_unique_card_short_id_sqlx(rpool, &c1)
        .await
        .expect("resolve card 1");
    assert_eq!(s1.len(), 12);
    assert_eq!(
        s1,
        crate::backend::domain::conversation_card_id_fragment(&c1)
    );

    rpool.close().await;
    wpool.close().await;
    cleanup_db(&db_path);
}

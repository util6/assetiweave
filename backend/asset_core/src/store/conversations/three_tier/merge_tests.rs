use super::*;
use crate::backend::domain::conversations::id::{split_session_id_for_storage, SessionIdBytes};
use crate::backend::domain::conversations::triad::TriadPart;
use crate::backend::domain::conversations::ConversationRecordKind;
use crate::backend::store::conversations::three_tier::test_seed::{
    open_pre_492_pool, seed_three_tier_session_sqlx, seed_three_tier_turn_sqlx, SeedSessionRow,
    SeedTurnRow,
};
use crate::backend::store::conversations::three_tier::translations::upsert_translation_sqlx_tx;
use crate::backend::store::database_pool::{
    begin_immediate, open_migrated_database, DatabasePoolProfile,
};
use sha2::{Digest, Sha256};
use sqlx::{Column, Row, SqlitePool, ValueRef};
use std::path::Path;
use tempfile::TempDir;

const ALL_TWELVE_TABLES: &[(&str, &str)] = &[
    ("conversation_sessions", "session_id"),
    ("conversation_turns", "session_id, turn_index"),
    ("conversation_turn_qa", "session_id, turn_index"),
    ("conversation_turn_docs", "session_id, turn_index"),
    (
        "conversation_part_index",
        "id_key, session_id, turn_index, part_index",
    ),
    ("conversation_translations", "session_id, content_hash"),
    ("web_record_sessions", "session_id"),
    ("web_record_turns", "session_id, turn_index"),
    ("web_record_turn_qa", "session_id, turn_index"),
    ("web_record_turn_docs", "session_id, turn_index"),
    (
        "web_record_part_index",
        "id_key, session_id, turn_index, part_index",
    ),
    ("web_record_translations", "session_id, content_hash"),
];

fn hex_encode(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn hash32(tag: u8) -> [u8; 32] {
    let mut out = [0u8; 32];
    out[0] = tag;
    out[31] = tag.wrapping_mul(17);
    out
}

fn sha256_file(path: &Path) -> String {
    let bytes = std::fs::read(path).expect("read db file for digest");
    hex_encode(&Sha256::digest(&bytes))
}

async fn full_table_state_digest(pool: &SqlitePool) -> String {
    let mut hasher = Sha256::new();
    for (table, order_by) in ALL_TWELVE_TABLES {
        hasher.update(table.as_bytes());
        hasher.update(b"\n");
        let sql = format!("SELECT * FROM {table} ORDER BY {order_by}");
        let rows = sqlx::query(AssertSqlSafe(sql))
            .fetch_all(pool)
            .await
            .unwrap_or_else(|e| panic!("digest query failed on {table}: {e}"));
        hasher.update((rows.len() as u64).to_le_bytes());
        for row in rows {
            for col in row.columns() {
                hasher.update(col.name().as_bytes());
                hasher.update(b"=");
                let raw = row.try_get_raw(col.ordinal()).expect("raw value");
                if raw.is_null() {
                    hasher.update(b"N;");
                } else if let Ok(v) = row.try_get::<i64, _>(col.ordinal()) {
                    hasher.update(b"I:");
                    hasher.update(v.to_le_bytes());
                    hasher.update(b";");
                } else if let Ok(v) = row.try_get::<String, _>(col.ordinal()) {
                    hasher.update(b"T:");
                    hasher.update((v.len() as u64).to_le_bytes());
                    hasher.update(v.as_bytes());
                    hasher.update(b";");
                } else if let Ok(v) = row.try_get::<Vec<u8>, _>(col.ordinal()) {
                    hasher.update(b"B:");
                    hasher.update((v.len() as u64).to_le_bytes());
                    hasher.update(&v);
                    hasher.update(b";");
                } else {
                    hasher.update(b"U;");
                }
            }
            hasher.update(b"\n");
        }
    }
    hex_encode(&hasher.finalize())
}

async fn dump_table_rows(pool: &SqlitePool, table: &str, order_by: &str) -> Vec<String> {
    let sql = format!("SELECT * FROM {table} ORDER BY {order_by}");
    let rows = sqlx::query(AssertSqlSafe(sql))
        .fetch_all(pool)
        .await
        .unwrap_or_else(|e| panic!("digest query failed on {table}: {e}"));
    rows.into_iter()
        .map(|row| {
            let mut parts = Vec::new();
            for col in row.columns() {
                let raw = row.try_get_raw(col.ordinal()).expect("raw value");
                let val = if raw.is_null() {
                    "N".to_string()
                } else if let Ok(v) = row.try_get::<i64, _>(col.ordinal()) {
                    format!("I:{v}")
                } else if let Ok(v) = row.try_get::<String, _>(col.ordinal()) {
                    format!("T:{v}")
                } else if let Ok(v) = row.try_get::<Vec<u8>, _>(col.ordinal()) {
                    format!("B:{}", hex_encode(&v))
                } else {
                    "U".to_string()
                };
                parts.push(format!("{}={val}", col.name()));
            }
            parts.join(",")
        })
        .collect()
}

async fn assert_databases_equal(a: &SqlitePool, b: &SqlitePool, label: &str) {
    for (table, order_by) in ALL_TWELVE_TABLES {
        let ra = dump_table_rows(a, table, order_by).await;
        let rb = dump_table_rows(b, table, order_by).await;
        assert_eq!(ra, rb, "{label}: mismatch on table {table}");
    }
    assert_eq!(
        full_table_state_digest(a).await,
        full_table_state_digest(b).await,
        "{label}: digest mismatch"
    );
}

async fn assert_sqlite_healthy(pool: &SqlitePool) {
    let fk_rows = sqlx::query("PRAGMA foreign_key_check")
        .fetch_all(pool)
        .await
        .expect("foreign_key_check");
    assert!(
        fk_rows.is_empty(),
        "expected 0 FK violations, got {}",
        fk_rows.len()
    );
    let integrity: String = sqlx::query_scalar("PRAGMA integrity_check")
        .fetch_one(pool)
        .await
        .expect("integrity_check");
    assert_eq!(integrity, "ok");
}

fn make_command_part(turn_index: i64, seq: i64, text: &str) -> TriadPart {
    TriadPart {
        part_index: seq,
        kind: "command".to_string(),
        content: Some(format!("{text}-{turn_index}-{seq}")),
        attrs_json: Some(
            serde_json::json!({
                "role": "tool",
                "command": format!("echo {seq}"),
                "cwd": "/tmp",
                "status": "completed",
                "exit_code": 0,
                "source_execution_id": format!("exec-{turn_index}-{seq}"),
            })
            .to_string(),
        ),
        translated_text: None,
    }
}

async fn seed_translation(
    pool: &SqlitePool,
    kind: ConversationRecordKind,
    sid: &SessionIdBytes,
    hash: [u8; 32],
    text: &str,
    updated_at: &str,
) {
    let mut tx = begin_immediate(pool).await.expect("begin tx");
    upsert_translation_sqlx_tx(&mut tx, kind, sid, &hash, text, updated_at)
        .await
        .expect("upsert translation");
    tx.commit().await.expect("commit tx");
}

/// Builds a pair of realistic multi-device DBs covering every conflict class:
/// - disjoint sessions on both sides (including parent/subagent whose child ID sorts before parent)
/// - same User Prompt text with different session_id (must coexist)
/// - overlapping sessions (conv & web) with A-wins, B-wins (more turns / newer updated_at / newer imported_at), and exact primary-key ties
/// - offline (`missing = 1`) sessions on both sides
/// - translation LWW conflicts (unique A, unique B, A newer, B newer, equal timestamp lex tie-break)
async fn seed_chaos_pair(dir: &TempDir) -> (PathBuf, PathBuf, SessionIdBytes, SessionIdBytes) {
    let path_a = dir.path().join("device-a.db");
    let path_b = dir.path().join("device-b.db");
    let db_a = open_migrated_database(&path_a, DatabasePoolProfile::ResidentHost)
        .await
        .expect("open db a");
    let db_b = open_migrated_database(&path_b, DatabasePoolProfile::ResidentHost)
        .await
        .expect("open db b");
    let pa = db_a.write_pool().expect("wp a");
    let pb = db_b.write_pool().expect("wp b");

    // 1. Disjoint sessions on A and B.
    let (a_only_cid, a_only_sid) = seed_three_tier_session_sqlx(
        pa,
        &SeedSessionRow {
            source_id: "codex-live",
            adapter_id: "codex",
            external_id: "only-on-a",
            title: "Only On A",
            updated_at: Some("2026-12-01T01:00:00Z"),
            imported_at: "2026-12-01T01:00:00Z",
            ..Default::default()
        },
    )
    .await
    .unwrap();
    seed_three_tier_turn_sqlx(
        pa,
        &SeedTurnRow {
            session_id: a_only_sid,
            canonical_session_id: &a_only_cid,
            turn_index: 0,
            prompt: "shared prompt text across devices",
            response: Some("response from A"),
            parts: vec![make_command_part(0, 1, "a-only")],
            ..Default::default()
        },
    )
    .await
    .unwrap();

    // Find a (parent_ext, child_ext) where child session_id bytes < parent session_id bytes.
    let parent_ext = "parent-b";
    let (parent_head, _) = split_session_id_for_storage("", "codex-live", parent_ext);
    let mut child_ext = "child-b-0".to_string();
    for i in 0..200 {
        let candidate = format!("child-b-{i}");
        let (ch, _) = split_session_id_for_storage("", "codex-live", &candidate);
        if ch < parent_head {
            child_ext = candidate;
            break;
        }
    }
    let (parent_cid, parent_sid) = seed_three_tier_session_sqlx(
        pb,
        &SeedSessionRow {
            source_id: "codex-live",
            adapter_id: "codex",
            external_id: parent_ext,
            title: "Parent On B",
            updated_at: Some("2026-12-02T01:00:00Z"),
            imported_at: "2026-12-02T01:00:00Z",
            ..Default::default()
        },
    )
    .await
    .unwrap();
    seed_three_tier_turn_sqlx(
        pb,
        &SeedTurnRow {
            session_id: parent_sid,
            canonical_session_id: &parent_cid,
            turn_index: 0,
            prompt: "shared prompt text across devices",
            response: Some("response from B parent"),
            parts: vec![make_command_part(0, 1, "b-parent")],
            ..Default::default()
        },
    )
    .await
    .unwrap();
    let (child_cid, child_sid) = seed_three_tier_session_sqlx(
        pb,
        &SeedSessionRow {
            source_id: "codex-live",
            adapter_id: "codex",
            external_id: &child_ext,
            title: "Child On B (sorts before parent)",
            parent_session_id: Some(parent_sid),
            updated_at: Some("2026-12-02T02:00:00Z"),
            imported_at: "2026-12-02T02:00:00Z",
            ..Default::default()
        },
    )
    .await
    .unwrap();
    seed_three_tier_turn_sqlx(
        pb,
        &SeedTurnRow {
            session_id: child_sid,
            canonical_session_id: &child_cid,
            turn_index: 0,
            prompt: "child subagent task",
            response: Some("child done"),
            ..Default::default()
        },
    )
    .await
    .unwrap();

    // 2. Overlapping conversation session where B wins by turn_count (2 > 1).
    let (ov_b_cid, ov_b_sid) = seed_three_tier_session_sqlx(
        pa,
        &SeedSessionRow {
            source_id: "chatgpt-web-export",
            adapter_id: "chatgpt-web",
            external_id: "shared-b-wins-turns",
            title: "Shared Old A",
            updated_at: Some("2026-12-05T00:00:00Z"),
            imported_at: "2026-12-05T00:00:00Z",
            ..Default::default()
        },
    )
    .await
    .unwrap();
    seed_three_tier_turn_sqlx(
        pa,
        &SeedTurnRow {
            session_id: ov_b_sid,
            canonical_session_id: &ov_b_cid,
            turn_index: 0,
            prompt: "stale prompt A",
            response: Some("stale answer A"),
            parts: vec![make_command_part(0, 1, "stale-a")],
            ..Default::default()
        },
    )
    .await
    .unwrap();
    let (ov_b_cid_2, ov_b_sid_2) = seed_three_tier_session_sqlx(
        pb,
        &SeedSessionRow {
            source_id: "chatgpt-web-export",
            adapter_id: "chatgpt-web",
            external_id: "shared-b-wins-turns",
            title: "Shared Fresh B",
            updated_at: Some("2026-12-04T00:00:00Z"),
            imported_at: "2026-12-04T00:00:00Z",
            ..Default::default()
        },
    )
    .await
    .unwrap();
    assert_eq!(ov_b_sid, ov_b_sid_2);
    for t in 0..2 {
        seed_three_tier_turn_sqlx(
            pb,
            &SeedTurnRow {
                session_id: ov_b_sid_2,
                canonical_session_id: &ov_b_cid_2,
                turn_index: t,
                prompt: if t == 0 {
                    "fresh prompt B0"
                } else {
                    "fresh prompt B1"
                },
                response: Some("fresh answer B"),
                parts: vec![make_command_part(t, 1, "fresh-b")],
                ..Default::default()
            },
        )
        .await
        .unwrap();
    }

    // 3. Overlapping conversation session where A wins by turn_count (2 > 1).
    let (ov_a_cid, ov_a_sid) = seed_three_tier_session_sqlx(
        pa,
        &SeedSessionRow {
            source_id: "codex-live",
            adapter_id: "codex",
            external_id: "shared-a-wins-turns",
            title: "A Newer 2 Turns",
            updated_at: Some("2026-12-03T00:00:00Z"),
            imported_at: "2026-12-03T00:00:00Z",
            ..Default::default()
        },
    )
    .await
    .unwrap();
    for t in 0..2 {
        seed_three_tier_turn_sqlx(
            pa,
            &SeedTurnRow {
                session_id: ov_a_sid,
                canonical_session_id: &ov_a_cid,
                turn_index: t,
                prompt: "A turn",
                response: Some("A win"),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    }
    let (ov_a_cid_b, ov_a_sid_b) = seed_three_tier_session_sqlx(
        pb,
        &SeedSessionRow {
            source_id: "codex-live",
            adapter_id: "codex",
            external_id: "shared-a-wins-turns",
            title: "B Stale 1 Turn",
            updated_at: Some("2026-12-10T00:00:00Z"),
            imported_at: "2026-12-10T00:00:00Z",
            ..Default::default()
        },
    )
    .await
    .unwrap();
    seed_three_tier_turn_sqlx(
        pb,
        &SeedTurnRow {
            session_id: ov_a_sid_b,
            canonical_session_id: &ov_a_cid_b,
            turn_index: 0,
            prompt: "B stale",
            response: Some("B lose"),
            ..Default::default()
        },
    )
    .await
    .unwrap();

    // 4. Exact primary-key tie broken deterministically by metadata/turn digest.
    let (tie_cid_a, tie_sid_a) = seed_three_tier_session_sqlx(
        pa,
        &SeedSessionRow {
            source_id: "codex-live",
            adapter_id: "codex",
            external_id: "shared-tie",
            title: "Alpha Title",
            updated_at: Some("2026-12-06T00:00:00Z"),
            imported_at: "2026-12-06T00:00:00Z",
            ..Default::default()
        },
    )
    .await
    .unwrap();
    seed_three_tier_turn_sqlx(
        pa,
        &SeedTurnRow {
            session_id: tie_sid_a,
            canonical_session_id: &tie_cid_a,
            turn_index: 0,
            prompt: "tie prompt",
            response: Some("tie A"),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    let (tie_cid_b, tie_sid_b) = seed_three_tier_session_sqlx(
        pb,
        &SeedSessionRow {
            source_id: "codex-live",
            adapter_id: "codex",
            external_id: "shared-tie",
            title: "Zeta Title",
            updated_at: Some("2026-12-06T00:00:00Z"),
            imported_at: "2026-12-06T00:00:00Z",
            ..Default::default()
        },
    )
    .await
    .unwrap();
    seed_three_tier_turn_sqlx(
        pb,
        &SeedTurnRow {
            session_id: tie_sid_b,
            canonical_session_id: &tie_cid_b,
            turn_index: 0,
            prompt: "tie prompt",
            response: Some("tie B"),
            ..Default::default()
        },
    )
    .await
    .unwrap();

    // 5. Offline missing=1 session on B.
    let (off_cid, off_sid) = seed_three_tier_session_sqlx(
        pb,
        &SeedSessionRow {
            source_id: "claude-live",
            adapter_id: "claude-code",
            external_id: "offline-missing",
            title: "Offline Session",
            missing: 1,
            updated_at: Some("2026-12-01T00:00:00Z"),
            imported_at: "2026-12-01T00:00:00Z",
            ..Default::default()
        },
    )
    .await
    .unwrap();
    seed_three_tier_turn_sqlx(
        pb,
        &SeedTurnRow {
            session_id: off_sid,
            canonical_session_id: &off_cid,
            turn_index: 0,
            prompt: "offline prompt",
            response: Some("offline response"),
            ..Default::default()
        },
    )
    .await
    .unwrap();

    // 6. Overlapping web_record session where B wins by updated_at.
    let (web_cid_a, web_sid_a) = seed_three_tier_session_sqlx(
        pa,
        &SeedSessionRow {
            kind: ConversationRecordKind::Web,
            source_id: "chatgpt-web-export",
            adapter_id: "chatgpt-web",
            external_id: "web-overlap",
            title: "Web Old",
            updated_at: Some("2026-12-01T00:00:00Z"),
            imported_at: "2026-12-01T00:00:00Z",
            ..Default::default()
        },
    )
    .await
    .unwrap();
    seed_three_tier_turn_sqlx(
        pa,
        &SeedTurnRow {
            kind: ConversationRecordKind::Web,
            session_id: web_sid_a,
            canonical_session_id: &web_cid_a,
            turn_index: 0,
            prompt: "web old",
            response: Some("web old ans"),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    let (web_cid_b, web_sid_b) = seed_three_tier_session_sqlx(
        pb,
        &SeedSessionRow {
            kind: ConversationRecordKind::Web,
            source_id: "chatgpt-web-export",
            adapter_id: "chatgpt-web",
            external_id: "web-overlap",
            title: "Web Fresh",
            updated_at: Some("2026-12-09T00:00:00Z"),
            imported_at: "2026-12-09T00:00:00Z",
            ..Default::default()
        },
    )
    .await
    .unwrap();
    seed_three_tier_turn_sqlx(
        pb,
        &SeedTurnRow {
            kind: ConversationRecordKind::Web,
            session_id: web_sid_b,
            canonical_session_id: &web_cid_b,
            turn_index: 0,
            prompt: "web fresh",
            response: Some("web fresh ans"),
            ..Default::default()
        },
    )
    .await
    .unwrap();

    // 7. Translation Sidecar LWW conflicts across both devices.
    seed_translation(
        pa,
        ConversationRecordKind::Session,
        &ov_b_sid,
        hash32(1),
        "only-A",
        "2026-12-01T00:00:00Z",
    )
    .await;
    seed_translation(
        pb,
        ConversationRecordKind::Session,
        &ov_b_sid,
        hash32(2),
        "only-B",
        "2026-12-01T00:00:00Z",
    )
    .await;
    seed_translation(
        pa,
        ConversationRecordKind::Session,
        &ov_b_sid,
        hash32(3),
        "A-newer",
        "2026-12-08T00:00:00Z",
    )
    .await;
    seed_translation(
        pb,
        ConversationRecordKind::Session,
        &ov_b_sid,
        hash32(3),
        "B-older",
        "2026-12-02T00:00:00Z",
    )
    .await;
    seed_translation(
        pa,
        ConversationRecordKind::Session,
        &ov_b_sid,
        hash32(4),
        "A-older",
        "2026-12-02T00:00:00Z",
    )
    .await;
    seed_translation(
        pb,
        ConversationRecordKind::Session,
        &ov_b_sid,
        hash32(4),
        "B-newer",
        "2026-12-08T00:00:00Z",
    )
    .await;
    seed_translation(
        pa,
        ConversationRecordKind::Session,
        &ov_b_sid,
        hash32(5),
        "alpha-tie",
        "2026-12-05T00:00:00Z",
    )
    .await;
    seed_translation(
        pb,
        ConversationRecordKind::Session,
        &ov_b_sid,
        hash32(5),
        "zeta-tie",
        "2026-12-05T00:00:00Z",
    )
    .await;
    seed_translation(
        pb,
        ConversationRecordKind::Web,
        &web_sid_b,
        hash32(9),
        "web-trans-B",
        "2026-12-09T00:00:00Z",
    )
    .await;

    db_a.read_pool().close().await;
    db_a.write_pool().unwrap().close().await;
    db_b.read_pool().close().await;
    db_b.write_pool().unwrap().close().await;
    (path_a, path_b, a_only_sid, ov_b_sid)
}

#[tokio::test]
async fn chaos_merge_covers_all_conflict_classes_and_extension_fk() {
    let dir = TempDir::new().unwrap();
    let (path_a, path_b, a_only_sid, ov_b_sid) = seed_chaos_pair(&dir).await;
    let peer_digest_before = sha256_file(&path_b);

    let db_a = open_migrated_database(&path_a, DatabasePoolProfile::ResidentHost)
        .await
        .expect("reopen db a");
    let wp = db_a.write_pool().unwrap();

    // Simulate a future extension table referencing conversation_sessions(session_id) with NO cascade.
    sqlx::query(
        "CREATE TABLE future_session_tags (\
            id INTEGER PRIMARY KEY, \
            session_id BLOB NOT NULL REFERENCES conversation_sessions(session_id), \
            tag TEXT NOT NULL\
         )",
    )
    .execute(wp)
    .await
    .unwrap();
    sqlx::query("INSERT INTO future_session_tags (session_id, tag) VALUES (?1, 'keep-tag'), (?2, 'winner-replaced-tag')")
        .bind(a_only_sid.as_slice())
        .bind(ov_b_sid.as_slice())
        .execute(wp)
        .await
        .unwrap();

    let preview = merge_conversation_database_sqlx(&db_a, &path_a, &path_b, true)
        .await
        .expect("dry-run preview");
    assert!(preview.dry_run);
    assert!(!preview.state_revision_bumped);
    assert_eq!(preview.conversations.sessions_inserted, 3); // parent, child, offline
    assert_eq!(preview.conversations.sessions_replaced, 2); // ov_b, tie (Zeta > Alpha)
    assert_eq!(preview.conversations.sessions_kept, 1); // ov_a
    assert_eq!(preview.web_records.sessions_replaced, 1);

    let applied = merge_conversation_database_sqlx(&db_a, &path_a, &path_b, false)
        .await
        .expect("apply merge");
    assert!(!applied.dry_run);
    assert!(applied.state_revision_bumped);
    assert!(applied.outbox_seq.is_some());
    assert_eq!(
        applied.conversations.sessions_inserted,
        preview.conversations.sessions_inserted
    );
    assert_eq!(
        applied.conversations.sessions_replaced,
        preview.conversations.sessions_replaced
    );
    assert_eq!(
        applied.conversations.sessions_kept,
        preview.conversations.sessions_kept
    );
    assert_eq!(
        applied.conversations.translations_inserted,
        preview.conversations.translations_inserted
    );
    assert_eq!(
        applied.conversations.translations_updated,
        preview.conversations.translations_updated
    );
    assert_eq!(
        applied.web_records.sessions_replaced,
        preview.web_records.sessions_replaced
    );

    assert_sqlite_healthy(wp).await;
    assert_eq!(
        sha256_file(&path_b),
        peer_digest_before,
        "peer DB must never be modified"
    );

    // Both sessions with identical User Prompt coexist (no fuzzy merging).
    let total_conv: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM conversation_sessions")
        .fetch_one(wp)
        .await
        .unwrap();
    assert_eq!(total_conv, 7);

    // Winner replaced wholesale (no Frankenstein half-old/half-new turns).
    let ov_b_prompts: Vec<String> =
        sqlx::query_scalar("SELECT title FROM conversation_sessions WHERE session_id = ?1")
            .bind(ov_b_sid.as_slice())
            .fetch_all(wp)
            .await
            .unwrap();
    assert_eq!(ov_b_prompts, vec!["Shared Fresh B"]);
    let ov_b_turns: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM conversation_turns WHERE session_id = ?1")
            .bind(ov_b_sid.as_slice())
            .fetch_one(wp)
            .await
            .unwrap();
    assert_eq!(ov_b_turns, 2);

    // Future extension FK rows remained intact even for the peer-replaced session.
    let ext_tags: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM future_session_tags")
        .fetch_one(wp)
        .await
        .unwrap();
    assert_eq!(ext_tags, 2);

    // Translation LWW winners verified.
    let tr_rows: Vec<(Vec<u8>, String)> = sqlx::query_as(
        "SELECT content_hash, translated_text FROM conversation_translations \
         WHERE session_id = ?1 ORDER BY content_hash ASC",
    )
    .bind(ov_b_sid.as_slice())
    .fetch_all(wp)
    .await
    .unwrap();
    let tr_map: std::collections::BTreeMap<u8, String> =
        tr_rows.into_iter().map(|(h, t)| (h[0], t)).collect();
    assert_eq!(tr_map.get(&1).map(String::as_str), Some("only-A"));
    assert_eq!(tr_map.get(&2).map(String::as_str), Some("only-B"));
    assert_eq!(tr_map.get(&3).map(String::as_str), Some("A-newer"));
    assert_eq!(tr_map.get(&4).map(String::as_str), Some("B-newer"));
    assert_eq!(tr_map.get(&5).map(String::as_str), Some("zeta-tie"));
}

#[tokio::test]
async fn algebraic_commutativity_and_idempotency_bit_exact() {
    let dir = TempDir::new().unwrap();
    let (path_a, path_b, _, _) = seed_chaos_pair(&dir).await;

    let ab_target = dir.path().join("ab.db");
    let ba_target = dir.path().join("ba.db");
    std::fs::copy(&path_a, &ab_target).unwrap();
    std::fs::copy(&path_b, &ba_target).unwrap();

    let db_ab = open_migrated_database(&ab_target, DatabasePoolProfile::ResidentHost)
        .await
        .unwrap();
    let db_ba = open_migrated_database(&ba_target, DatabasePoolProfile::ResidentHost)
        .await
        .unwrap();

    merge_conversation_database_sqlx(&db_ab, &ab_target, &path_b, false)
        .await
        .expect("merge(A, B)");
    merge_conversation_database_sqlx(&db_ba, &ba_target, &path_a, false)
        .await
        .expect("merge(B, A)");

    assert_sqlite_healthy(db_ab.write_pool().unwrap()).await;
    assert_sqlite_healthy(db_ba.write_pool().unwrap()).await;

    assert_databases_equal(
        db_ab.write_pool().unwrap(),
        db_ba.write_pool().unwrap(),
        "merge(A, B) vs merge(B, A)",
    )
    .await;
    let digest_ab = full_table_state_digest(db_ab.write_pool().unwrap()).await;

    // Idempotency: merge(merge(A, B), B) == merge(A, B) with zero churn.
    let second = merge_conversation_database_sqlx(&db_ab, &ab_target, &path_b, false)
        .await
        .expect("merge(merge(A, B), B)");
    assert_eq!(second.conversations.sessions_inserted, 0);
    assert_eq!(second.conversations.sessions_replaced, 0);
    assert_eq!(second.conversations.translations_inserted, 0);
    assert_eq!(second.conversations.translations_updated, 0);
    assert_eq!(second.web_records.sessions_inserted, 0);
    assert_eq!(second.web_records.sessions_replaced, 0);
    assert!(!second.state_revision_bumped);
    assert!(second.outbox_seq.is_none());

    let digest_abb = full_table_state_digest(db_ab.write_pool().unwrap()).await;
    assert_eq!(
        digest_abb, digest_ab,
        "second merge must be bit-for-bit idempotent"
    );
}

#[tokio::test]
async fn peer_validation_rejects_same_file_missing_and_legacy_schema_and_detaches() {
    let dir = TempDir::new().unwrap();
    let target_path = dir.path().join("target.db");
    let legacy_path = dir.path().join("legacy.db");
    let valid_peer_path = dir.path().join("valid-peer.db");

    let db = open_migrated_database(&target_path, DatabasePoolProfile::ResidentHost)
        .await
        .unwrap();
    let missing_err =
        merge_conversation_database_sqlx(&db, &target_path, &dir.path().join("nope.db"), false)
            .await
            .expect_err("missing peer");
    assert!(matches!(missing_err, StoreError::NotFound(_)));

    let same_err = merge_conversation_database_sqlx(&db, &target_path, &target_path, false)
        .await
        .expect_err("same file");
    assert!(matches!(same_err, StoreError::Validation(_)));

    #[cfg(unix)]
    {
        let link_path = dir.path().join("target-link.db");
        std::os::unix::fs::symlink(&target_path, &link_path).unwrap();
        let sym_err = merge_conversation_database_sqlx(&db, &target_path, &link_path, false)
            .await
            .expect_err("symlink same file");
        assert!(matches!(sym_err, StoreError::Validation(_)));
    }

    let legacy_pool = open_pre_492_pool(&legacy_path).await.unwrap();
    legacy_pool.close().await;
    let legacy_err = merge_conversation_database_sqlx(&db, &target_path, &legacy_path, false)
        .await
        .expect_err("legacy peer rejected");
    assert!(matches!(legacy_err, StoreError::Validation(_)));

    // Write pool must remain clean and detached after validation error.
    let valid_peer = open_migrated_database(&valid_peer_path, DatabasePoolProfile::ResidentHost)
        .await
        .unwrap();
    valid_peer.read_pool().close().await;
    valid_peer.write_pool().unwrap().close().await;
    let ok = merge_conversation_database_sqlx(&db, &target_path, &valid_peer_path, false)
        .await
        .expect("subsequent valid merge succeeds after clean DETACH");
    assert_eq!(ok.conversations.peer_sessions, 0);
}

async fn seed_scale_db(path: &Path, start: usize, count: usize, parts_per_session: usize) {
    let db = open_migrated_database(path, DatabasePoolProfile::ResidentHost)
        .await
        .unwrap();
    let wp = db.write_pool().unwrap();
    let mut tx = begin_immediate(wp).await.unwrap();
    for idx in start..(start + count) {
        let ext = format!("scale-session-{idx}");
        let (head, tail) = split_session_id_for_storage("", "scale-src", &ext);
        let updated = format!("2026-12-{:02}T00:{:02}:00Z", 1 + (idx % 20), idx % 60);
        sqlx::query(
            "INSERT INTO conversation_sessions (\
                session_id, id_hash_tail, source_id, adapter_id, external_id, title, \
                updated_at, created_at, imported_at, turn_count\
             ) VALUES (?1,?2,'scale-src','codex',?3,?4,?5,'2026-12-01T00:00:00Z',?5,1)",
        )
        .bind(head.as_slice())
        .bind(tail.as_slice())
        .bind(&ext)
        .bind(format!("Scale {idx}"))
        .bind(&updated)
        .execute(&mut *tx)
        .await
        .unwrap();

        let turn_key = (idx as u64).to_be_bytes();
        let chash = hash32((idx & 0xff) as u8);
        sqlx::query(
            "INSERT INTO conversation_turns (\
                session_id, turn_index, id_key, started_at, imported_at, content_hash\
             ) VALUES (?1, 0, ?2, ?3, ?3, ?4)",
        )
        .bind(head.as_slice())
        .bind(turn_key.as_slice())
        .bind(&updated)
        .bind(chash.as_slice())
        .execute(&mut *tx)
        .await
        .unwrap();

        sqlx::query(
            "INSERT INTO conversation_turn_qa (session_id, turn_index, codec, qa_blob) \
             VALUES (?1, 0, 0, X'7B7D')",
        )
        .bind(head.as_slice())
        .execute(&mut *tx)
        .await
        .unwrap();

        sqlx::query(
            "INSERT INTO conversation_turn_docs (session_id, turn_index, schema_ver, codec, doc_blob) \
             VALUES (?1, 0, 1, 0, X'7B7D')",
        )
        .bind(head.as_slice())
        .execute(&mut *tx)
        .await
        .unwrap();

        let mut qb = sqlx::QueryBuilder::new(
            "INSERT INTO conversation_part_index (id_key, session_id, turn_index, part_index) ",
        );
        qb.push_values(0..parts_per_session, |mut b, p| {
            let pid_key = (((idx as u64) << 16) | (p as u64)).to_be_bytes();
            b.push_bind(pid_key.to_vec())
                .push_bind(head.to_vec())
                .push_bind(0i64)
                .push_bind(p as i64);
        });
        qb.build().execute(&mut *tx).await.unwrap();
    }
    tx.commit().await.unwrap();
    db.read_pool().close().await;
    db.write_pool().unwrap().close().await;
}

#[tokio::test]
async fn real_scale_merge_thousands_of_sessions_and_200k_parts_completes_in_seconds() {
    let dir = TempDir::new().unwrap();
    let path_a = dir.path().join("scale-a.db");
    let path_b = dir.path().join("scale-b.db");

    // 1,500 sessions on A + 2,000 sessions on B (500 overlap) with 70 parts each -> 210,000 part_index rows post-merge.
    seed_scale_db(&path_a, 0, 1_500, 70).await;
    seed_scale_db(&path_b, 1_000, 2_000, 70).await;

    let db_a = open_migrated_database(&path_a, DatabasePoolProfile::ResidentHost)
        .await
        .unwrap();
    let report = merge_conversation_database_sqlx(&db_a, &path_a, &path_b, false)
        .await
        .expect("scale merge");
    eprintln!(
        "scale merge finished in {} ms: inserted={}, replaced={}, kept={}, part_index_written={}",
        report.merge_duration_ms,
        report.conversations.sessions_inserted,
        report.conversations.sessions_replaced,
        report.conversations.sessions_kept,
        report.conversations.part_index_written
    );
    assert_eq!(report.conversations.sessions_inserted, 1_500);
    assert!(
        report.merge_duration_ms < 10_000,
        "expected sub-10s scale merge even in debug, took {} ms",
        report.merge_duration_ms
    );

    let wp = db_a.write_pool().unwrap();
    assert_sqlite_healthy(wp).await;
    let total_sessions: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM conversation_sessions")
        .fetch_one(wp)
        .await
        .unwrap();
    let total_parts: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM conversation_part_index")
        .fetch_one(wp)
        .await
        .unwrap();
    assert_eq!(total_sessions, 3_000);
    assert_eq!(total_parts, 210_000);
}

use super::*;
use crate::model::derive_session_id_parts;
use crate::storage::three_tier::test_seed::{
    seed_three_tier_session_sqlx, seed_three_tier_turn_sqlx, SeedSessionRow, SeedTurnRow,
};
use crate::ConversationsMigrationHook;
use asset_core::db::open_migrated_pool_with_hooks;
use std::path::PathBuf;
use uuid::Uuid;

struct TempDb {
    path: PathBuf,
}

impl TempDb {
    fn new(label: &str) -> Self {
        Self {
            path: std::env::temp_dir().join(format!(
                "aiw-skill-invocations-{label}-{}.sqlite",
                Uuid::new_v4()
            )),
        }
    }
}

impl Drop for TempDb {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
        let _ = std::fs::remove_file(format!("{}-shm", self.path.display()));
        let _ = std::fs::remove_file(format!("{}-wal", self.path.display()));
    }
}

async fn open_db(label: &str) -> (TempDb, sqlx::SqlitePool) {
    let temp = TempDb::new(label);
    let pool = open_migrated_pool_with_hooks(&temp.path, &[&ConversationsMigrationHook::default()])
        .await
        .expect("open migrated pool");
    (temp, pool)
}

#[test]
fn eligibility_filters_hidden_system_and_subagent_turns() {
    assert!(is_turn_eligible_for_skill_invocations(true, None, None));
    assert!(is_turn_eligible_for_skill_invocations(
        true,
        None,
        Some("human")
    ));
    assert!(is_turn_eligible_for_skill_invocations(
        true,
        Some(""),
        Some("user")
    ));
    assert!(!is_turn_eligible_for_skill_invocations(false, None, None));
    assert!(!is_turn_eligible_for_skill_invocations(
        true,
        Some("system"),
        None
    ));
    assert!(!is_turn_eligible_for_skill_invocations(
        true,
        Some("SYSTEM"),
        None
    ));
    assert!(!is_turn_eligible_for_skill_invocations(
        true,
        None,
        Some("subagent")
    ));
    assert!(!is_turn_eligible_for_skill_invocations(
        true,
        None,
        Some("agent")
    ));
}

#[test]
fn prepare_normalizes_slug_validates_syntax_and_utf16_bounds() {
    let (session_id, _) = derive_session_id_parts("source-1", "ext-1");
    let prompt = "前置😀用 $To-Spec 再用 /tdd。";
    let start_dollar = prompt.encode_utf16().count()
        - " /tdd。".encode_utf16().count()
        - "$To-Spec 再用".encode_utf16().count();
    let end_dollar = start_dollar + "$To-Spec".encode_utf16().count();
    let mentions = vec![
        NormalizedSkillMention {
            slug: "  To-Spec ".to_string(),
            syntax_kind: "CODEX_LINK".to_string(),
            raw_token: Some("$To-Spec".to_string()),
            char_start: Some(start_dollar as i64),
            char_end: Some(end_dollar as i64),
            explicit_path: Some("  /repo/skills/to-spec/SKILL.md  ".to_string()),
        },
        NormalizedSkillMention {
            slug: "invalid-kind".to_string(),
            syntax_kind: "unknown_kind".to_string(),
            raw_token: Some("!invalid-kind".to_string()),
            char_start: None,
            char_end: None,
            explicit_path: None,
        },
        NormalizedSkillMention {
            slug: "   ".to_string(),
            syntax_kind: "slash".to_string(),
            raw_token: Some("/".to_string()),
            char_start: None,
            char_end: None,
            explicit_path: None,
        },
        NormalizedSkillMention {
            slug: "out-of-bounds".to_string(),
            syntax_kind: "slash".to_string(),
            raw_token: Some("/out-of-bounds".to_string()),
            char_start: Some(2),
            char_end: Some(999),
            explicit_path: Some("   ".to_string()),
        },
    ];

    let prepared = prepare_turn_skill_invocations(session_id, 3, prompt, &mentions);
    assert_eq!(prepared.len(), 2);

    assert_eq!(prepared[0].session_id, session_id);
    assert_eq!(prepared[0].turn_index, 3);
    assert_eq!(prepared[0].occurrence_index, 0);
    assert_eq!(prepared[0].skill_slug, "to-spec");
    assert_eq!(prepared[0].syntax_kind, "codex_link");
    assert_eq!(prepared[0].raw_token, "$To-Spec");
    assert_eq!(prepared[0].char_start, Some(start_dollar as i64));
    assert_eq!(prepared[0].char_end, Some(end_dollar as i64));
    assert_eq!(
        prepared[0].raw_skill_path.as_deref(),
        Some("/repo/skills/to-spec/SKILL.md")
    );

    assert_eq!(prepared[1].occurrence_index, 1);
    assert_eq!(prepared[1].skill_slug, "out-of-bounds");
    assert_eq!(prepared[1].syntax_kind, "slash");
    assert_eq!(prepared[1].char_start, None);
    assert_eq!(prepared[1].char_end, None);
    assert_eq!(prepared[1].raw_skill_path, None);
}

#[tokio::test]
async fn insert_replace_delete_list_and_cascade_work_end_to_end() {
    let (_temp, pool) = open_db("crud").await;
    let (canonical_id, sid_bytes) = seed_three_tier_session_sqlx(
        &pool,
        &SeedSessionRow {
            source_id: "src-codex",
            adapter_id: "codex",
            external_id: "ext-crud",
            title: "CRUD",
            ..Default::default()
        },
    )
    .await
    .unwrap();
    seed_three_tier_turn_sqlx(
        &pool,
        &SeedTurnRow {
            session_id: sid_bytes,
            canonical_session_id: &canonical_id,
            turn_index: 0,
            prompt: "先用 $to-spec 再用 $to-spec",
            ..Default::default()
        },
    )
    .await
    .unwrap();
    seed_three_tier_turn_sqlx(
        &pool,
        &SeedTurnRow {
            session_id: sid_bytes,
            canonical_session_id: &canonical_id,
            turn_index: 1,
            prompt: "再用 /tdd",
            ..Default::default()
        },
    )
    .await
    .unwrap();

    let first_turn = prepare_turn_skill_invocations(
        sid_bytes,
        0,
        "先用 $to-spec 再用 $to-spec",
        &[
            NormalizedSkillMention {
                slug: "to-spec".to_string(),
                syntax_kind: "dollar".to_string(),
                raw_token: Some("$to-spec".to_string()),
                char_start: Some(3),
                char_end: Some(11),
                explicit_path: None,
            },
            NormalizedSkillMention {
                slug: "to-spec".to_string(),
                syntax_kind: "dollar".to_string(),
                raw_token: Some("$to-spec".to_string()),
                char_start: Some(15),
                char_end: Some(23),
                explicit_path: None,
            },
        ],
    );
    let second_turn = prepare_turn_skill_invocations(
        sid_bytes,
        1,
        "再用 /tdd",
        &[NormalizedSkillMention {
            slug: "tdd".to_string(),
            syntax_kind: "slash".to_string(),
            raw_token: Some("/tdd".to_string()),
            char_start: Some(3),
            char_end: Some(7),
            explicit_path: None,
        }],
    );

    let mut tx = asset_core::db::begin_immediate(&pool).await.unwrap();
    insert_turn_skill_invocations_tx(&mut tx, &first_turn)
        .await
        .unwrap();
    insert_turn_skill_invocations_tx(&mut tx, &second_turn)
        .await
        .unwrap();
    tx.commit().await.unwrap();

    let rows = list_session_skill_invocations_sqlx(&pool, &canonical_id)
        .await
        .unwrap();
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[0].session_id, canonical_id);
    assert_eq!(rows[0].turn_index, 0);
    assert_eq!(rows[0].occurrence_index, 0);
    assert_eq!(rows[1].turn_index, 0);
    assert_eq!(rows[1].occurrence_index, 1);
    assert_eq!(rows[2].turn_index, 1);
    assert_eq!(rows[2].skill_slug, "tdd");

    let replacement = prepare_turn_skill_invocations(
        sid_bytes,
        1,
        "再用 /tdd",
        &[NormalizedSkillMention {
            slug: "codex-only".to_string(),
            syntax_kind: "codex_xml".to_string(),
            raw_token: None,
            char_start: None,
            char_end: None,
            explicit_path: Some("/repo/codex-only/SKILL.md".to_string()),
        }],
    );
    let mut tx = asset_core::db::begin_immediate(&pool).await.unwrap();
    replace_session_skill_invocations_tx(&mut tx, sid_bytes, &replacement)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    let replaced = list_session_skill_invocations_sqlx(&pool, &canonical_id)
        .await
        .unwrap();
    assert_eq!(replaced.len(), 1);
    assert_eq!(replaced[0].skill_slug, "codex-only");
    assert_eq!(replaced[0].raw_token, "");

    let mut tx = asset_core::db::begin_immediate(&pool).await.unwrap();
    delete_session_skill_invocations_tx(&mut tx, sid_bytes)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    assert!(list_session_skill_invocations_sqlx(&pool, &canonical_id)
        .await
        .unwrap()
        .is_empty());

    // Verify FK ON DELETE CASCADE when deleting parent conversation_turns row.
    let mut tx = asset_core::db::begin_immediate(&pool).await.unwrap();
    insert_turn_skill_invocations_tx(&mut tx, &second_turn)
        .await
        .unwrap();
    sqlx::query("DELETE FROM conversation_turns WHERE session_id = ?1 AND turn_index = 1")
        .bind(sid_bytes.as_slice())
        .execute(&mut *tx)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    assert!(list_session_skill_invocations_sqlx(&pool, &canonical_id)
        .await
        .unwrap()
        .is_empty());
}

#[tokio::test]
async fn replace_except_preserves_selected_turn_indices_and_visibility_helpers_work() {
    let (_temp, pool) = open_db("replace-except").await;
    let (canonical_id, sid_bytes) = seed_three_tier_session_sqlx(
        &pool,
        &SeedSessionRow {
            source_id: "src-codex",
            adapter_id: "codex",
            external_id: "ext-replace-except",
            title: "Replace Except",
            ..Default::default()
        },
    )
    .await
    .unwrap();
    for (idx, prompt) in [(0, "第0轮 /tdd"), (1, "第1轮 $to-spec")] {
        seed_three_tier_turn_sqlx(
            &pool,
            &SeedTurnRow {
                session_id: sid_bytes,
                canonical_session_id: &canonical_id,
                turn_index: idx,
                prompt,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    }
    let first = prepare_turn_skill_invocations(
        sid_bytes,
        0,
        "第0轮 /tdd",
        &[NormalizedSkillMention {
            slug: "tdd".to_string(),
            syntax_kind: "slash".to_string(),
            raw_token: Some("/tdd".to_string()),
            char_start: Some(4),
            char_end: Some(8),
            explicit_path: None,
        }],
    );
    let second = prepare_turn_skill_invocations(
        sid_bytes,
        1,
        "第1轮 $to-spec",
        &[NormalizedSkillMention {
            slug: "to-spec".to_string(),
            syntax_kind: "dollar".to_string(),
            raw_token: Some("$to-spec".to_string()),
            char_start: Some(4),
            char_end: Some(12),
            explicit_path: None,
        }],
    );
    let mut tx = asset_core::db::begin_immediate(&pool).await.unwrap();
    insert_turn_skill_invocations_tx(&mut tx, &first)
        .await
        .unwrap();
    insert_turn_skill_invocations_tx(&mut tx, &second)
        .await
        .unwrap();
    assert_eq!(
        load_session_user_visible_tx(&mut tx, sid_bytes)
            .await
            .unwrap(),
        Some(true)
    );
    let updated_first = prepare_turn_skill_invocations(
        sid_bytes,
        0,
        "第0轮 $review",
        &[NormalizedSkillMention {
            slug: "review".to_string(),
            syntax_kind: "dollar".to_string(),
            raw_token: Some("$review".to_string()),
            char_start: Some(4),
            char_end: Some(11),
            explicit_path: None,
        }],
    );
    replace_session_skill_invocations_except_tx(&mut tx, sid_bytes, &[1], &updated_first)
        .await
        .unwrap();
    tx.commit().await.unwrap();

    let rows = list_session_skill_invocations_sqlx(&pool, &canonical_id)
        .await
        .unwrap();
    assert_eq!(
        rows.iter()
            .map(|r| (r.turn_index, r.skill_slug.as_str()))
            .collect::<Vec<_>>(),
        vec![(0, "review"), (1, "to-spec")]
    );

    let mut tx = asset_core::db::begin_immediate(&pool).await.unwrap();
    delete_if_hidden_tx(&mut tx, sid_bytes, true).await.unwrap();
    tx.commit().await.unwrap();
    assert_eq!(
        list_session_skill_invocations_sqlx(&pool, &canonical_id)
            .await
            .unwrap()
            .len(),
        2
    );

    let mut tx = asset_core::db::begin_immediate(&pool).await.unwrap();
    delete_if_hidden_tx(&mut tx, sid_bytes, false)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    assert!(list_session_skill_invocations_sqlx(&pool, &canonical_id)
        .await
        .unwrap()
        .is_empty());
}

#[tokio::test]
async fn turn_scoped_lookup_and_missing_session_facts_work() {
    let (_temp, pool) = open_db("turn-scoped-and-missing").await;
    let (canonical_id, sid_bytes) = seed_three_tier_session_sqlx(
        &pool,
        &SeedSessionRow {
            source_id: "src-codex",
            adapter_id: "codex",
            external_id: "ext-missing-turn-scoped",
            title: "Missing Turn Scoped",
            ..Default::default()
        },
    )
    .await
    .unwrap();
    sqlx::query("UPDATE conversation_sessions SET missing = 1 WHERE session_id = ?1")
        .bind(sid_bytes.as_slice())
        .execute(&pool)
        .await
        .unwrap();
    for (idx, prompt) in [(0, "第0轮 /alpha"), (1, "第1轮 /beta"), (2, "第2轮 /gamma")] {
        seed_three_tier_turn_sqlx(
            &pool,
            &SeedTurnRow {
                session_id: sid_bytes,
                canonical_session_id: &canonical_id,
                turn_index: idx,
                prompt,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    }
    let rows = [
        prepare_turn_skill_invocations(
            sid_bytes,
            0,
            "第0轮 /alpha",
            &[NormalizedSkillMention {
                slug: "alpha".to_string(),
                syntax_kind: "slash".to_string(),
                raw_token: Some("/alpha".to_string()),
                char_start: Some(4),
                char_end: Some(10),
                explicit_path: None,
            }],
        ),
        prepare_turn_skill_invocations(
            sid_bytes,
            1,
            "第1轮 /beta",
            &[NormalizedSkillMention {
                slug: "beta".to_string(),
                syntax_kind: "slash".to_string(),
                raw_token: Some("/beta".to_string()),
                char_start: Some(4),
                char_end: Some(9),
                explicit_path: None,
            }],
        ),
        prepare_turn_skill_invocations(
            sid_bytes,
            2,
            "第2轮 /gamma",
            &[NormalizedSkillMention {
                slug: "gamma".to_string(),
                syntax_kind: "slash".to_string(),
                raw_token: Some("/gamma".to_string()),
                char_start: Some(4),
                char_end: Some(10),
                explicit_path: None,
            }],
        ),
    ]
    .concat();
    let mut tx = asset_core::db::begin_immediate(&pool).await.unwrap();
    insert_turn_skill_invocations_tx(&mut tx, &rows)
        .await
        .unwrap();
    tx.commit().await.unwrap();

    let empty = list_session_skill_invocations_for_turns_sqlx(&pool, &canonical_id, &[])
        .await
        .unwrap();
    assert!(empty.is_empty());

    let scoped = list_session_skill_invocations_for_turns_sqlx(&pool, &canonical_id, &[0, 2])
        .await
        .unwrap();
    assert_eq!(
        scoped
            .iter()
            .map(|r| (r.turn_index, r.skill_slug.as_str()))
            .collect::<Vec<_>>(),
        vec![(0, "alpha"), (2, "gamma")]
    );

    let facts = list_visible_human_skill_invocation_facts_sqlx(&pool, Some(&["beta".to_string()]))
        .await
        .unwrap();
    assert_eq!(facts.len(), 1);
    assert_eq!(facts[0].session_id_bytes, sid_bytes);
    assert_eq!(facts[0].turn_index, 1);
}

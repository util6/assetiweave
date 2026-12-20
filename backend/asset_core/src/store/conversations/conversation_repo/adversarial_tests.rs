// Adversarial review tests for Spec #117 / Tickets #118-#123 (Round 1 & Round 2)
// Enforces invariants against subtle bugs, silent drops, and data poisoning.

// Adversarial review test suite for Spec #117 (commits bf96eacb..72ac1c55)
// Designed to empirically verify subtle bugs missed by the happy-path ticket tests.

use crate::backend::application::{
    AppService, ConversationBlockGetParams, ConversationOutlineParams,
};
use crate::backend::domain::{
    ConversationCardRenderer, ConversationContentCardDescriptor, ConversationPartKind,
    ConversationPartRole, ConversationRecordKind, ConversationSourceKind, ConversationStream,
    NormalizedConversationPart, NormalizedConversationSession, NormalizedConversationTurn,
};
use crate::backend::store::{
    import_conversation_sessions_sqlx, import_web_record_sessions_sqlx,
    list_conversation_sessions_by_id_fragment_sqlx, list_conversation_sessions_sqlx,
    list_web_record_sessions_sqlx, load_conversation_block_detail_sqlx,
    load_conversation_session_detail_sqlx, load_web_record_session_detail_sqlx, open_migrated_pool,
    resolve_any_id_to_session_id_sqlx, resolve_conversation_part_id_prefix_sqlx,
    resolve_outline_target_sqlx, resolve_web_record_part_id_prefix_sqlx, StoreError,
};
use serde_json::json;
use std::path::PathBuf;
use uuid::Uuid;

struct TempTestDir(PathBuf);

impl TempTestDir {
    fn new() -> Self {
        let p = std::env::temp_dir().join(format!("aiw-adv-review-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&p).unwrap();
        Self(p)
    }
    fn db_path(&self) -> PathBuf {
        self.0.join("app.db")
    }
}

impl Drop for TempTestDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

async fn setup_pool() -> (TempTestDir, sqlx::SqlitePool) {
    let dir = TempTestDir::new();
    let pool = open_migrated_pool(&dir.db_path()).await.unwrap();
    (dir, pool)
}

async fn seed_source_and_adapter(
    pool: &sqlx::SqlitePool,
    adapter_id: &str,
    source_id: &str,
    card_kinds_json: &str,
) -> ConversationStream {
    let now = "2026-10-24T12:00:00Z";
    sqlx::query(
        r#"
        INSERT OR REPLACE INTO conversation_adapters (
            id, name, kind, version, enabled, trust_state,
            capabilities, input_kinds, card_contract_version, card_kinds_json,
            created_at, updated_at
        ) VALUES (?1, ?1, 'external', '1.0.0', 1, 'built_in', '[]', '["directory"]', 1, ?2, ?3, ?3)
        "#,
    )
    .bind(adapter_id)
    .bind(card_kinds_json)
    .bind(now)
    .execute(pool)
    .await
    .unwrap();

    let source = ConversationStream {
        id: source_id.to_string(),
        adapter_id: adapter_id.to_string(),
        name: source_id.to_string(),
        kind: ConversationSourceKind::Directory,
        location: "/tmp".to_string(),
        config_json: None,
        created_at: now.to_string(),
        updated_at: now.to_string(),
    };
    sqlx::query(
        r#"
        INSERT OR REPLACE INTO conversation_streams (
            id, adapter_id, name, kind, location, created_at, updated_at
        ) VALUES (?1, ?2, ?1, 'directory', '/tmp', ?3, ?3)
        "#,
    )
    .bind(source_id)
    .bind(adapter_id)
    .bind(now)
    .execute(pool)
    .await
    .unwrap();
    source
}

// =========================================================================
// ROUND 1 ADVERSARIAL TESTS (Bugs 1-7)
// =========================================================================

/// BUG 1: Web record answers lose Markdown renderer because read SQL sets `NULL AS attrs_json`,
/// causing `descriptor.renderer` to be `None` -> `ConversationCardRenderer::Plain`.
#[tokio::test]
async fn bug1_web_record_answer_loses_markdown_renderer() {
    let (_dir, pool) = setup_pool().await;
    let card_kinds = r#"[
        {"id":"chatgpt-web.answer","semantic_role":"answer","label":"Answer","default_renderer":"markdown","allowed_renderers":["markdown","plain"]},
        {"id":"chatgpt-web.result","semantic_role":"result","label":"Result","default_renderer":"plain","allowed_renderers":["plain","markdown"]}
    ]"#;
    let source = seed_source_and_adapter(&pool, "chatgpt-web", "chatgpt-src", card_kinds).await;

    let session = NormalizedConversationSession {
        external_id: "web-1".to_string(),
        title: Some("Web Markdown Test".to_string()),
        turns: vec![NormalizedConversationTurn {
            external_id: Some("t-1".to_string()),
            turn_index: 0,
            prompt: "Show rust code".to_string(),
            title: None,
            started_at: None,
            ended_at: None,
            model: None,
            parts: vec![
                NormalizedConversationPart {
                    role: ConversationPartRole::Assistant,
                    kind: ConversationPartKind::Text,
                    text: Some("# Title\n\n- item".to_string()),
                    language: None,
                    command: None,
                    cwd: None,
                    status: None,
                    exit_code: None,
                    command_label: None,
                    source_execution_id: None,
                    content_card: Some(ConversationContentCardDescriptor {
                        schema_version: 1,
                        kind: "chatgpt-web.answer".to_string(),
                        semantic_role: Some("answer".to_string()),
                        renderer: Some("markdown".to_string()),
                    }),
                    metadata_json: None,
                },
                NormalizedConversationPart {
                    role: ConversationPartRole::Assistant,
                    kind: ConversationPartKind::CodeBlock,
                    text: Some("fn main() {}".to_string()),
                    language: Some("rust".to_string()),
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
            ..Default::default()
        }],
        ..Default::default()
    };

    import_web_record_sessions_sqlx(&pool, &source, &[session], false)
        .await
        .unwrap();
    let sessions =
        crate::backend::store::list_web_record_sessions_sqlx(&pool, None, None, None, 10, 0)
            .await
            .unwrap();
    let detail = load_web_record_session_detail_sqlx(&pool, &sessions[0].session.id)
        .await
        .unwrap();
    let nodes = &detail.turns[0].projected_content_nodes;
    assert_eq!(nodes.len(), 2);
    assert_eq!(
        nodes[0].renderer,
        ConversationCardRenderer::Markdown,
        "Web answer node degraded to Plain renderer!"
    );
    assert_eq!(
        nodes[1].renderer,
        ConversationCardRenderer::Markdown,
        "Web fenced code_block node degraded to Plain renderer!"
    );
}

/// BUG 2: Prefix resolution cross-contaminates entity prefixes!
/// Passing `conversation-session-<hex>` or `web-record-part-<hex>` matches an Agent `conversation-part-<hex>`!
#[tokio::test]
async fn bug2_prefix_resolution_cross_entity_contamination() {
    let (_dir, pool) = setup_pool().await;
    let source = seed_source_and_adapter(
        &pool,
        "codex",
        "codex-src",
        r#"[{"id":"codex.answer","semantic_role":"answer","label":"Answer","default_renderer":"markdown","allowed_renderers":["markdown","plain"]}]"#,
    )
    .await;

    let session = NormalizedConversationSession {
        external_id: "s-1".to_string(),
        title: Some("Prefix Test".to_string()),
        turns: vec![NormalizedConversationTurn {
            external_id: Some("t-1".to_string()),
            turn_index: 0,
            prompt: "hello".to_string(),
            title: None,
            started_at: None,
            ended_at: None,
            model: None,
            parts: vec![NormalizedConversationPart {
                role: ConversationPartRole::Assistant,
                kind: ConversationPartKind::Text,
                text: Some("world".to_string()),
                language: None,
                command: None,
                cwd: None,
                status: None,
                exit_code: None,
                command_label: None,
                source_execution_id: None,
                content_card: Some(ConversationContentCardDescriptor {
                    schema_version: 1,
                    kind: "codex.answer".to_string(),
                    semantic_role: Some("answer".to_string()),
                    renderer: Some("markdown".to_string()),
                }),
                metadata_json: None,
            }],
            ..Default::default()
        }],
        ..Default::default()
    };
    import_conversation_sessions_sqlx(&pool, &source, &[session], false)
        .await
        .unwrap();

    let list =
        crate::backend::store::list_conversation_sessions_sqlx(&pool, None, None, None, 10, 0)
            .await
            .unwrap();
    let detail = load_conversation_session_detail_sqlx(&pool, &list[0].session.id)
        .await
        .unwrap();
    let part_id = &detail.turns[0].parts[0].id;
    let part_hex8 = &part_id["conversation-part-".len().."conversation-part-".len() + 8];

    let bogus_session_id = format!("conversation-session-{part_hex8}");
    let outline_res = resolve_outline_target_sqlx(&pool, &bogus_session_id).await;
    assert!(
        matches!(outline_res, Err(StoreError::NotFound(_))),
        "Explicit conversation-session-* matched a conversation-part! Got: {outline_res:?}"
    );

    let bogus_web_part = format!("web-record-part-{part_hex8}");
    let part_res = resolve_conversation_part_id_prefix_sqlx(&pool, &bogus_web_part).await;
    assert!(
        matches!(part_res, Err(StoreError::NotFound(_))),
        "Explicit web-record-part-* matched an Agent conversation-part! Got: {part_res:?}"
    );
}

/// BUG 3: `search_records.rs` off-by-one `id_key <= high` matches adjacent upper-bound bucket!
#[tokio::test]
async fn bug3_id_fragment_search_off_by_one_upper_bound() {
    let (_dir, pool) = setup_pool().await;
    let _source = seed_source_and_adapter(&pool, "codex", "codex-src", "[]").await;

    let (head, tail) = crate::backend::domain::conversations::id::parse_canonical_session_id_parts(
        "conversation-session-0000000000000000000000000000000000000000000000000000000000000001",
    )
    .unwrap();
    sqlx::query(
        r#"
        INSERT INTO conversation_sessions (
            session_id, id_hash_tail, source_id, adapter_id, external_id, title,
            missing, created_at, imported_at, execution_origin, user_visible
        ) VALUES (?1, ?2, 'codex-src', 'codex', 'ext-1', 'OffByOne', 0, '2026-10-24T00:00:00Z', '2026-10-24T00:00:00Z', 'user', 1)
        "#,
    )
    .bind(head.as_slice())
    .bind(tail.as_slice())
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        r#"
        INSERT INTO conversation_turns (
            session_id, turn_index, id_key, started_at, imported_at, content_hash
        ) VALUES (?1, 0, X'0000000000000001', '2026-10-24T00:00:00Z', '2026-10-24T00:00:00Z', ?2)
        "#,
    )
    .bind(head.as_slice())
    .bind([1u8; 32].as_slice())
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        r#"
        INSERT INTO conversation_part_index (id_key, session_id, turn_index, part_index)
        VALUES (x'1234567900000000', ?1, 0, 0)
        "#,
    )
    .bind(head.as_slice())
    .execute(&pool)
    .await
    .unwrap();

    let hits = list_conversation_sessions_by_id_fragment_sqlx(
        &pool,
        ConversationRecordKind::Session,
        None,
        None,
        "12345678",
        10,
        0,
    )
    .await
    .unwrap();
    assert!(
        hits.is_empty(),
        "Searching for 12345678 falsely matched id_key 0x1234567900000000 due to `<=` off-by-one!"
    );
}

/// BUG 4: `get_conversation_outline` fails with `card not found in session` whenever the user passes
/// a valid unambiguous part hex prefix of length != 8 (e.g. 10 or 12 hex chars to disambiguate)!
#[tokio::test(flavor = "multi_thread")]
async fn bug4_outline_fails_on_10_or_12_char_part_prefix() {
    let (dir, pool) = setup_pool().await;
    let source = seed_source_and_adapter(
        &pool,
        "codex",
        "codex-src",
        r#"[{"id":"codex.answer","semantic_role":"answer","label":"Answer","default_renderer":"markdown","allowed_renderers":["markdown","plain"]}]"#,
    )
    .await;

    let session = NormalizedConversationSession {
        external_id: "s-outline".to_string(),
        title: Some("Outline 12-hex".to_string()),
        turns: vec![NormalizedConversationTurn {
            external_id: Some("t-1".to_string()),
            turn_index: 0,
            prompt: "question".to_string(),
            title: None,
            started_at: None,
            ended_at: None,
            model: None,
            parts: vec![NormalizedConversationPart {
                role: ConversationPartRole::Assistant,
                kind: ConversationPartKind::Text,
                text: Some("answer body".to_string()),
                language: None,
                command: None,
                cwd: None,
                status: None,
                exit_code: None,
                command_label: None,
                source_execution_id: None,
                content_card: Some(ConversationContentCardDescriptor {
                    schema_version: 1,
                    kind: "codex.answer".to_string(),
                    semantic_role: Some("answer".to_string()),
                    renderer: Some("markdown".to_string()),
                }),
                metadata_json: None,
            }],
            ..Default::default()
        }],
        ..Default::default()
    };
    import_conversation_sessions_sqlx(&pool, &source, &[session], false)
        .await
        .unwrap();

    let list =
        crate::backend::store::list_conversation_sessions_sqlx(&pool, None, None, None, 10, 0)
            .await
            .unwrap();
    let detail = load_conversation_session_detail_sqlx(&pool, &list[0].session.id)
        .await
        .unwrap();
    let part_id = &detail.turns[0].parts[0].id;
    let hex12 = &part_id["conversation-part-".len().."conversation-part-".len() + 12];

    let app = AppService::open_with_db_path(dir.db_path()).await.unwrap();
    let outline = app
        .get_conversation_outline(ConversationOutlineParams::new(hex12))
        .await;
    assert!(
        outline.is_ok(),
        "get_conversation_outline failed on 12-char unambiguous hex prefix `{hex12}`: {outline:?}"
    );
}

/// BUG 5: Command part with `command = None` and `text = Some(...)` corrupts `text -> None` on round-trip!
#[tokio::test]
async fn bug5_command_part_without_command_flips_text_to_command() {
    let (_dir, pool) = setup_pool().await;
    let source = seed_source_and_adapter(&pool, "codex", "codex-src", "[]").await;

    let session = NormalizedConversationSession {
        external_id: "s-cmd".to_string(),
        title: Some("Cmd Roundtrip".to_string()),
        turns: vec![NormalizedConversationTurn {
            external_id: Some("t-1".to_string()),
            turn_index: 0,
            prompt: "run".to_string(),
            title: None,
            started_at: None,
            ended_at: None,
            model: None,
            parts: vec![NormalizedConversationPart {
                role: ConversationPartRole::Tool,
                kind: ConversationPartKind::Command,
                text: Some("echo hello".to_string()),
                language: None,
                command: None,
                cwd: None,
                status: None,
                exit_code: None,
                command_label: None,
                source_execution_id: None,
                content_card: None,
                metadata_json: None,
            }],
            ..Default::default()
        }],
        ..Default::default()
    };
    import_conversation_sessions_sqlx(&pool, &source, &[session], false)
        .await
        .unwrap();
    let list =
        crate::backend::store::list_conversation_sessions_sqlx(&pool, None, None, None, 10, 0)
            .await
            .unwrap();
    let detail = load_conversation_session_detail_sqlx(&pool, &list[0].session.id)
        .await
        .unwrap();
    let p = &detail.turns[0].parts[0];
    assert_eq!(
        p.text.as_deref(),
        Some("echo hello"),
        "part.text was lost and flipped into part.command ({:?})!",
        p.command
    );
}

/// BUG 6: `signal`, `tool_name`, and `file_path` in `metadata_json` are completely dropped on import!
#[tokio::test]
async fn bug6_attrs_json_signal_tool_name_file_path_wiped_on_import() {
    let (_dir, pool) = setup_pool().await;
    let source = seed_source_and_adapter(&pool, "claude-code", "cc-src", "[]").await;

    let session = NormalizedConversationSession {
        external_id: "s-attrs".to_string(),
        title: Some("Attrs Test".to_string()),
        turns: vec![NormalizedConversationTurn {
            external_id: Some("t-1".to_string()),
            turn_index: 0,
            prompt: "edit file".to_string(),
            title: None,
            started_at: None,
            ended_at: None,
            model: None,
            parts: vec![NormalizedConversationPart {
                role: ConversationPartRole::Tool,
                kind: ConversationPartKind::Text,
                text: Some("Updated src/main.rs".to_string()),
                language: None,
                command: None,
                cwd: None,
                status: None,
                exit_code: None,
                command_label: None,
                source_execution_id: None,
                content_card: None,
                metadata_json: Some(
                    r#"{"signal":"low","tool_name":"Edit","file_path":"/workspace/src/main.rs"}"#
                        .to_string(),
                ),
            }],
            ..Default::default()
        }],
        ..Default::default()
    };
    import_conversation_sessions_sqlx(&pool, &source, &[session], false)
        .await
        .unwrap();

    let doc_row = sqlx::query("SELECT codec, doc_blob FROM conversation_turn_docs LIMIT 1")
        .fetch_one(&pool)
        .await
        .unwrap();
    let doc =
        crate::backend::store::conversations::three_tier::decode_turn_doc_row(&doc_row).unwrap();
    let raw_attrs = doc.parts.first().and_then(|p| p.attrs_json.clone());
    let parsed: serde_json::Value = raw_attrs
        .as_deref()
        .and_then(|s| serde_json::from_str(s).ok())
        .unwrap_or(json!({}));
    assert_eq!(
        parsed.get("tool_name").and_then(|v| v.as_str()),
        Some("Edit"),
        "tool_name was silently dropped during import! attrs_json = {raw_attrs:?}"
    );
    assert_eq!(
        parsed.get("file_path").and_then(|v| v.as_str()),
        Some("/workspace/src/main.rs"),
        "file_path was silently dropped during import! attrs_json = {raw_attrs:?}"
    );
    assert_eq!(
        parsed.get("signal").and_then(|v| v.as_str()),
        Some("low"),
        "signal was silently dropped during import! attrs_json = {raw_attrs:?}"
    );
}

/// BUG 7: Ambiguous short part IDs in `get_conversation_block` / `load_conversation_block_detail_sqlx`
/// swallow `Conflict("ambiguous ...")` into a misleading `NotFound("conversation content block not found")`!
#[tokio::test(flavor = "multi_thread")]
async fn bug7_ambiguous_short_id_swallowed_into_not_found_in_block_detail() {
    let (dir, pool) = setup_pool().await;
    let _source = seed_source_and_adapter(&pool, "codex", "codex-src", "[]").await;

    let session_id =
        "conversation-session-0000000000000000000000000000000000000000000000000000000000000002";
    let (head, tail) =
        crate::backend::domain::conversations::id::parse_canonical_session_id_parts(session_id)
            .unwrap();
    sqlx::query(
        r#"
        INSERT INTO conversation_sessions (
            session_id, id_hash_tail, source_id, adapter_id, external_id, title,
            missing, created_at, imported_at, execution_origin, user_visible
        ) VALUES (?1, ?2, 'codex-src', 'codex', 'ext-2', 'Ambiguous', 0, '2026-10-24T00:00:00Z', '2026-10-24T00:00:00Z', 'user', 1)
        "#,
    )
    .bind(head.as_slice())
    .bind(tail.as_slice())
    .execute(&pool)
    .await
    .unwrap();
    let first_turn_id = crate::backend::domain::derive_conversation_turn_id(session_id, 0);
    let second_turn_id = crate::backend::domain::derive_conversation_turn_id(session_id, 1);
    for (turn_id, turn_index, prompt, id_key, content) in [
        (
            &first_turn_id,
            0i64,
            "q1",
            [0xde, 0xad, 0xbe, 0xef, 0x11, 0x11, 0x11, 0x11],
            "part A",
        ),
        (
            &second_turn_id,
            1i64,
            "q2",
            [0xde, 0xad, 0xbe, 0xef, 0x22, 0x22, 0x22, 0x22],
            "part B",
        ),
    ] {
        let tid_key =
            crate::backend::domain::conversations::id::derive_turn_id_key(turn_id).unwrap();
        let ch = [turn_index as u8; 32];
        sqlx::query(
            r#"
            INSERT INTO conversation_turns (
                session_id, turn_index, id_key, started_at, imported_at, content_hash
            ) VALUES (?1, ?2, ?3, '2026-10-24T00:00:00Z', '2026-10-24T00:00:00Z', ?4)
            "#,
        )
        .bind(head.as_slice())
        .bind(turn_index)
        .bind(tid_key.as_slice())
        .bind(ch.as_slice())
        .execute(&pool)
        .await
        .unwrap();
        let (qa_codec, qa_blob) =
            crate::backend::domain::conversations::turn_doc::encode_turn_qa(prompt, None).unwrap();
        sqlx::query(
            "INSERT INTO conversation_turn_qa (session_id, turn_index, codec, qa_blob) \
             VALUES (?1, ?2, ?3, ?4)",
        )
        .bind(head.as_slice())
        .bind(turn_index)
        .bind(qa_codec)
        .bind(qa_blob)
        .execute(&pool)
        .await
        .unwrap();
        let doc = crate::backend::domain::conversations::turn_doc::TurnDocV1 {
            process: None,
            parts: vec![
                crate::backend::domain::conversations::turn_doc::StoredTurnPart {
                    part_index: 0,
                    kind: "text".to_string(),
                    content: Some(content.to_string()),
                    attrs_json: None,
                },
            ],
        };
        let (doc_codec, doc_blob) =
            crate::backend::domain::conversations::turn_doc::encode_turn_doc(&doc).unwrap();
        sqlx::query(
            "INSERT INTO conversation_turn_docs (session_id, turn_index, schema_ver, codec, doc_blob) \
             VALUES (?1, ?2, 1, ?3, ?4)",
        )
        .bind(head.as_slice())
        .bind(turn_index)
        .bind(doc_codec)
        .bind(doc_blob)
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query(
            r#"
            INSERT INTO conversation_part_index (id_key, session_id, turn_index, part_index)
            VALUES (?1, ?2, ?3, 0)
            "#,
        )
        .bind(id_key.as_slice())
        .bind(head.as_slice())
        .bind(turn_index)
        .execute(&pool)
        .await
        .unwrap();
    }

    let store_res =
        load_conversation_block_detail_sqlx(&pool, ConversationRecordKind::Session, "deadbeef")
            .await;
    match store_res {
        Err(StoreError::AmbiguousId { candidates, .. }) => {
            assert!(candidates.len() >= 2);
            let distinct: std::collections::HashSet<_> = candidates
                .iter()
                .map(|c| c.min_unique_prefix.as_str())
                .collect();
            assert_eq!(distinct.len(), candidates.len());
        }
        other => panic!(
            "Expected StoreError::AmbiguousId on ambiguous short ID `deadbeef`, got: {other:?}"
        ),
    }

    let app = AppService::open_with_db_path(dir.db_path()).await.unwrap();
    let app_res = app
        .get_conversation_block(ConversationBlockGetParams {
            block_id: "deadbeef".to_string(),
        })
        .await;
    assert!(
        app_res
            .as_ref()
            .err()
            .is_some_and(|e| e.code() == "ambiguous_id" && e.to_string().contains("ambiguous")),
        "Expected ambiguous_id from get_conversation_block, got: {app_res:?}"
    );
}

// =========================================================================
// ROUND 2 ADVERSARIAL TESTS (R2 Bugs 1-5)
// =========================================================================

/// R2 BUG 1: Migration `202610240005` poisons 98.8% of normal `Command` parts (those with `command = Some(...)`,
/// `text = None`, and `attrs_json != NULL`, e.g. `cwd`/`exit_code`) by setting `has_command = false`,
/// wiping `part.command -> None` on read!
#[tokio::test]
async fn r2_bug1_migration_0005_poisons_normal_command_parts() {
    let (dir, pool) = setup_pool().await;
    let source = seed_source_and_adapter(&pool, "codex", "codex-src", "[]").await;

    let session = NormalizedConversationSession {
        external_id: "s-cmd-normal".to_string(),
        title: Some("Normal Command".to_string()),
        turns: vec![NormalizedConversationTurn {
            external_id: Some("t-1".to_string()),
            turn_index: 0,
            prompt: "run test".to_string(),
            title: None,
            started_at: None,
            ended_at: None,
            model: None,
            parts: vec![NormalizedConversationPart {
                role: ConversationPartRole::Tool,
                kind: ConversationPartKind::Command,
                text: None,
                language: None,
                command: Some("cargo test --workspace".to_string()),
                cwd: Some("/workspace".to_string()),
                status: Some("completed".to_string()),
                exit_code: Some(0),
                command_label: None,
                source_execution_id: None,
                content_card: None,
                metadata_json: None,
            }],
            ..Default::default()
        }],
        ..Default::default()
    };
    import_conversation_sessions_sqlx(&pool, &source, &[session], false)
        .await
        .unwrap();

    pool.close().await;

    let pool2 = open_migrated_pool(&dir.db_path()).await.unwrap();
    let list = list_conversation_sessions_sqlx(&pool2, None, None, None, 10, 0)
        .await
        .unwrap();
    let detail = load_conversation_session_detail_sqlx(&pool2, &list[0].session.id)
        .await
        .unwrap();
    let p = &detail.turns[0].parts[0];
    assert_eq!(
        p.command.as_deref(),
        Some("cargo test --workspace"),
        "Migration 202610240005 wiped normal part.command to None!"
    );
}

/// R2 BUG 2: Cross-entity contamination STILL exists in `resolve_any_id_to_session_id_sqlx`
/// AND for `conversation-session-<turn_hex8>` in `resolve_outline_target_sqlx`!
#[tokio::test]
async fn r2_bug2_cross_entity_contamination_still_in_any_id_and_outline_turn() {
    let (_dir, pool) = setup_pool().await;
    let source = seed_source_and_adapter(
        &pool,
        "codex",
        "codex-src",
        r#"[{"id":"codex.answer","semantic_role":"answer","label":"Answer","default_renderer":"markdown","allowed_renderers":["markdown","plain"]}]"#,
    )
    .await;

    let session = NormalizedConversationSession {
        external_id: "s-cross".to_string(),
        title: Some("Cross Entity R2".to_string()),
        turns: vec![NormalizedConversationTurn {
            external_id: Some("t-1".to_string()),
            turn_index: 0,
            prompt: "hello".to_string(),
            title: None,
            started_at: None,
            ended_at: None,
            model: None,
            parts: vec![NormalizedConversationPart {
                role: ConversationPartRole::Assistant,
                kind: ConversationPartKind::Text,
                text: Some("world".to_string()),
                language: None,
                command: None,
                cwd: None,
                status: None,
                exit_code: None,
                command_label: None,
                source_execution_id: None,
                content_card: Some(ConversationContentCardDescriptor {
                    schema_version: 1,
                    kind: "codex.answer".to_string(),
                    semantic_role: Some("answer".to_string()),
                    renderer: Some("markdown".to_string()),
                }),
                metadata_json: None,
            }],
            ..Default::default()
        }],
        ..Default::default()
    };
    import_conversation_sessions_sqlx(&pool, &source, &[session], false)
        .await
        .unwrap();

    let list = list_conversation_sessions_sqlx(&pool, None, None, None, 10, 0)
        .await
        .unwrap();
    let detail = load_conversation_session_detail_sqlx(&pool, &list[0].session.id)
        .await
        .unwrap();
    let turn_id = &detail.turns[0].turn.id;
    let turn_hex8 = &turn_id["conversation-turn-".len().."conversation-turn-".len() + 8];
    let part_id = &detail.turns[0].parts[0].id;
    let part_hex8 = &part_id["conversation-part-".len().."conversation-part-".len() + 8];

    // 1. Explicit `conversation-session-<turn_hex8>` in outline MUST NOT match a turn!
    let bogus_session_from_turn = format!("conversation-session-{turn_hex8}");
    let outline_res = resolve_outline_target_sqlx(&pool, &bogus_session_from_turn).await;
    assert!(
        matches!(outline_res, Err(StoreError::NotFound(_))),
        "Explicit conversation-session-* matched a conversation-turn! Got: {outline_res:?}"
    );

    // 2. Explicit `conversation-session-<part_hex8>` in `resolve_any_id_to_session_id_sqlx` MUST NOT match a part!
    let bogus_session_from_part = format!("conversation-session-{part_hex8}");
    let any_res = resolve_any_id_to_session_id_sqlx(&pool, &bogus_session_from_part).await;
    assert!(
        matches!(any_res, Err(StoreError::NotFound(_))),
        "resolve_any_id_to_session_id_sqlx matched a part for explicit conversation-session-*! Got: {any_res:?}"
    );
}

/// R2 BUG 3: `resolve_web_record_part_id_prefix_sqlx` short-circuits on `len >= 36` instead of `80`,
/// returning an unresolved partial prefix when given e.g. `web-record-part-<24hex>` (40 chars)!
#[tokio::test]
async fn r2_bug3_web_part_40_char_prefix_short_circuits_unresolved() {
    let (_dir, pool) = setup_pool().await;
    let card_kinds = r#"[{"id":"chatgpt-web.answer","semantic_role":"answer","label":"Answer","default_renderer":"markdown","allowed_renderers":["markdown","plain"]}]"#;
    let source = seed_source_and_adapter(&pool, "chatgpt-web", "chatgpt-src", card_kinds).await;

    let session = NormalizedConversationSession {
        external_id: "w-prefix".to_string(),
        title: Some("Web Prefix".to_string()),
        turns: vec![NormalizedConversationTurn {
            external_id: Some("t-1".to_string()),
            turn_index: 0,
            prompt: "hi".to_string(),
            title: None,
            started_at: None,
            ended_at: None,
            model: None,
            parts: vec![NormalizedConversationPart {
                role: ConversationPartRole::Assistant,
                kind: ConversationPartKind::Text,
                text: Some("hello".to_string()),
                language: None,
                command: None,
                cwd: None,
                status: None,
                exit_code: None,
                command_label: None,
                source_execution_id: None,
                content_card: None,
                metadata_json: None,
            }],
            ..Default::default()
        }],
        ..Default::default()
    };
    import_web_record_sessions_sqlx(&pool, &source, &[session], false)
        .await
        .unwrap();
    let sessions = list_web_record_sessions_sqlx(&pool, None, None, None, 10, 0)
        .await
        .unwrap();
    let detail = load_web_record_session_detail_sqlx(&pool, &sessions[0].session.id)
        .await
        .unwrap();
    let full_part_id = &detail.turns[0].parts[0].id;
    assert_eq!(full_part_id.len(), 80);

    let prefix_40 = &full_part_id[..40]; // `web-record-part-` (16) + 24 hex = 40 chars
    let resolved = resolve_web_record_part_id_prefix_sqlx(&pool, prefix_40)
        .await
        .unwrap();
    assert_eq!(
        resolved, *full_part_id,
        "40-char web-record-part prefix short-circuited without resolving to full 80-char ID!"
    );
}

/// R2 BUG 4: `load_conversation_session_detail_sqlx` and `list_conversation_sessions_by_id_fragment_sqlx`
/// omit `last_cwd` in their SQL SELECT, silently returning `last_cwd = None`!
#[tokio::test]
async fn r2_bug4_session_detail_and_id_search_drop_last_cwd() {
    let (_dir, pool) = setup_pool().await;
    let source = seed_source_and_adapter(&pool, "codex", "codex-src", "[]").await;

    let session = NormalizedConversationSession {
        external_id: "s-cwd".to_string(),
        title: Some("Cwd Check".to_string()),
        turns: vec![NormalizedConversationTurn {
            external_id: Some("t-1".to_string()),
            turn_index: 0,
            prompt: "pwd".to_string(),
            title: None,
            started_at: Some("2026-10-24T10:00:00Z".to_string()),
            ended_at: Some("2026-10-24T10:00:05Z".to_string()),
            model: None,
            parts: vec![NormalizedConversationPart {
                role: ConversationPartRole::Tool,
                kind: ConversationPartKind::Command,
                text: None,
                language: None,
                command: Some("pwd".to_string()),
                cwd: Some("/Users/demo/project".to_string()),
                status: None,
                exit_code: Some(0),
                command_label: None,
                source_execution_id: None,
                content_card: None,
                metadata_json: None,
            }],
            ..Default::default()
        }],
        ..Default::default()
    };
    import_conversation_sessions_sqlx(&pool, &source, &[session], false)
        .await
        .unwrap();

    let list = list_conversation_sessions_sqlx(&pool, None, None, None, 10, 0)
        .await
        .unwrap();
    assert_eq!(
        list[0].session.last_cwd.as_deref(),
        Some("/Users/demo/project")
    );

    let session_id = &list[0].session.id;
    let detail = load_conversation_session_detail_sqlx(&pool, session_id)
        .await
        .unwrap();
    assert_eq!(
        detail.session.last_cwd.as_deref(),
        Some("/Users/demo/project"),
        "load_conversation_session_detail_sqlx dropped last_cwd to None!"
    );

    let short8 = &session_id["conversation-session-".len().."conversation-session-".len() + 8];
    let search_hits = list_conversation_sessions_by_id_fragment_sqlx(
        &pool,
        ConversationRecordKind::Session,
        None,
        None,
        short8,
        10,
        0,
    )
    .await
    .unwrap();
    assert_eq!(
        search_hits[0].session.last_cwd.as_deref(),
        Some("/Users/demo/project"),
        "list_conversation_sessions_by_id_fragment_sqlx dropped last_cwd to None!"
    );
}

/// R2 BUG 5: `audit_conversation_data` crashes with `sqlx::Error::RowNotFound` whenever `source_id`
/// is `Some(...)` because `web` branch uses `"SELECT 0 WHERE ?1 IS NOT NULL AND ?2 IS NULL"` with `fetch_one`!
#[tokio::test(flavor = "multi_thread")]
async fn r2_bug5_web_maintenance_audit_crashes_when_source_id_provided() {
    let (dir, pool) = setup_pool().await;
    let _source = seed_source_and_adapter(&pool, "chatgpt-web", "chatgpt-src", "[]").await;
    pool.close().await;

    let app = crate::backend::application::AppService::open_with_db_path(dir.db_path())
        .await
        .unwrap();
    let res = app
        .audit_conversation_data(crate::backend::application::ConversationDataAuditParams {
            source_id: Some("chatgpt-src".to_string()),
            ..Default::default()
        })
        .await;
    assert!(
        res.is_ok(),
        "audit_conversation_data crashed with RowNotFound when source_id was provided! Got: {res:?}"
    );
}

/// Adversarial stress test for M2:
/// Verify SQLite round-trip persistence of 10+ chained subagent turns with complex unicode prompts,
/// continuation turns, multiple distinct user questions, and triad parts integrity.
#[tokio::test(flavor = "multi_thread")]
async fn adversarial_stress_test_subagent_sqlite_roundtrip_persistence_and_indices() {
    let (_dir, pool) = setup_pool().await;
    let source = seed_source_and_adapter(&pool, "antigravity", "src-antigravity", "[]").await;

    // 1. Build a realistic 20-turn session
    // Q1: User turn + 12 chained subagents with complex unicode/codeblocks + 2 continuations
    // Q2: User turn + 3 subagents
    // Q3: User turn alone
    let mut turns: Vec<NormalizedConversationTurn> = Vec::new();

    // Turn 0: User turn 1
    turns.push(NormalizedConversationTurn {
        external_id: Some("ext-t00".to_string()),
        turn_index: 0,
        prompt: "Please analyze the concurrency bottlenecks in our database layer.".to_string(),
        title: Some("Concurrency Audit".to_string()),
        turn_kind: Some("user".to_string()),
        agent_role: None,
        parent_external_id: None,
        model: Some("gemini-2.5-pro".to_string()),
        parts: vec![NormalizedConversationPart {
            role: ConversationPartRole::Assistant,
            kind: ConversationPartKind::Text,
            text: Some("Dispatching specialists to investigate database locks...".to_string()),
            language: None,
            command: None,
            cwd: None,
            status: None,
            exit_code: None,
            command_label: None,
            source_execution_id: None,
            content_card: None,
            metadata_json: None,
        }],
        ..Default::default()
    });

    let tricky_subagent_prompts = vec![
        "子代理任务一：请排查 SQLite 锁竞争。\n```rust\nfn check_lock() -> bool { true }\n```\n是否存在死锁风险？",
        "日本語タスク（サブエージェント2）：\n- トランザクション分離レベルを検査してください。\n- ロック時間はどのくらいですか？",
        "Subagent 3: Check WAL checkpointing.\nIs PRAGMA wal_autocheckpoint enabled?\nCheck busy_timeout: 5000ms.",
        "Subagent 4: Analyze memory pressure ⚡.\nAre connections closed promptly?",
        "Subagent 5: Evaluate connection pool size matrix:\n| Pool | Min | Max |\n|---|---|---|\n| Main | 1 | 5 |\nIs this optimal?",
        "Subagent 6: Inspect row mappers for unbounded allocations.",
        "Subagent 7: 检查索引覆盖度，特别是 `conversation_turns(session_id, turn_index)`。",
        "Subagent 8: Überprüfen Sie Thread-Sicherheit von Connection Pools.",
        "Subagent 9: Run stress benchmark script:\n```bash\ncargo test -p asset_core database_tests\n```\nReport results.",
        "Subagent 10: Hierarchical subagent verification under Subagent 9.",
        "Subagent 11: Are all mutexes dropping guards before `.await`???",
        "Subagent 12: Ingest sample JSON transaction record:\n{\n  \"status\": \"committed\"\n}\nVerify consistency.",
    ];

    for (idx, prompt) in tricky_subagent_prompts.into_iter().enumerate() {
        let turn_num = idx + 1;
        let parent_ext_id = if turn_num == 1 {
            "ext-t00".to_string()
        } else {
            format!("ext-t{:02}", turn_num - 1)
        };
        turns.push(NormalizedConversationTurn {
            external_id: Some(format!("ext-t{turn_num:02}")),
            turn_index: turn_num as i64,
            prompt: prompt.to_string(),
            title: None,
            turn_kind: Some("subagent".to_string()),
            agent_role: Some(format!("specialist-{turn_num}")),
            parent_external_id: Some(parent_ext_id),
            model: Some("gemini-2.5-flash".to_string()),
            parts: vec![
                NormalizedConversationPart {
                    role: ConversationPartRole::Assistant,
                    kind: ConversationPartKind::Text,
                    text: Some(format!("Specialist {turn_num} analysis underway.")),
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
                NormalizedConversationPart {
                    role: ConversationPartRole::Tool,
                    kind: ConversationPartKind::Command,
                    text: None,
                    language: None,
                    command: Some(format!("echo 'audit {turn_num} passed'")),
                    cwd: Some("/workspace".to_string()),
                    status: Some("success".to_string()),
                    exit_code: Some(0),
                    command_label: Some(format!("Audit step {turn_num}")),
                    source_execution_id: Some(format!("exec-{turn_num}")),
                    content_card: None,
                    metadata_json: None,
                },
                NormalizedConversationPart {
                    role: ConversationPartRole::Assistant,
                    kind: ConversationPartKind::Text,
                    text: Some(format!("Specialist {turn_num} report: Check complete.")),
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
            ..Default::default()
        });
    }

    // Turns 13 & 14: Main agent continuation turns
    turns.push(NormalizedConversationTurn {
        external_id: Some("ext-t13".to_string()),
        turn_index: 13,
        prompt: "Synthesizing specialist findings: Concurrency benchmarks look solid.".to_string(),
        title: None,
        turn_kind: Some("continuation".to_string()),
        agent_role: None,
        parent_external_id: Some("ext-t00".to_string()),
        model: Some("gemini-2.5-pro".to_string()),
        parts: vec![NormalizedConversationPart {
            role: ConversationPartRole::Assistant,
            kind: ConversationPartKind::Text,
            text: Some("All 12 subagent audits confirmed zero lock contention.".to_string()),
            language: None,
            command: None,
            cwd: None,
            status: None,
            exit_code: None,
            command_label: None,
            source_execution_id: None,
            content_card: None,
            metadata_json: None,
        }],
        ..Default::default()
    });

    turns.push(NormalizedConversationTurn {
        external_id: Some("ext-t14".to_string()),
        turn_index: 14,
        prompt: "Final wrap-up for question 1: Ready for caching implementation.".to_string(),
        title: None,
        turn_kind: Some("main_continuation".to_string()),
        agent_role: None,
        parent_external_id: Some("ext-t00".to_string()),
        model: Some("gemini-2.5-pro".to_string()),
        parts: vec![NormalizedConversationPart {
            role: ConversationPartRole::Assistant,
            kind: ConversationPartKind::Text,
            text: Some("Ready for next user directive.".to_string()),
            language: None,
            command: None,
            cwd: None,
            status: None,
            exit_code: None,
            command_label: None,
            source_execution_id: None,
            content_card: None,
            metadata_json: None,
        }],
        ..Default::default()
    });

    // Turn 15: Distinct user question 2
    turns.push(NormalizedConversationTurn {
        external_id: Some("ext-t15".to_string()),
        turn_index: 15,
        prompt: "Now implement the cache layer for query results.".to_string(),
        title: Some("Cache Layer Implementation".to_string()),
        turn_kind: Some("user".to_string()),
        agent_role: None,
        parent_external_id: None,
        model: Some("gemini-2.5-pro".to_string()),
        parts: vec![NormalizedConversationPart {
            role: ConversationPartRole::Assistant,
            kind: ConversationPartKind::Text,
            text: Some("Delegating cache design to cache architects...".to_string()),
            language: None,
            command: None,
            cwd: None,
            status: None,
            exit_code: None,
            command_label: None,
            source_execution_id: None,
            content_card: None,
            metadata_json: None,
        }],
        ..Default::default()
    });

    // Turns 16..=18: 3 subagents under Question 2
    for idx in 16..=18 {
        turns.push(NormalizedConversationTurn {
            external_id: Some(format!("ext-t{idx:02}")),
            turn_index: idx as i64,
            prompt: format!("Cache subagent {idx}: Build cache layer partition {idx}."),
            title: None,
            turn_kind: Some("subagent".to_string()),
            agent_role: Some("cache-architect".to_string()),
            parent_external_id: Some("ext-t15".to_string()),
            model: Some("gemini-2.5-flash".to_string()),
            parts: vec![NormalizedConversationPart {
                role: ConversationPartRole::Assistant,
                kind: ConversationPartKind::Text,
                text: Some(format!("Cache partition {idx} active.")),
                language: None,
                command: None,
                cwd: None,
                status: None,
                exit_code: None,
                command_label: None,
                source_execution_id: None,
                content_card: None,
                metadata_json: None,
            }],
            ..Default::default()
        });
    }

    // Turn 19: Distinct user question 3
    turns.push(NormalizedConversationTurn {
        external_id: Some("ext-t19".to_string()),
        turn_index: 19,
        prompt: "Are all performance targets met?".to_string(),
        title: None,
        turn_kind: None,
        agent_role: None,
        parent_external_id: None,
        model: Some("gemini-2.5-pro".to_string()),
        parts: vec![NormalizedConversationPart {
            role: ConversationPartRole::Assistant,
            kind: ConversationPartKind::Text,
            text: Some("Yes, all targets met.".to_string()),
            language: None,
            command: None,
            cwd: None,
            status: None,
            exit_code: None,
            command_label: None,
            source_execution_id: None,
            content_card: None,
            metadata_json: None,
        }],
        ..Default::default()
    });

    let session = NormalizedConversationSession {
        external_id: "sess-adv-stress-01".to_string(),
        title: Some("Database Concurrency & Caching Deep-Dive".to_string()),
        project_path: Some("/workspace".to_string()),
        started_at: Some("2026-10-28T00:00:00Z".to_string()),
        updated_at: Some("2026-10-28T01:00:00Z".to_string()),
        source_locator: Some("file:///workspace/session.jsonl".to_string()),
        source_fingerprint: Some("fp-stress-session-001".to_string()),
        turns,
        ..Default::default()
    };

    // 2. Import session into SQLite
    import_conversation_sessions_sqlx(&pool, &source, &[session], false)
        .await
        .unwrap();

    // 3. Raw SQLite verification of columns, indices, and row counts
    let total_turns: i64 = sqlx::query_scalar("SELECT count(*) FROM conversation_turns")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(total_turns, 20, "Must persist exactly 20 turns");

    let subagent_count: i64 =
        sqlx::query_scalar("SELECT count(*) FROM conversation_turns WHERE turn_kind = 'subagent'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(subagent_count, 15, "Must persist exactly 15 subagent turns");

    let continuation_count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM conversation_turns WHERE turn_kind IN ('continuation', 'main_continuation')",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(
        continuation_count, 2,
        "Must persist exactly 2 continuation turns"
    );

    // Verify parent_turn_idx resolution in SQLite
    type SubagentProcessRow = (i64, Option<String>, Option<String>, Option<i64>);
    let subagent_rows: Vec<SubagentProcessRow> = sqlx::query_as(
            "SELECT turn_index, turn_kind, agent_role, parent_turn_idx FROM conversation_turns WHERE turn_kind = 'subagent' ORDER BY turn_index ASC",
        )
        .fetch_all(&pool)
        .await
        .unwrap();

    assert_eq!(subagent_rows.len(), 15);
    for (turn_index, kind, role, parent_id) in &subagent_rows {
        assert_eq!(kind.as_deref(), Some("subagent"));
        assert!(
            role.is_some(),
            "agent_role must be persisted for turn {turn_index}"
        );
        assert!(
            parent_id.is_some(),
            "parent_turn_id must be resolved for turn {turn_index}"
        );
    }

    // Verify index on conversation_turns exists
    let index_rows: Vec<(i64, String, i64, String, i64)> =
        sqlx::query_as("PRAGMA index_list(conversation_turns)")
            .fetch_all(&pool)
            .await
            .unwrap();
    assert!(
        !index_rows.is_empty(),
        "Indices must exist on conversation_turns"
    );

    // 4. Domain session detail loading and question grouping
    let sessions = list_conversation_sessions_sqlx(&pool, None, Some(&source.id), None, 10, 0)
        .await
        .unwrap();
    assert_eq!(sessions.len(), 1);
    let session_id = &sessions[0].session.id;

    let detail = load_conversation_session_detail_sqlx(&pool, session_id)
        .await
        .unwrap();

    // Must group into exactly 3 questions
    assert_eq!(detail.turns.len(), 3, "Must fold into exactly 3 turns");

    // Turn 1: 1 主轮次 + 14 个历史伪轮次折叠进 parts
    assert_eq!(
        detail.turns[0].turn.prompt,
        "Please analyze the concurrency bottlenecks in our database layer.",
        "Turn 1 prompt must be from root user turn"
    );
    assert!(!detail.turns[0].turn.is_subagent());
    assert!(
        !detail.turns[0].parts.is_empty(),
        "折叠进来的历史伪轮次正文必须承载在 parts 中"
    );

    // Turn 2: 1 主轮次 + 3 个历史伪轮次
    assert_eq!(
        detail.turns[1].turn.prompt, "Now implement the cache layer for query results.",
        "Turn 2 prompt must be from second user turn"
    );
    assert!(!detail.turns[1].turn.is_subagent());
    assert!(!detail.turns[1].parts.is_empty());

    // Turn 3: 单轮次
    assert_eq!(
        detail.turns[2].turn.prompt, "Are all performance targets met?",
        "Turn 3 prompt must be from third user turn"
    );
    assert!(!detail.turns[2].turn.is_subagent());

    // 5. Verify list_conversation_turn_details_sqlx matches
    let q_details = super::list_conversation_turn_details_sqlx(&pool, session_id, None, 10, 0)
        .await
        .unwrap();
    assert_eq!(q_details.len(), 3);
    assert_eq!(q_details[0].turn.id, detail.turns[0].turn.id);
    assert_eq!(q_details[1].turn.id, detail.turns[1].turn.id);
    assert_eq!(q_details[2].turn.id, detail.turns[2].turn.id);
}

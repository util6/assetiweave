use super::*;
use crate::backend::application::{
    AppService, ConversationCardGetParams, ConversationOutlineParams,
};
use crate::backend::domain::conversations::outline::ConversationOutlineDetailLevel;
use crate::backend::domain::conversations::{
    ConversationAdapter, ConversationAdapterKind, ConversationAdapterTrustState,
    ConversationPartKind, ConversationPartRole, ConversationRecordKind, ConversationSourceKind,
    ConversationStream, NormalizedConversationPart, NormalizedConversationSession,
    NormalizedConversationTurn,
};
use crate::backend::store::conversations::conversation_repo::{
    apply_reprojected_sessions_sqlx, import_conversation_sessions_sqlx,
    list_conversation_sessions_filtered_sqlx, load_conversation_block_detail_sqlx,
    load_conversation_turn_detail_sqlx, load_session_model_turn_counts_sqlx,
    load_sessions_for_reprojection_sqlx, upsert_conversation_adapter_sqlx,
    upsert_conversation_stream_sqlx, ConversationSessionListFilter,
};
use crate::backend::store::conversations::three_tier::translations::update_part_translation_sqlx;
use std::collections::BTreeSet;

fn sample_adapter(id: &str) -> ConversationAdapter {
    ConversationAdapter {
        id: id.to_string(),
        name: "ThreeTier Test".to_string(),
        kind: ConversationAdapterKind::External,
        version: "1.0.0".to_string(),
        enabled: true,
        manifest_path: None,
        executable_path: None,
        content_hash: None,
        trusted_hash: None,
        trust_state: ConversationAdapterTrustState::Trusted,
        protocol_version: None,
        capabilities: vec!["conversations.read".to_string()],
        input_kinds: vec![ConversationSourceKind::Directory],
        card_contract_version: None,
        card_kinds: Vec::new(),
        projection_version: None,
        app_kind: None,
        created_at: "2026-12-21T00:00:00Z".to_string(),
        updated_at: "2026-12-21T00:00:00Z".to_string(),
    }
}

fn sample_stream(id: &str, adapter_id: &str) -> ConversationStream {
    ConversationStream {
        id: id.to_string(),
        adapter_id: adapter_id.to_string(),
        name: "ThreeTier Stream".to_string(),
        kind: ConversationSourceKind::Directory,
        location: "~/.codex".to_string(),
        config_json: None,
        created_at: "2026-12-21T00:00:00Z".to_string(),
        updated_at: "2026-12-21T00:00:00Z".to_string(),
    }
}

fn make_turn(index: i64, label: &str) -> NormalizedConversationTurn {
    NormalizedConversationTurn {
        external_id: Some(format!("ext-turn-{index}")),
        parent_external_id: None,
        turn_index: index,
        prompt: format!("Question {index} about {label}"),
        title: Some(format!("Turn {index}")),
        started_at: Some(format!("2026-12-21T00:{:02}:00Z", index % 60)),
        ended_at: None,
        model: Some("gpt-5".to_string()),
        turn_kind: None,
        agent_role: None,
        prompt_kind: None,
        prompt_tag: None,
        usage: None,
        parts: vec![
            NormalizedConversationPart {
                role: ConversationPartRole::Tool,
                kind: ConversationPartKind::Command,
                text: Some(format!("output-{label}")),
                language: None,
                command: Some(format!("echo {label}")),
                cwd: Some("~/work".to_string()),
                status: Some("completed".to_string()),
                exit_code: Some(0),
                command_label: Some("Run check".to_string()),
                source_execution_id: Some(format!("exec-{index}")),
                content_card: None,
                metadata_json: None,
            },
            NormalizedConversationPart {
                role: ConversationPartRole::Assistant,
                kind: ConversationPartKind::Tool,
                text: Some(format!("intermediate-{label}-{}", "x".repeat(600))),
                language: None,
                command: None,
                cwd: None,
                status: Some("completed".to_string()),
                exit_code: None,
                command_label: None,
                source_execution_id: None,
                content_card: None,
                metadata_json: None,
            },
            NormalizedConversationPart {
                role: ConversationPartRole::Assistant,
                kind: ConversationPartKind::Text,
                text: Some(format!("Final answer {index} for {label}")),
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
    }
}

#[tokio::test]
async fn outline_list_model_tags_and_isolated_turn_reads_survive_corrupted_cold_docs() {
    let db_path = std::env::temp_dir().join(format!("aiw-492-io-{}.db", uuid::Uuid::new_v4()));
    let service = AppService::open_with_db_path(db_path.clone())
        .await
        .expect("open service");
    let wpool = service.write_pool().expect("write pool");
    let rpool = service.read_pool();

    let adapter = sample_adapter("tt-adapter");
    let stream = sample_stream("tt-stream", "tt-adapter");
    upsert_conversation_adapter_sqlx(wpool, &adapter)
        .await
        .unwrap();
    upsert_conversation_stream_sqlx(wpool, &stream)
        .await
        .unwrap();

    let session = NormalizedConversationSession {
        external_id: "sess-isolated".to_string(),
        title: Some("Three Tier Isolation".to_string()),
        project_path: Some("~/work".to_string()),
        started_at: Some("2026-12-21T00:00:00Z".to_string()),
        updated_at: Some("2026-12-21T00:05:00Z".to_string()),
        source_locator: Some("~/work/s.jsonl".to_string()),
        source_fingerprint: Some("fp-1".to_string()),
        turns: vec![make_turn(0, "alpha"), make_turn(1, "beta")],
        execution_origin: Some("user".to_string()),
        execution_purpose: None,
        user_visible: Some(true),
    };
    import_conversation_sessions_sqlx(wpool, &stream, &[session], false)
        .await
        .unwrap();

    let list = list_conversation_sessions_filtered_sqlx(
        rpool,
        ConversationSessionListFilter {
            limit: 10,
            ..Default::default()
        },
    )
    .await
    .unwrap();
    assert_eq!(list.len(), 1);
    let sid = list[0].session.id.clone();
    let turn0_id = derive_turn_id("conversation-turn", &sid, 0);
    let (sid_bytes, _) = parse_canonical_session_id_parts(&sid).unwrap();

    // Capture a valid card id on turn 0 before corrupting turn 1's cold doc.
    let turn0_detail = load_conversation_turn_detail_sqlx(rpool, &turn0_id)
        .await
        .unwrap();
    let turn0_cmd_part_id = turn0_detail
        .parts
        .iter()
        .find(|p| p.kind == ConversationPartKind::Command)
        .unwrap()
        .id
        .clone();

    // Corrupt ONLY turn 1's cold doc BLOB.
    sqlx::query(
        "UPDATE conversation_turn_docs SET codec = 1, doc_blob = X'DEADBEEF' \
         WHERE session_id = ?1 AND turn_index = 1",
    )
    .bind(sid_bytes.as_slice())
    .execute(wpool)
    .await
    .unwrap();

    // Single-turn detail and card get on turn 0 must NOT touch turn 1's corrupted cold doc.
    let t0_again = load_conversation_turn_detail_sqlx(rpool, &turn0_id)
        .await
        .expect("turn 0 detail must ignore corrupted turn 1 doc");
    assert_eq!(t0_again.turn.prompt, "Question 0 about alpha");
    let card0 = load_conversation_block_detail_sqlx(
        rpool,
        ConversationRecordKind::Session,
        &turn0_cmd_part_id,
    )
    .await
    .expect("turn 0 card get must ignore corrupted turn 1 doc");
    assert!(card0.content.contains("echo alpha"));
    let via_svc = service
        .get_conversation_card(ConversationCardGetParams {
            card_id: turn0_cmd_part_id,
        })
        .await
        .expect("service card get must succeed");
    assert!(via_svc.content.contains("echo alpha"));

    // Now delete ALL cold docs for the session.
    sqlx::query("DELETE FROM conversation_turn_docs WHERE session_id = ?1")
        .bind(sid_bytes.as_slice())
        .execute(wpool)
        .await
        .unwrap();

    // L1 outline, list, and model_tags must ALL succeed with ZERO cold docs.
    let (_, qa_turns) = load_session_outline_qa_sqlx(rpool, ConversationRecordKind::Session, &sid)
        .await
        .expect("L1 outline QA must succeed without cold docs");
    assert_eq!(qa_turns.len(), 2);
    assert_eq!(
        qa_turns[0].response.as_deref(),
        Some("Final answer 0 for alpha")
    );
    assert!(qa_turns[0].detail_chars > 0);

    let outline = service
        .get_conversation_outline(ConversationOutlineParams {
            id: sid.clone(),
            detail_level: ConversationOutlineDetailLevel::Prompts,
            layer: Some("outline".to_string()),
        })
        .await
        .expect("AppService --layer outline must succeed without cold docs");
    assert!(matches!(
        outline,
        crate::backend::domain::conversations::ConversationOutline::Session(_)
    ));

    let list_after = list_conversation_sessions_filtered_sqlx(
        rpool,
        ConversationSessionListFilter {
            limit: 10,
            ..Default::default()
        },
    )
    .await
    .unwrap();
    assert_eq!(list_after.len(), 1);
    assert_eq!(list_after[0].turn_count, 2);

    let tags = load_session_model_turn_counts_sqlx(
        rpool,
        ConversationRecordKind::Session,
        std::slice::from_ref(&sid),
    )
    .await
    .unwrap();
    assert_eq!(tags[&sid][0].raw_model, "gpt-5");
    assert_eq!(tags[&sid][0].total_count, 2);

    let _ = std::fs::remove_file(&db_path);
}

#[tokio::test]
async fn offline_reprojection_keeps_qa_and_translations_untouched_and_unknown_card_readable() {
    let db_path = std::env::temp_dir().join(format!("aiw-492-reproj-{}.db", uuid::Uuid::new_v4()));
    let service = AppService::open_with_db_path(db_path.clone())
        .await
        .expect("open service");
    let wpool = service.write_pool().expect("write pool");
    let rpool = service.read_pool();

    let adapter = sample_adapter("rp-adapter");
    let stream = sample_stream("rp-stream", "rp-adapter");
    upsert_conversation_adapter_sqlx(wpool, &adapter)
        .await
        .unwrap();
    upsert_conversation_stream_sqlx(wpool, &stream)
        .await
        .unwrap();

    let mut turn = make_turn(0, "gamma");
    turn.parts.push(NormalizedConversationPart {
        role: ConversationPartRole::Assistant,
        kind: ConversationPartKind::Text,
        text: Some("Future card body".to_string()),
        language: None,
        command: None,
        cwd: None,
        status: None,
        exit_code: None,
        command_label: None,
        source_execution_id: None,
        content_card: Some(crate::backend::domain::ConversationContentCardDescriptor {
            schema_version: 1,
            kind: "future.custom-widget".to_string(),
            renderer: Some("plain".to_string()),
            semantic_role: Some("note".to_string()),
        }),
        metadata_json: None,
    });
    let session = NormalizedConversationSession {
        external_id: "sess-reproj".to_string(),
        title: Some("Reproject Offline".to_string()),
        project_path: Some("~/work".to_string()),
        started_at: Some("2026-12-21T00:00:00Z".to_string()),
        updated_at: Some("2026-12-21T00:01:00Z".to_string()),
        source_locator: Some("~/work/r.jsonl".to_string()),
        source_fingerprint: Some("fp-rp".to_string()),
        turns: vec![turn],
        execution_origin: Some("user".to_string()),
        execution_purpose: None,
        user_visible: Some(true),
    };
    import_conversation_sessions_sqlx(wpool, &stream, &[session], false)
        .await
        .unwrap();

    let list = list_conversation_sessions_filtered_sqlx(
        rpool,
        ConversationSessionListFilter {
            limit: 10,
            ..Default::default()
        },
    )
    .await
    .unwrap();
    let sid = list[0].session.id.clone();
    let (sid_bytes, _) = parse_canonical_session_id_parts(&sid).unwrap();
    let detail_before =
        load_session_turns_hydrated_sqlx(rpool, ConversationRecordKind::Session, &sid_bytes, &sid)
            .await
            .unwrap();
    let cmd_id = detail_before[0]
        .parts
        .iter()
        .find(|p| p.kind == ConversationPartKind::Command)
        .unwrap()
        .id
        .clone();
    update_part_translation_sqlx(wpool, ConversationRecordKind::Session, &cmd_id, "译文-命令")
        .await
        .unwrap();

    // Verify unknown future card is readable with schema_ver = 1.
    let schema_ver: i64 = sqlx::query_scalar(
        "SELECT schema_ver FROM conversation_turn_docs WHERE session_id = ?1 AND turn_index = 0",
    )
    .bind(sid_bytes.as_slice())
    .fetch_one(rpool)
    .await
    .unwrap();
    assert_eq!(schema_ver, 1);

    let qa_before: Vec<u8> = sqlx::query_scalar(
        "SELECT qa_blob FROM conversation_turn_qa WHERE session_id = ?1 AND turn_index = 0",
    )
    .bind(sid_bytes.as_slice())
    .fetch_one(rpool)
    .await
    .unwrap();
    let trans_before: (i64, String) = sqlx::query_as(
        "SELECT COUNT(*), MIN(updated_at) FROM conversation_translations WHERE session_id = ?1",
    )
    .bind(sid_bytes.as_slice())
    .fetch_one(rpool)
    .await
    .unwrap();

    // Delete the source stream to simulate an offline deleted-source session, then reproject.
    sqlx::query("DELETE FROM conversation_streams WHERE id = 'rp-stream'")
        .execute(wpool)
        .await
        .unwrap();
    let origins =
        load_sessions_for_reprojection_sqlx(rpool, None, Some("rp-adapter"), &BTreeSet::new())
            .await
            .unwrap();
    assert_eq!(origins.len(), 1);
    let mut next_payload = origins[0].payload.clone();
    let turn0_id = next_payload.turns[0].id.clone();
    next_payload.turns[0].parts.push(ConversationPart {
        id: "synthetic-extra".to_string(),
        turn_id: turn0_id,
        part_index: 99,
        role: ConversationPartRole::Assistant,
        kind: ConversationPartKind::Tool,
        text: Some("offline reprojected note".to_string()),
        language: None,
        command: None,
        cwd: None,
        status: Some("completed".to_string()),
        exit_code: None,
        command_label: None,
        source_execution_id: None,
        content_card: None,
        metadata_json: None,
        translated_text: None,
        signal: None,
        tool_name: None,
        file_path: None,
    });
    let report = apply_reprojected_sessions_sqlx(wpool, &origins, &[next_payload])
        .await
        .unwrap();
    assert_eq!(report.updated_sessions, 1);

    // QA and translations tables must be byte-for-byte / timestamp-for-timestamp untouched.
    let qa_after: Vec<u8> = sqlx::query_scalar(
        "SELECT qa_blob FROM conversation_turn_qa WHERE session_id = ?1 AND turn_index = 0",
    )
    .bind(sid_bytes.as_slice())
    .fetch_one(rpool)
    .await
    .unwrap();
    let trans_after: (i64, String) = sqlx::query_as(
        "SELECT COUNT(*), MIN(updated_at) FROM conversation_translations WHERE session_id = ?1",
    )
    .bind(sid_bytes.as_slice())
    .fetch_one(rpool)
    .await
    .unwrap();
    assert_eq!(qa_before, qa_after);
    assert_eq!(trans_before, trans_after);

    let detail_after =
        load_session_turns_hydrated_sqlx(rpool, ConversationRecordKind::Session, &sid_bytes, &sid)
            .await
            .unwrap();
    assert!(detail_after[0]
        .parts
        .iter()
        .any(|p| p.translated_text.as_deref() == Some("译文-命令")));
    assert!(detail_after[0]
        .parts
        .iter()
        .any(|p| p.text.as_deref() == Some("Future card body")));

    let _ = std::fs::remove_file(&db_path);
}

#[tokio::test(flavor = "multi_thread")]
async fn latest_prompt_preview_caps_at_160_chars() {
    let db_path = std::env::temp_dir().join(format!(
        "assetiweave-prompt-preview-160-{}.db",
        uuid::Uuid::new_v4()
    ));
    let db = crate::backend::store::database_pool::open_migrated_database(
        &db_path,
        crate::backend::store::database_pool::DatabasePoolProfile::ResidentHost,
    )
    .await
    .expect("open db");
    let wp = db.write_pool().unwrap();
    let long_prompt = "你".repeat(260);
    let (cid, sid) =
        crate::backend::store::conversations::three_tier::test_seed::seed_three_tier_session_sqlx(
            wp,
            &crate::backend::store::conversations::three_tier::test_seed::SeedSessionRow {
                source_id: "preview-src",
                adapter_id: "codex",
                external_id: "preview-ext",
                title: "Preview cap test",
                ..Default::default()
            },
        )
        .await
        .unwrap();
    crate::backend::store::conversations::three_tier::test_seed::seed_three_tier_turn_sqlx(
        wp,
        &crate::backend::store::conversations::three_tier::test_seed::SeedTurnRow {
            session_id: sid,
            canonical_session_id: &cid,
            turn_index: 0,
            prompt: &long_prompt,
            ..Default::default()
        },
    )
    .await
    .unwrap();
    let preview: String = sqlx::query_scalar(
        "SELECT latest_prompt_preview FROM conversation_sessions WHERE session_id = ?1",
    )
    .bind(sid.as_slice())
    .fetch_one(db.read_pool())
    .await
    .unwrap();
    assert_eq!(preview.chars().count(), 160);
    let _ = std::fs::remove_file(&db_path);
}

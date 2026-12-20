use super::*;
use crate::backend::domain::conversations::{
    ConversationAdapter, ConversationAdapterKind, ConversationAdapterTrustState,
    ConversationPartKind, ConversationPartRole, ConversationRecordKind, ConversationSourceKind,
    ConversationStream, NormalizedConversationPart, NormalizedConversationSession,
    NormalizedConversationTurn,
};
use crate::backend::store::conversations::conversation_repo::{
    import_conversation_sessions_sqlx, list_conversation_sessions_filtered_sqlx,
    upsert_conversation_adapter_sqlx, upsert_conversation_stream_sqlx,
    ConversationSessionListFilter,
};
use crate::backend::store::conversations::three_tier::turn_io::load_session_turns_hydrated_sqlx;
use crate::backend::store::conversations::web_record_repo::{
    import_web_record_sessions_sqlx, list_web_record_sessions_sqlx,
    load_web_record_session_detail_sqlx,
};
use crate::backend::store::database_pool::{open_migrated_database, DatabasePoolProfile};

fn adapter(id: &str) -> ConversationAdapter {
    ConversationAdapter {
        id: id.to_string(),
        name: "Trans Test".to_string(),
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

fn stream(id: &str, adapter_id: &str) -> ConversationStream {
    ConversationStream {
        id: id.to_string(),
        adapter_id: adapter_id.to_string(),
        name: "Trans Stream".to_string(),
        kind: ConversationSourceKind::Directory,
        location: "~/.codex".to_string(),
        config_json: None,
        created_at: "2026-12-21T00:00:00Z".to_string(),
        updated_at: "2026-12-21T00:00:00Z".to_string(),
    }
}

fn part_cmd(cmd: &str) -> NormalizedConversationPart {
    NormalizedConversationPart {
        role: ConversationPartRole::Tool,
        kind: ConversationPartKind::Command,
        text: Some("ok".to_string()),
        language: None,
        command: Some(cmd.to_string()),
        cwd: Some("~/repo".to_string()),
        status: Some("completed".to_string()),
        exit_code: Some(0),
        command_label: Some("Run".to_string()),
        source_execution_id: None,
        content_card: None,
        metadata_json: None,
    }
}

fn part_tool(text: &str) -> NormalizedConversationPart {
    NormalizedConversationPart {
        role: ConversationPartRole::Assistant,
        kind: ConversationPartKind::Tool,
        text: Some(text.to_string()),
        language: None,
        command: None,
        cwd: None,
        status: Some("completed".to_string()),
        exit_code: None,
        command_label: None,
        source_execution_id: None,
        content_card: None,
        metadata_json: None,
    }
}

fn part_answer(text: &str) -> NormalizedConversationPart {
    NormalizedConversationPart {
        role: ConversationPartRole::Assistant,
        kind: ConversationPartKind::Text,
        text: Some(text.to_string()),
        language: None,
        command: None,
        cwd: None,
        status: None,
        exit_code: None,
        command_label: None,
        source_execution_id: None,
        content_card: None,
        metadata_json: None,
    }
}

#[tokio::test]
async fn sidecar_translations_survive_part_index_shifts_for_conversation_and_web() {
    let db_path = std::env::temp_dir().join(format!("aiw-492-trans-{}.db", uuid::Uuid::new_v4()));
    let db = open_migrated_database(&db_path, DatabasePoolProfile::ResidentHost)
        .await
        .expect("open db");
    let wpool = db.write_pool().expect("write pool");
    let rpool = db.read_pool();

    // ---- Conversation family ----
    let conv_adapter = adapter("conv-tr");
    let conv_stream = stream("conv-tr-stream", "conv-tr");
    upsert_conversation_adapter_sqlx(wpool, &conv_adapter)
        .await
        .unwrap();
    upsert_conversation_stream_sqlx(wpool, &conv_stream)
        .await
        .unwrap();

    let v1 = NormalizedConversationSession {
        external_id: "s-shift".to_string(),
        title: Some("Shift Test".to_string()),
        project_path: Some("~/repo".to_string()),
        started_at: Some("2026-12-21T00:00:00Z".to_string()),
        updated_at: Some("2026-12-21T00:01:00Z".to_string()),
        source_locator: Some("~/repo/s.jsonl".to_string()),
        source_fingerprint: Some("fp-v1".to_string()),
        turns: vec![NormalizedConversationTurn {
            external_id: Some("t-0".to_string()),
            turn_index: 0,
            prompt: "Run checks".to_string(),
            started_at: Some("2026-12-21T00:00:00Z".to_string()),
            parts: vec![
                part_cmd("cargo test"),
                part_tool("Retained note body"),
                part_answer("All green summary"),
            ],
            ..Default::default()
        }],
        execution_origin: Some("user".to_string()),
        execution_purpose: None,
        user_visible: Some(true),
    };
    import_conversation_sessions_sqlx(wpool, &conv_stream, &[v1], false)
        .await
        .unwrap();

    let sid = list_conversation_sessions_filtered_sqlx(
        rpool,
        ConversationSessionListFilter {
            limit: 10,
            ..Default::default()
        },
    )
    .await
    .unwrap()[0]
        .session
        .id
        .clone();
    let (sid_bytes, _) =
        crate::backend::domain::conversations::id::parse_canonical_session_id_parts(&sid).unwrap();
    let initial =
        load_session_turns_hydrated_sqlx(rpool, ConversationRecordKind::Session, &sid_bytes, &sid)
            .await
            .unwrap();
    let cmd_pid = initial[0]
        .parts
        .iter()
        .find(|p| p.command.as_deref() == Some("cargo test"))
        .unwrap()
        .id
        .clone();
    let note_pid = initial[0]
        .parts
        .iter()
        .find(|p| p.text.as_deref() == Some("Retained note body"))
        .unwrap()
        .id
        .clone();
    let ans_pid = initial[0]
        .parts
        .iter()
        .find(|p| p.text.as_deref() == Some("All green summary"))
        .unwrap()
        .id
        .clone();

    update_part_translation_sqlx(wpool, ConversationRecordKind::Session, &cmd_pid, "运行测试")
        .await
        .unwrap();
    update_part_translation_sqlx(
        wpool,
        ConversationRecordKind::Session,
        &note_pid,
        "保留说明正文",
    )
    .await
    .unwrap();
    update_part_translation_sqlx(
        wpool,
        ConversationRecordKind::Session,
        &ans_pid,
        "全部通过总结",
    )
    .await
    .unwrap();

    // Simulate adapter upgrade inserting two new parts before all existing parts,
    // shifting every part_index downward!
    let v2 = NormalizedConversationSession {
        external_id: "s-shift".to_string(),
        title: Some("Shift Test".to_string()),
        project_path: Some("~/repo".to_string()),
        started_at: Some("2026-12-21T00:00:00Z".to_string()),
        updated_at: Some("2026-12-21T00:02:00Z".to_string()),
        source_locator: Some("~/repo/s.jsonl".to_string()),
        source_fingerprint: Some("fp-v2".to_string()),
        turns: vec![NormalizedConversationTurn {
            external_id: Some("t-0".to_string()),
            turn_index: 0,
            prompt: "Run checks".to_string(),
            started_at: Some("2026-12-21T00:00:00Z".to_string()),
            parts: vec![
                part_cmd("echo prep-1"),
                part_tool("prep-2"),
                part_cmd("cargo test"),
                part_tool("Retained note body"),
                part_answer("All green summary"),
            ],
            ..Default::default()
        }],
        execution_origin: Some("user".to_string()),
        execution_purpose: None,
        user_visible: Some(true),
    };
    import_conversation_sessions_sqlx(wpool, &conv_stream, &[v2], false)
        .await
        .unwrap();

    let after =
        load_session_turns_hydrated_sqlx(rpool, ConversationRecordKind::Session, &sid_bytes, &sid)
            .await
            .unwrap();
    assert_eq!(
        after[0]
            .parts
            .iter()
            .find(|p| p.command.as_deref() == Some("cargo test"))
            .and_then(|p| p.translated_text.as_deref()),
        Some("运行测试")
    );
    assert_eq!(
        after[0]
            .parts
            .iter()
            .find(|p| p.text.as_deref() == Some("Retained note body"))
            .and_then(|p| p.translated_text.as_deref()),
        Some("保留说明正文")
    );
    assert_eq!(
        after[0]
            .parts
            .iter()
            .find(|p| p.text.as_deref() == Some("All green summary"))
            .and_then(|p| p.translated_text.as_deref()),
        Some("全部通过总结")
    );

    // ---- Web record family ----
    let web_adapter = adapter("web-tr");
    let web_stream = stream("chatgpt-web-export", "web-tr");
    upsert_conversation_adapter_sqlx(wpool, &web_adapter)
        .await
        .unwrap();
    upsert_conversation_stream_sqlx(wpool, &web_stream)
        .await
        .unwrap();

    let w1 = NormalizedConversationSession {
        external_id: "w-shift".to_string(),
        title: Some("Web Shift".to_string()),
        project_path: None,
        started_at: Some("2026-12-21T00:00:00Z".to_string()),
        updated_at: Some("2026-12-21T00:01:00Z".to_string()),
        source_locator: None,
        source_fingerprint: Some("w-fp-1".to_string()),
        turns: vec![NormalizedConversationTurn {
            turn_index: 0,
            prompt: "Web question".to_string(),
            started_at: Some("2026-12-21T00:00:00Z".to_string()),
            parts: vec![
                part_tool("Web process note"),
                part_answer("Web final answer"),
            ],
            ..Default::default()
        }],
        ..Default::default()
    };
    import_web_record_sessions_sqlx(wpool, &web_stream, &[w1], false)
        .await
        .unwrap();
    let wsid = list_web_record_sessions_sqlx(rpool, None, None, None, 10, 0)
        .await
        .unwrap()[0]
        .session
        .id
        .clone();
    let w_before = load_web_record_session_detail_sqlx(rpool, &wsid)
        .await
        .unwrap();
    let w_note_pid = w_before.turns[0]
        .parts
        .iter()
        .find(|p| p.text.as_deref() == Some("Web process note"))
        .unwrap()
        .id
        .clone();
    let w_ans_pid = w_before.turns[0]
        .parts
        .iter()
        .find(|p| p.text.as_deref() == Some("Web final answer"))
        .unwrap()
        .id
        .clone();
    update_part_translation_sqlx(
        wpool,
        ConversationRecordKind::Web,
        &w_note_pid,
        "网页过程译文",
    )
    .await
    .unwrap();
    update_part_translation_sqlx(
        wpool,
        ConversationRecordKind::Web,
        &w_ans_pid,
        "网页结论译文",
    )
    .await
    .unwrap();

    let w2 = NormalizedConversationSession {
        external_id: "w-shift".to_string(),
        title: Some("Web Shift".to_string()),
        project_path: None,
        started_at: Some("2026-12-21T00:00:00Z".to_string()),
        updated_at: Some("2026-12-21T00:02:00Z".to_string()),
        source_locator: None,
        source_fingerprint: Some("w-fp-2".to_string()),
        turns: vec![NormalizedConversationTurn {
            turn_index: 0,
            prompt: "Web question".to_string(),
            started_at: Some("2026-12-21T00:00:00Z".to_string()),
            parts: vec![
                part_tool("Inserted web prelude"),
                part_tool("Web process note"),
                part_answer("Web final answer"),
            ],
            ..Default::default()
        }],
        ..Default::default()
    };
    import_web_record_sessions_sqlx(wpool, &web_stream, &[w2], false)
        .await
        .unwrap();
    let w_after = load_web_record_session_detail_sqlx(rpool, &wsid)
        .await
        .unwrap();
    assert_eq!(
        w_after.turns[0]
            .parts
            .iter()
            .find(|p| p.text.as_deref() == Some("Web process note"))
            .and_then(|p| p.translated_text.as_deref()),
        Some("网页过程译文")
    );
    assert_eq!(
        w_after.turns[0]
            .parts
            .iter()
            .find(|p| p.text.as_deref() == Some("Web final answer"))
            .and_then(|p| p.translated_text.as_deref()),
        Some("网页结论译文")
    );

    let _ = std::fs::remove_file(&db_path);
}

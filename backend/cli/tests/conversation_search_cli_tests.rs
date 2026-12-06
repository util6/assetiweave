use std::path::Path;

use assert_cmd::Command;
use asset_core::application::AppService;
use asset_core::domain::{
    ConversationAdapter, ConversationAdapterKind, ConversationAdapterTrustState,
    ConversationPartKind, ConversationPartRole, ConversationSourceKind, ConversationStream,
    NormalizedConversationPart, NormalizedConversationSession, NormalizedConversationTurn,
};
use asset_core::infrastructure::runtime::RuntimeRole;
use asset_core::store::{
    import_conversation_sessions_sqlx, upsert_conversation_adapter_sqlx,
    upsert_conversation_stream_sqlx,
};
use serde_json::Value;
use tempfile::tempdir;

fn aiwc(home: &Path) -> Command {
    let mut command = Command::cargo_bin("aiwc").expect("aiwc binary is built");
    command
        .env("HOME", home)
        .env("ASSETIWEAVE_DB_PATH", home.join("app.db"));
    command
}

fn run_search_json(home: &Path, extra_args: &[&str]) -> Value {
    let mut args = vec!["conversation", "search", "--query", "cli evidence"];
    args.extend_from_slice(extra_args);
    args.extend_from_slice(&["--format", "json"]);
    let assert = aiwc(home).args(&args).assert().success();
    let stdout = String::from_utf8(assert.get_output().stdout.clone()).expect("utf8 stdout");
    let parsed: Value = serde_json::from_str(&stdout).unwrap_or_else(|err| {
        panic!("invalid json from aiwc conversation search: {err}\n{stdout}")
    });
    assert_eq!(
        parsed["ok"], true,
        "unexpected cli error response: {parsed}"
    );
    parsed["data"].clone()
}

#[tokio::test(flavor = "multi_thread")]
async fn cli_search_conversations_forwards_semantic_roles_kinds_union_and_include_answers() {
    let dir = tempdir().expect("create temp dir");
    let home = dir.path();
    let db_path = home.join("app.db");

    {
        let runtime = AppService::bootstrap_runtime(db_path, RuntimeRole::OneShot)
            .await
            .expect("bootstrap isolated runtime");
        let service = AppService::from_runtime(&runtime);
        let pool = service.pool();
        let tenant_id = service.tenant_id();

        let now = "2026-01-01T00:00:00Z".to_string();
        let adapter = ConversationAdapter {
            id: "cli-fixture".to_string(),
            name: "CLI Fixture".to_string(),
            kind: ConversationAdapterKind::External,
            version: "0.1.0".to_string(),
            enabled: true,
            manifest_path: Some(home.join("manifest.json").to_string_lossy().to_string()),
            executable_path: None,
            content_hash: None,
            trusted_hash: None,
            trust_state: ConversationAdapterTrustState::Trusted,
            protocol_version: Some(1),
            capabilities: Vec::new(),
            input_kinds: vec![ConversationSourceKind::Directory],
            card_contract_version: None,
            card_kinds: Vec::new(),
            projection_version: Some(1),
            app_kind: None,
            created_at: now.clone(),
            updated_at: now.clone(),
        };
        let source = ConversationStream {
            id: "cli-fixture-source".to_string(),
            adapter_id: "cli-fixture".to_string(),
            name: "CLI Source".to_string(),
            kind: ConversationSourceKind::Directory,
            location: home.to_string_lossy().to_string(),
            config_json: None,
            created_at: now.clone(),
            updated_at: now,
        };
        let part = |kind: ConversationPartKind, text: &str, card_type: &str, role: &str| {
            NormalizedConversationPart {
                role: ConversationPartRole::Assistant,
                kind,
                text: Some(text.to_string()),
                language: None,
                command: None,
                cwd: None,
                status: None,
                exit_code: None,
                command_label: None,
                source_execution_id: None,
                content_card: None,
                metadata_json: Some(format!(
                    r#"{{"content_card":{{"type":"{card_type}","semantic_role":"{role}","format":"markdown"}}}}"#
                )),
            }
        };
        let session = NormalizedConversationSession {
            external_id: "cli-session".to_string(),
            title: Some("CLI Fixture".to_string()),
            project_path: Some(home.join("project").to_string_lossy().to_string()),
            started_at: None,
            updated_at: None,
            source_locator: None,
            source_fingerprint: None,
            turns: vec![NormalizedConversationTurn {
                external_id: Some("turn-1".to_string()),
                turn_index: 0,
                prompt: "cli evidence prompt".to_string(),
                title: None,
                started_at: None,
                ended_at: None,
                model: None,
                parts: vec![
                    part(
                        ConversationPartKind::Tool,
                        "cli evidence mcp",
                        "cli-fixture.mcp-call",
                        "mcp",
                    ),
                    part(
                        ConversationPartKind::FileChange,
                        "cli evidence diff",
                        "cli-fixture.patch",
                        "file-change",
                    ),
                    part(
                        ConversationPartKind::Text,
                        "cli evidence answer",
                        "cli-fixture.answer",
                        "answer",
                    ),
                ],
                ..Default::default()
            }],
            ..Default::default()
        };

        upsert_conversation_adapter_sqlx(pool, tenant_id, &adapter)
            .await
            .expect("upsert adapter");
        upsert_conversation_stream_sqlx(pool, tenant_id, &source)
            .await
            .expect("upsert source");
        import_conversation_sessions_sqlx(pool, tenant_id, &source, &[session], false)
            .await
            .expect("import session");
    }

    let by_role = run_search_json(home, &["--semantic-roles", "mcp"]);
    assert_eq!(by_role["total_count"], 1, "by_role={by_role}");
    assert_eq!(
        by_role["hits"][0]["card_type"].as_str(),
        Some("cli-fixture.mcp-call")
    );

    let union = run_search_json(
        home,
        &["--semantic-roles", "mcp", "--kinds", "cli-fixture.patch"],
    );
    assert_eq!(union["total_count"], 2, "union={union}");
    let union_types: Vec<&str> = union["hits"]
        .as_array()
        .expect("union hits array")
        .iter()
        .filter_map(|hit| hit["card_type"].as_str())
        .collect();
    assert!(
        union_types.contains(&"cli-fixture.mcp-call") && union_types.contains(&"cli-fixture.patch"),
        "expected both mcp-call and patch in union hits, got {union_types:?}"
    );

    let without_answers = run_search_json(home, &["--include-answers", "false"]);
    assert_eq!(
        without_answers["total_count"], 3,
        "without_answers={without_answers}"
    );
    assert!(without_answers["hits"]
        .as_array()
        .expect("without_answers hits array")
        .iter()
        .all(|hit| hit["card_type"].as_str() != Some("cli-fixture.answer")));
}

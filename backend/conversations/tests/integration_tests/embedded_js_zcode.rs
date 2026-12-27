use super::*;
use conversations::{
    import_conversation_sessions_sqlx, list_recent_conversation_sessions_sqlx,
    load_conversation_session_detail_sqlx, read_source_sessions_with_adapter_with_settings,
    upsert_conversation_adapter_sqlx, upsert_conversation_stream_sqlx,
    validate_conversation_adapter_package_dir, ConversationSourceKind, ConversationStream,
};
use rusqlite::Connection;
use serde_json::json;

fn seed_zcode_sqlite(db_path: &Path) {
    let conn = Connection::open(db_path).expect("open zcode sqlite");
    conn.execute_batch(
        r#"
        CREATE TABLE session (
            id TEXT PRIMARY KEY,
            title TEXT,
            directory TEXT,
            time_updated INTEGER
        );
        CREATE TABLE message (
            id TEXT PRIMARY KEY,
            session_id TEXT,
            time_created INTEGER,
            data TEXT
        );
        CREATE TABLE part (
            id TEXT PRIMARY KEY,
            message_id TEXT,
            session_id TEXT,
            time_created INTEGER,
            data TEXT
        );
        "#,
    )
    .expect("create zcode schema");
    conn.execute(
        "INSERT INTO session (id, title, directory, time_updated) VALUES (?1, ?2, ?3, ?4)",
        (
            "zcode-e2e-1",
            "Embedded JS E2E",
            "/Users/dev/assetiweave",
            1_700_000_100_000i64,
        ),
    )
    .unwrap();
    conn.execute(
        "INSERT INTO message (id, session_id, time_created, data) VALUES (?1, ?2, ?3, ?4)",
        (
            "m-user",
            "zcode-e2e-1",
            1_700_000_090_000i64,
            json!({ "role": "user" }).to_string(),
        ),
    )
    .unwrap();
    conn.execute(
        "INSERT INTO part (id, message_id, session_id, time_created, data) VALUES (?1, ?2, ?3, ?4, ?5)",
        (
            "p-user",
            "m-user",
            "zcode-e2e-1",
            1_700_000_090_000i64,
            json!({ "type": "text", "text": "Run embedded JS sync check" }).to_string(),
        ),
    )
    .unwrap();
    conn.execute(
        "INSERT INTO message (id, session_id, time_created, data) VALUES (?1, ?2, ?3, ?4)",
        (
            "m-assistant",
            "zcode-e2e-1",
            1_700_000_095_000i64,
            json!({ "role": "assistant", "modelID": "glm-4.6" }).to_string(),
        ),
    )
    .unwrap();
    conn.execute(
        "INSERT INTO part (id, message_id, session_id, time_created, data) VALUES (?1, ?2, ?3, ?4, ?5)",
        (
            "p-assistant",
            "m-assistant",
            "zcode-e2e-1",
            1_700_000_095_000i64,
            json!({ "type": "text", "text": "Embedded JS sync succeeded." }).to_string(),
        ),
    )
    .unwrap();
}

#[tokio::test]
async fn embedded_js_zcode_driver_syncs_end_to_end_into_sqlite() {
    let fixture_dir = tempfile::TempDir::new().unwrap();
    let zcode_db = fixture_dir.path().join("db.sqlite");
    seed_zcode_sqlite(&zcode_db);

    let driver_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../builtin-assets/adapters/drivers/zcode");
    let pkg_validation =
        validate_conversation_adapter_package_dir(&driver_dir).expect("validate zcode driver pkg");
    assert_eq!(
        pkg_validation.manifest.runtime.protocol.as_str(),
        "embedded-js"
    );
    let manifest_validation = &pkg_validation.adapter_validation;

    let now = Utc::now().to_rfc3339();
    let adapter = ConversationAdapter {
        id: "zcode".to_string(),
        name: "ZCode".to_string(),
        kind: ConversationAdapterKind::External,
        version: manifest_validation.manifest.version.clone(),
        enabled: true,
        manifest_path: Some(manifest_validation.manifest_path.clone()),
        executable_path: Some(manifest_validation.executable_path.clone()),
        content_hash: Some(manifest_validation.content_hash.clone()),
        trusted_hash: Some(manifest_validation.content_hash.clone()),
        trust_state: ConversationAdapterTrustState::BuiltIn,
        protocol_version: Some(1),
        capabilities: manifest_validation.manifest.capabilities.clone(),
        input_kinds: manifest_validation.manifest.input_kinds.clone(),
        card_contract_version: manifest_validation.manifest.card_contract_version,
        card_kinds: manifest_validation.manifest.card_kinds.clone(),
        projection_version: manifest_validation.manifest.projection_version,
        app_kind: manifest_validation.manifest.app_kind.clone(),
        created_at: now.clone(),
        updated_at: now.clone(),
    };
    let source = ConversationStream {
        id: "stream-zcode-e2e".to_string(),
        adapter_id: "zcode".to_string(),
        name: "ZCode E2E".to_string(),
        kind: ConversationSourceKind::Sqlite,
        location: zcode_db.to_string_lossy().to_string(),
        config_json: None,
        created_at: now.clone(),
        updated_at: now.clone(),
    };

    let sessions =
        read_source_sessions_with_adapter_with_settings(Some(&adapter), &source, &json!({}))
            .await
            .expect("embedded JS source read");
    assert_eq!(sessions.len(), 1);
    assert_eq!(sessions[0].external_id, "zcode-e2e-1");

    // Persist through the real conversations repository seam into migrated SQLite.
    let test_db = TempTestDb::new("embedded-js-zcode-e2e");
    let pool = open_migrated_pool(&test_db.path).await.expect("open pool");
    upsert_conversation_adapter_sqlx(&pool, &adapter)
        .await
        .expect("upsert adapter");
    upsert_conversation_stream_sqlx(&pool, &source)
        .await
        .expect("upsert stream");

    let import_res = import_conversation_sessions_sqlx(&pool, &source, &sessions, false)
        .await
        .expect("import sessions");
    assert_eq!(import_res.session_count, 1);

    let listed = list_recent_conversation_sessions_sqlx(
        &pool,
        "1970-01-01T00:00:00Z",
        "2100-01-01T00:00:00Z",
        "/__none__",
    )
    .await
    .expect("list sessions");
    assert_eq!(listed.len(), 1);
    let session_id = &listed[0].session.session.id;

    let detail = load_conversation_session_detail_sqlx(&pool, session_id)
        .await
        .expect("load session detail");
    assert_eq!(detail.session.adapter_id, "zcode");
    assert_eq!(detail.turns.len(), 1);
    assert_eq!(detail.turns[0].parts.len(), 1);
    assert_eq!(
        detail.turns[0].parts[0].text.as_deref(),
        Some("Embedded JS sync succeeded.")
    );
}

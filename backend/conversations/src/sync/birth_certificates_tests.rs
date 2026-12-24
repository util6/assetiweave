use agent_contracts::{DriverKind, ProbeSessionReceipt, ProviderInstanceId};
use chrono::Utc;

use super::*;
use crate::model::{ConversationSourceKind, ConversationStream, NormalizedConversationSession};
use crate::storage::conversation_repo::{
    import_conversation_sessions_advanced_sqlx, import_conversation_sessions_sqlx,
    upsert_conversation_stream_sqlx,
};
use crate::test_support::create_test_pool as open_test_pool;

fn test_stream(adapter_id: &str) -> ConversationStream {
    let now = Utc::now().to_rfc3339();
    ConversationStream {
        id: format!("{adapter_id}-live"),
        adapter_id: adapter_id.to_string(),
        name: "Test stream".to_string(),
        kind: ConversationSourceKind::Live,
        location: format!("~/.{adapter_id}"),
        config_json: None,
        created_at: now.clone(),
        updated_at: now,
    }
}

fn test_session(external_id: &str, title: &str) -> NormalizedConversationSession {
    NormalizedConversationSession {
        external_id: external_id.to_string(),
        title: Some(title.to_string()),
        project_path: Some("/Users/demo/project".to_string()),
        started_at: Some("2026-12-24T00:00:00Z".to_string()),
        updated_at: Some("2026-12-24T00:01:00Z".to_string()),
        source_locator: None,
        source_fingerprint: Some("fp-1".to_string()),
        execution_origin: None,
        execution_purpose: None,
        user_visible: None,
        turns: Vec::new(),
    }
}

#[test]
fn maps_drivers_and_origins_consistently() {
    assert_eq!(driver_to_adapter_id(&DriverKind::Claude), "claude-code");
    assert_eq!(driver_to_adapter_id(&DriverKind::Codex), "codex");
    assert_eq!(driver_to_adapter_id(&DriverKind::OpenCode), "opencode");
    assert_eq!(driver_to_adapter_id(&DriverKind::CodeBuddy), "codebuddy");
    assert_eq!(
        driver_to_adapter_id(&DriverKind::Antigravity),
        "antigravity"
    );
    assert_eq!(driver_to_adapter_id(&DriverKind::DirectHttp), "direct_http");
    assert_eq!(
        driver_to_adapter_id(&DriverKind::Custom("vendor-x".to_string())),
        "vendor-x"
    );

    assert_eq!(
        disposition_for_origin("active_probe"),
        BIRTH_DISPOSITION_DROP
    );
    assert_eq!(
        disposition_for_origin("model_verification"),
        BIRTH_DISPOSITION_DROP
    );
    assert_eq!(
        disposition_for_origin("internal_execution"),
        BIRTH_DISPOSITION_HIDE
    );
}

#[tokio::test]
async fn import_paths_drop_or_hide_sessions_matching_birth_certificates() {
    let pool = open_test_pool().await;
    let stream = test_stream("antigravity");
    upsert_conversation_stream_sqlx(&pool, &stream)
        .await
        .expect("stream");

    let drop_receipt = ProbeSessionReceipt {
        driver: DriverKind::Antigravity,
        instance_id: ProviderInstanceId::parse("agy-work").expect("instance"),
        native_session_id: "sess-drop".to_string(),
        origin: "active_probe".to_string(),
        execution_purpose: None,
        session_deleted: false,
        created_at: Utc::now(),
    };
    let hide_receipt = ProbeSessionReceipt {
        driver: DriverKind::Antigravity,
        instance_id: ProviderInstanceId::parse("agy-work").expect("instance"),
        native_session_id: "sess-hide".to_string(),
        origin: "internal_execution".to_string(),
        execution_purpose: Some("translation".to_string()),
        session_deleted: false,
        created_at: Utc::now(),
    };
    record_birth_certificate_and_reconcile_sqlx(&pool, &drop_receipt)
        .await
        .expect("record drop");
    record_birth_certificate_and_reconcile_sqlx(&pool, &hide_receipt)
        .await
        .expect("record hide");

    let sessions = vec![
        test_session("sess-drop", "Probe session"),
        test_session("sess-hide", "Translation session"),
        test_session("sess-user", "User session"),
    ];
    import_conversation_sessions_advanced_sqlx(
        &pool,
        &stream,
        &sessions,
        None,
        Vec::new(),
        Vec::new(),
        None,
        None,
        1,
        None,
        crate::model::ConversationSyncMode::Incremental,
        false,
        None,
        &mut |_, _| {},
    )
    .await
    .expect("advanced import");

    let rows: Vec<(String, String, Option<String>, i64)> = sqlx::query_as(
        "SELECT external_id, execution_origin, execution_purpose, user_visible \
         FROM conversation_sessions ORDER BY external_id ASC",
    )
    .fetch_all(&pool)
    .await
    .expect("query sessions");
    assert_eq!(
        rows,
        vec![
            (
                "sess-hide".to_string(),
                "internal_agent".to_string(),
                Some("translation".to_string()),
                0,
            ),
            ("sess-user".to_string(), "user".to_string(), None, 1),
        ]
    );

    // Simple import path honours the same birth certificates.
    let extra_drop = ProbeSessionReceipt {
        native_session_id: "sess-simple-drop".to_string(),
        ..drop_receipt
    };
    record_birth_certificate_and_reconcile_sqlx(&pool, &extra_drop)
        .await
        .expect("record extra drop");
    import_conversation_sessions_sqlx(
        &pool,
        &stream,
        &[test_session("sess-simple-drop", "Simple probe")],
        false,
    )
    .await
    .expect("simple import");
    let count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM conversation_sessions WHERE external_id = 'sess-simple-drop'",
    )
    .fetch_one(&pool)
    .await
    .expect("count");
    assert_eq!(count, 0);
}

#[tokio::test]
async fn receipt_arriving_after_import_retroactively_deletes_or_hides_rows() {
    let pool = open_test_pool().await;
    let stream = test_stream("codebuddy");
    upsert_conversation_stream_sqlx(&pool, &stream)
        .await
        .expect("stream");
    import_conversation_sessions_sqlx(
        &pool,
        &stream,
        &[
            test_session("race-drop", "Race probe"),
            test_session("race-hide", "Race internal"),
        ],
        false,
    )
    .await
    .expect("initial import");

    record_birth_certificate_and_reconcile_sqlx(
        &pool,
        &ProbeSessionReceipt {
            driver: DriverKind::CodeBuddy,
            instance_id: ProviderInstanceId::parse("cb-work").expect("instance"),
            native_session_id: "race-drop".to_string(),
            origin: "model_verification".to_string(),
            execution_purpose: None,
            session_deleted: false,
            created_at: Utc::now(),
        },
    )
    .await
    .expect("reconcile drop");
    record_birth_certificate_and_reconcile_sqlx(
        &pool,
        &ProbeSessionReceipt {
            driver: DriverKind::CodeBuddy,
            instance_id: ProviderInstanceId::parse("cb-work").expect("instance"),
            native_session_id: "race-hide".to_string(),
            origin: "internal_execution".to_string(),
            execution_purpose: Some("external_inference".to_string()),
            session_deleted: false,
            created_at: Utc::now(),
        },
    )
    .await
    .expect("reconcile hide");

    let rows: Vec<(String, String, Option<String>, i64)> = sqlx::query_as(
        "SELECT external_id, execution_origin, execution_purpose, user_visible \
         FROM conversation_sessions ORDER BY external_id ASC",
    )
    .fetch_all(&pool)
    .await
    .expect("query sessions");
    assert_eq!(
        rows,
        vec![(
            "race-hide".to_string(),
            "internal_agent".to_string(),
            Some("external_inference".to_string()),
            0,
        )]
    );
}

#[tokio::test]
async fn sink_flush_persists_and_reconciles_async_birth_certificates() {
    let pool = open_test_pool().await;
    let stream = test_stream("antigravity");
    upsert_conversation_stream_sqlx(&pool, &stream)
        .await
        .expect("stream");
    import_conversation_sessions_sqlx(
        &pool,
        &stream,
        &[test_session("flush-drop", "Flush probe")],
        false,
    )
    .await
    .expect("import");

    let sink = MainDbSessionBirthSink::new(pool.clone());
    sink.on_probe_session(ProbeSessionReceipt {
        driver: DriverKind::Antigravity,
        instance_id: ProviderInstanceId::parse("agy-work").expect("instance"),
        native_session_id: "flush-drop".to_string(),
        origin: "active_probe".to_string(),
        execution_purpose: None,
        session_deleted: false,
        created_at: Utc::now(),
    });
    sink.flush().await;

    let session_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM conversation_sessions WHERE external_id = 'flush-drop'",
    )
    .fetch_one(&pool)
    .await
    .expect("session count");
    let cert_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM conversation_birth_certificates \
         WHERE adapter_id = 'antigravity' AND external_id = 'flush-drop'",
    )
    .fetch_one(&pool)
    .await
    .expect("cert count");
    assert_eq!(session_count, 0);
    assert_eq!(cert_count, 1);
}

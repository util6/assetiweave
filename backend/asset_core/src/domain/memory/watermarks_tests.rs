use super::*;

#[test]
fn test_watermarks_ledger_new_and_monotonic_advance() {
    let mut ledger = WatermarksLedger::new();
    assert_eq!(ledger.schema_version, 1);
    assert!(ledger.sessions.is_empty());

    let session_uuid = "a1b2c3d4-e5f6-7890-abcd-111122223333";
    ledger.set_watermark(session_uuid, 3, Some("my-repo".to_string()), true);

    let short_id = crate::backend::domain::conversation_id_fragment(session_uuid);
    assert_eq!(short_id, "11112222");

    assert_eq!(ledger.get_watermark(session_uuid), Some(3));
    assert_eq!(ledger.get_watermark("11112222"), Some(3));

    let record = ledger.get_record("11112222").unwrap();
    assert_eq!(record.turn, 3);
    assert_eq!(record.project_slug.as_deref(), Some("my-repo"));
    assert!(record.has_signal);

    // Monotonicity: advancing with a smaller turn must NOT regress
    ledger.set_watermark(session_uuid, 2, Some("my-repo".to_string()), false);
    assert_eq!(ledger.get_watermark(session_uuid), Some(3));
    assert!(ledger.get_record("11112222").unwrap().has_signal);

    // Advancing with a higher turn must update
    ledger.set_watermark(session_uuid, 5, Some("my-repo".to_string()), false);
    assert_eq!(ledger.get_watermark(session_uuid), Some(5));
    assert!(!ledger.get_record("11112222").unwrap().has_signal);
}

#[test]
fn test_watermarks_ledger_reset_project_and_all() {
    let mut ledger = WatermarksLedger::new();
    ledger.set_watermark(
        "00000000-0000-0000-0000-111111111111",
        2,
        Some("proj-a".to_string()),
        true,
    );
    ledger.set_watermark(
        "00000000-0000-0000-0000-222222222222",
        4,
        Some("proj-b".to_string()),
        true,
    );
    ledger.set_watermark(
        "00000000-0000-0000-0000-333333333333",
        1,
        Some("proj-a".to_string()),
        false,
    );

    assert_eq!(ledger.sessions.len(), 3);

    // Reset proj-a
    ledger.reset_project("proj-a");
    assert_eq!(ledger.sessions.len(), 1);
    assert_eq!(
        ledger.get_watermark("00000000-0000-0000-0000-111111111111"),
        None
    );
    assert_eq!(
        ledger.get_watermark("00000000-0000-0000-0000-333333333333"),
        None
    );
    assert_eq!(
        ledger.get_watermark("00000000-0000-0000-0000-222222222222"),
        Some(4)
    );

    // Reset all
    ledger.reset_all();
    assert!(ledger.sessions.is_empty());
}

#[test]
fn test_watermarks_ledger_serialization_roundtrip() {
    let mut ledger = WatermarksLedger::new();
    ledger.set_watermark(
        "00000000-0000-0000-0000-abcdef123456",
        10,
        Some("backend".to_string()),
        true,
    );

    let json_str = serde_json::to_string_pretty(&ledger).unwrap();
    let deserialized: WatermarksLedger = serde_json::from_str(&json_str).unwrap();

    assert_eq!(ledger, deserialized);
    assert_eq!(deserialized.get_watermark("abcdef12"), Some(10));
}

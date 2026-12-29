use super::*;

#[test]
fn test_watermarks_ledger_new_and_monotonic_advance() {
    let mut ledger = WatermarksLedger::new();
    assert_eq!(ledger.schema_version, 1);
    assert!(ledger.sessions.is_empty());

    let session_uuid = "a1b2c3d4-e5f6-7890-abcd-111122223333";
    ledger.set_watermark(session_uuid, 3, Some("my-repo".to_string()), true);

    let short_id = asset_core::contracts::id_fragment::conversation_id_fragment(session_uuid);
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
    assert!(deserialized
        .sessions
        .contains_key("00000000-0000-0000-0000-abcdef123456"));
}

#[test]
fn test_watermarks_ledger_persists_full_session_id_and_isolates_short_id_collisions() {
    let mut ledger = WatermarksLedger::new();
    let sess_a = format!("conversation-session-11112222{}", "a".repeat(56));
    let sess_b = format!("conversation-session-11112222{}", "b".repeat(56));
    let sess_unseen = format!("conversation-session-11112222{}", "c".repeat(56));

    assert_eq!(
        asset_core::contracts::id_fragment::conversation_id_fragment(&sess_a),
        "11112222"
    );
    assert_eq!(
        asset_core::contracts::id_fragment::conversation_id_fragment(&sess_b),
        "11112222"
    );

    ledger.set_watermark(&sess_a, 3, Some("proj-a".to_string()), true);
    ledger.set_watermark(&sess_b, 7, Some("proj-a".to_string()), false);
    // Updating sess_a from 3 -> 4 must NOT be blocked by sess_b's higher watermark 7
    ledger.set_watermark(&sess_a, 4, Some("proj-a".to_string()), true);

    assert_eq!(ledger.sessions.len(), 2);
    assert!(ledger.sessions.contains_key(&sess_a));
    assert!(ledger.sessions.contains_key(&sess_b));
    assert!(!ledger.sessions.contains_key("11112222"));

    assert_eq!(ledger.get_watermark(&sess_a), Some(4));
    assert_eq!(ledger.get_watermark(&sess_b), Some(7));
    assert_eq!(ledger.get_watermark(&sess_unseen), None);
    // Explicit 8-char short ID lookup remains compatible
    assert_eq!(ledger.get_watermark("11112222"), Some(7));

    let index = ledger.to_turn_index();
    assert_eq!(lookup_watermark_in_index(&index, &sess_a), Some(4));
    assert_eq!(lookup_watermark_in_index(&index, &sess_b), Some(7));
    assert_eq!(lookup_watermark_in_index(&index, &sess_unseen), None);
    assert_eq!(lookup_watermark_in_index(&index, "11112222"), Some(7));
}

#[test]
fn test_watermarks_ledger_legacy_short_key_compat_and_upgrade() {
    let legacy_json = r#"{
        "schema_version": 1,
        "updated_at": "2026-11-01T00:00:00Z",
        "sessions": {
            "11112222": {
                "turn": 5,
                "project_slug": "proj-a",
                "has_signal": true,
                "updated_at": "2026-11-01T00:00:00Z"
            },
            "deadbeef": {
                "turn": 6,
                "project_slug": "proj-other",
                "has_signal": true,
                "updated_at": "2026-11-01T00:00:00Z"
            }
        }
    }"#;

    let mut ledger: WatermarksLedger = serde_json::from_str(legacy_json).unwrap();
    let sess_a = format!("conversation-session-11112222{}", "a".repeat(56));
    let sess_b = format!("conversation-session-11112222{}", "b".repeat(56));
    let sess_other_proj = format!("conversation-session-deadbeef{}", "c".repeat(56));

    // Legacy 8-char short key must still be readable via full session_id
    assert_eq!(ledger.get_watermark(&sess_a), Some(5));
    let index = ledger.to_turn_index();
    assert_eq!(lookup_watermark_in_index(&index, &sess_a), Some(5));

    // Writing sess_a upgrades same-project legacy short key to full key monotonically
    ledger.set_watermark(&sess_a, 3, Some("proj-a".to_string()), false);
    assert!(!ledger.sessions.contains_key("11112222"));
    assert_eq!(ledger.get_watermark(&sess_a), Some(5));
    assert!(ledger.get_record(&sess_a).unwrap().has_signal);

    // Writing sess_b with same prefix creates an isolated entry
    ledger.set_watermark(&sess_b, 2, Some("proj-a".to_string()), true);
    assert_eq!(ledger.get_watermark(&sess_a), Some(5));
    assert_eq!(ledger.get_watermark(&sess_b), Some(2));

    // Writing a full ID for a DIFFERENT project does NOT steal another project's legacy short key
    ledger.set_watermark(&sess_other_proj, 2, Some("proj-new".to_string()), true);
    assert!(ledger.sessions.contains_key("deadbeef"));
    assert_eq!(ledger.get_watermark(&sess_other_proj), Some(2));
}

#[test]
fn test_watermarks_ledger_reset_session_preserves_colliding_sessions() {
    let mut ledger = WatermarksLedger::new();
    let sess_a = format!("conversation-session-aaaa1111{}", "a".repeat(56));
    let sess_b = format!("conversation-session-aaaa1111{}", "b".repeat(56));
    let sess_unique = format!("conversation-session-bbbb2222{}", "c".repeat(56));

    ledger.set_watermark(&sess_a, 3, Some("proj-a".to_string()), true);
    ledger.set_watermark(&sess_b, 5, Some("proj-a".to_string()), true);
    ledger.set_watermark(&sess_unique, 4, Some("proj-a".to_string()), true);

    // Ambiguous 8-char short ID must NOT delete colliding full sessions
    assert!(!ledger.reset_session("aaaa1111"));
    assert_eq!(ledger.get_watermark(&sess_a), Some(3));
    assert_eq!(ledger.get_watermark(&sess_b), Some(5));

    // Exact full ID deletes only sess_a
    assert!(ledger.reset_session(&sess_a));
    assert_eq!(ledger.get_watermark(&sess_a), None);
    assert_eq!(ledger.get_watermark(&sess_b), Some(5));

    // Unambiguous 8-char short ID removes unique full session
    assert!(ledger.reset_session("bbbb2222"));
    assert_eq!(ledger.get_watermark(&sess_unique), None);

    // Legacy short key is removed when its lone matching full key is reset
    ledger.sessions.insert(
        "cccc3333".to_string(),
        SessionWatermarkRecord {
            turn: 2,
            project_slug: Some("proj-a".to_string()),
            has_signal: true,
            updated_at: "2026-11-01T00:00:00Z".to_string(),
        },
    );
    let sess_legacy = format!("conversation-session-cccc3333{}", "d".repeat(56));
    assert!(ledger.reset_session(&sess_legacy));
    assert!(!ledger.sessions.contains_key("cccc3333"));
    assert!(!ledger.reset_session("nonexistent"));
}

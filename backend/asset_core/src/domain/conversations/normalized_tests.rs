use super::{normalize_prompt_kind, normalize_prompt_tag, NormalizedConversationTurn};

fn parse_turn(payload: &str) -> NormalizedConversationTurn {
    serde_json::from_str(payload).expect("turn payload should deserialize")
}

#[test]
fn accepts_legacy_user_text_key() {
    let turn = parse_turn(r#"{"turn_index":0,"user_text":"legacy prompt","parts":[]}"#);
    assert_eq!(turn.prompt, "legacy prompt");
}

#[test]
fn accepts_prompt_key() {
    let turn = parse_turn(r#"{"turn_index":0,"prompt":"canonical prompt","parts":[]}"#);
    assert_eq!(turn.prompt, "canonical prompt");
}

#[test]
fn normalizes_prompt_kind_to_only_system() {
    assert_eq!(
        normalize_prompt_kind(Some("SYSTEM")),
        Some("system".to_string())
    );
    assert_eq!(
        normalize_prompt_kind(Some(" system ")),
        Some("system".to_string())
    );
    assert_eq!(normalize_prompt_kind(Some("user")), None);
    assert_eq!(normalize_prompt_kind(Some("")), None);
    assert_eq!(normalize_prompt_kind(None), None);
}

#[test]
fn normalizes_prompt_tag_by_stripping_brackets_and_capping_length() {
    assert_eq!(
        normalize_prompt_tag(Some("  <task-notification> ")),
        Some("task-notification".to_string())
    );
    assert_eq!(normalize_prompt_tag(Some("<>")), None);
    let long = format!("<{}>", "x".repeat(100));
    let normalized = normalize_prompt_tag(Some(&long)).expect("tag should normalize");
    assert_eq!(normalized.len(), 64);
}

#[test]
fn deserialize_normalizes_prompt_kind_and_drops_unknown_values() {
    let system = parse_turn(
        r#"{"turn_index":0,"prompt":"x","parts":[],"prompt_kind":"SYSTEM","prompt_tag":"<task-notification>"}"#,
    );
    assert_eq!(system.prompt_kind.as_deref(), Some("system"));
    assert_eq!(system.prompt_tag.as_deref(), Some("task-notification"));

    let unknown = parse_turn(
        r#"{"turn_index":0,"prompt":"x","parts":[],"prompt_kind":"human","prompt_tag":""}"#,
    );
    assert_eq!(unknown.prompt_kind, None);
    assert_eq!(unknown.prompt_tag, None);
}

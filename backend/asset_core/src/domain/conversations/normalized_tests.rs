use super::NormalizedConversationTurn;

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

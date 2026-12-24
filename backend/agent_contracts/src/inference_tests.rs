use super::*;
use crate::ids::{DriverKind, ProviderInstanceId};

#[test]
fn wire_api_roundtrips_and_parses_aliases() {
    assert_eq!(
        InferenceWireApi::default(),
        InferenceWireApi::OpenAiChatCompletions
    );
    assert_eq!(
        InferenceWireApi::OpenAiChatCompletions.as_str(),
        "openai_chat"
    );
    assert_eq!(
        InferenceWireApi::OpenAiResponses.as_str(),
        "openai_responses"
    );
    assert_eq!(
        InferenceWireApi::parse("openai_chat"),
        Some(InferenceWireApi::OpenAiChatCompletions)
    );
    assert_eq!(
        InferenceWireApi::parse("chat_completions"),
        Some(InferenceWireApi::OpenAiChatCompletions)
    );
    assert_eq!(
        InferenceWireApi::parse("responses"),
        Some(InferenceWireApi::OpenAiResponses)
    );
    assert_eq!(InferenceWireApi::parse("anthropic_messages"), None);

    let encoded = serde_json::to_value(InferenceWireApi::OpenAiResponses).expect("serialize");
    assert_eq!(encoded, serde_json::json!("openai_responses"));
    let decoded: InferenceWireApi = serde_json::from_value(encoded).expect("deserialize");
    assert_eq!(decoded, InferenceWireApi::OpenAiResponses);
}

#[test]
fn messages_and_tool_parts_roundtrip_json() {
    let msgs = vec![
        InferenceMessage::system_text("Be concise."),
        InferenceMessage::user_text("Ping"),
        InferenceMessage {
            role: InferenceRole::Assistant,
            content: vec![InferenceContentPart::ToolCall(InferenceToolCall {
                id: "call_1".to_string(),
                name: "lookup".to_string(),
                arguments_json: "{\"q\":\"hi\"}".to_string(),
            })],
        },
        InferenceMessage {
            role: InferenceRole::Tool,
            content: vec![InferenceContentPart::ToolResult {
                tool_call_id: "call_1".to_string(),
                content: "world".to_string(),
                is_error: false,
            }],
        },
    ];
    let json = serde_json::to_value(&msgs).expect("serialize");
    let decoded: Vec<InferenceMessage> = serde_json::from_value(json).expect("deserialize");
    assert_eq!(decoded, msgs);
}

#[test]
fn inference_request_debug_redacts_prompt_content() {
    let cfg = ProviderInstanceConfig::new(
        ProviderInstanceId::parse("openai-main").expect("valid id"),
        DriverKind::DirectHttp,
    );
    let req = InferenceRequest {
        instance_config: cfg,
        model: "gpt-4o-mini".to_string(),
        system_instruction: Some("super secret system".to_string()),
        messages: vec![InferenceMessage::user_text("super secret user")],
        tools: Vec::new(),
        response_format: Some(InferenceResponseFormat::JsonObject),
        max_output_tokens: Some(128),
        temperature: Some(0.0),
        timeout_ms: 10_000,
        cancellation: ExecutionCancellation::new(),
    };
    let debug = format!("{req:?}");
    assert!(!debug.contains("super secret"));
    assert!(debug.contains("gpt-4o-mini"));
    assert!(debug.contains("message_count: 1"));
}

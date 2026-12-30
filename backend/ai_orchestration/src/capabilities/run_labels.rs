use agent_contracts::{InferenceStopReason, StructuredOutputMode};

pub(crate) fn structured_output_mode_str(mode: StructuredOutputMode) -> &'static str {
    match mode {
        StructuredOutputMode::PlainText => "plain_text",
        StructuredOutputMode::PromptJsonFallback => "prompt_json_fallback",
        StructuredOutputMode::NativeJsonObject => "native_json_object",
        StructuredOutputMode::NativeJsonSchema => "native_json_schema",
    }
}

pub(crate) fn stop_reason_str(reason: InferenceStopReason) -> &'static str {
    match reason {
        InferenceStopReason::Stop => "stop",
        InferenceStopReason::Length => "length",
        InferenceStopReason::ToolCalls => "tool_calls",
        InferenceStopReason::ContentFilter => "content_filter",
        InferenceStopReason::Other => "other",
    }
}

//! OpenAI Responses dialect (`POST {base_url}/responses`).
//!
//! Supports `instructions`, multi-turn `input` items (including function calls and outputs for
//! the future mini-agent loop), `text.format`, SSE streaming, non-SSE JSON fallback, and
//! cooperative [`ExecutionCancellation`].

use std::time::Instant;

use agent_contracts::{
    InferenceContentPart, InferenceEvent, InferenceEventStream, InferenceMessage, InferenceRequest,
    InferenceResponse, InferenceResponseFormat, InferenceRole, InferenceStopReason,
    InferenceToolCall, ProviderError, TurnUsage, TurnUsageStatus,
};
use futures::StreamExt;
use serde_json::{json, Value};

use super::{
    config::DirectHttpConfig,
    http_errors::{map_http_status_error, map_reqwest_error},
};

/// Builds the JSON request body for `/responses`.
pub fn build_responses_body(request: &InferenceRequest, stream: bool) -> Value {
    let mut input: Vec<Value> = Vec::new();
    for msg in &request.input.messages {
        input.extend(encode_input_items(msg));
    }

    let mut body = json!({
        "model": request.model,
        "input": input,
        "stream": stream,
    });
    let map = body.as_object_mut().expect("json object");
    if let Some(system) = request
        .input
        .system_instruction
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        map.insert("instructions".to_string(), json!(system));
    }
    if let Some(max_tokens) = request.input.max_output_tokens {
        map.insert("max_output_tokens".to_string(), json!(max_tokens));
    }
    if let Some(temp) = request.input.temperature {
        map.insert("temperature".to_string(), json!(temp));
    }
    if !request.input.tools.is_empty() {
        let tools: Vec<Value> = request
            .input
            .tools
            .iter()
            .map(|tool| {
                let mut item = json!({
                    "type": "function",
                    "name": tool.name,
                    "parameters": tool.parameters_schema,
                });
                if let Some(desc) = tool.description.as_deref() {
                    item["description"] = json!(desc);
                }
                item
            })
            .collect();
        map.insert("tools".to_string(), Value::Array(tools));
    }
    if let Some(format) = request.input.response_format.as_ref() {
        let fmt = match format {
            InferenceResponseFormat::Text => json!({ "type": "text" }),
            InferenceResponseFormat::JsonObject => json!({ "type": "json_object" }),
            InferenceResponseFormat::JsonSchema {
                name,
                schema,
                strict,
            } => json!({
                "type": "json_schema",
                "name": name,
                "schema": schema,
                "strict": strict,
            }),
        };
        map.insert("text".to_string(), json!({ "format": fmt }));
    }
    body
}

fn encode_input_items(msg: &InferenceMessage) -> Vec<Value> {
    let mut items = Vec::new();
    match msg.role {
        InferenceRole::System | InferenceRole::User | InferenceRole::Assistant => {
            let role = match msg.role {
                InferenceRole::System => "system",
                InferenceRole::User => "user",
                InferenceRole::Assistant => "assistant",
                InferenceRole::Tool => unreachable!(),
            };
            let mut text = String::new();
            for part in &msg.content {
                match part {
                    InferenceContentPart::Text { text: t } => text.push_str(t),
                    InferenceContentPart::ToolCall(tc) => {
                        if !text.is_empty() {
                            items.push(
                                json!({ "role": role, "content": std::mem::take(&mut text) }),
                            );
                        }
                        items.push(json!({
                            "type": "function_call",
                            "call_id": tc.id,
                            "name": tc.name,
                            "arguments": tc.arguments_json,
                        }));
                    }
                    InferenceContentPart::ToolResult { .. } => {}
                }
            }
            if !text.is_empty() {
                items.push(json!({ "role": role, "content": text }));
            }
        }
        InferenceRole::Tool => {
            for part in &msg.content {
                if let InferenceContentPart::ToolResult {
                    tool_call_id,
                    content,
                    ..
                } = part
                {
                    items.push(json!({
                        "type": "function_call_output",
                        "call_id": tool_call_id,
                        "output": content,
                    }));
                }
            }
        }
    }
    items
}

fn parse_usage(value: &Value, model: Option<&str>) -> Option<TurnUsage> {
    let obj = value.as_object()?;
    let input_tokens = obj.get("input_tokens").and_then(Value::as_u64).unwrap_or(0);
    let output_tokens = obj
        .get("output_tokens")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let cached_input_tokens = obj
        .get("input_tokens_details")
        .and_then(|d| d.get("cached_tokens"))
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let reasoning_tokens = obj
        .get("output_tokens_details")
        .and_then(|d| d.get("reasoning_tokens"))
        .and_then(Value::as_u64)
        .unwrap_or(0);
    Some(TurnUsage {
        input_tokens,
        cached_input_tokens,
        cache_creation_tokens: 0,
        reasoning_tokens,
        output_tokens,
        cost_usd: None,
        currency: None,
        usage_status: TurnUsageStatus::Complete,
        has_subagents: false,
        models: model.map(|m| vec![m.to_string()]).unwrap_or_default(),
    })
}

fn parse_non_stream_response(value: &Value, elapsed_ms: u64) -> InferenceResponse {
    let model = value
        .get("model")
        .and_then(Value::as_str)
        .map(str::to_string);
    let mut text = value
        .get("output_text")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let mut tool_calls = Vec::new();
    if let Some(output) = value.get("output").and_then(Value::as_array) {
        for item in output {
            match item.get("type").and_then(Value::as_str) {
                Some("message") if text.is_empty() => {
                    if let Some(parts) = item.get("content").and_then(Value::as_array) {
                        for part in parts {
                            if let Some(t) = part.get("text").and_then(Value::as_str) {
                                text.push_str(t);
                            }
                        }
                    }
                }
                Some("function_call") => {
                    tool_calls.push(InferenceToolCall {
                        id: item
                            .get("call_id")
                            .or_else(|| item.get("id"))
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_string(),
                        name: item
                            .get("name")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_string(),
                        arguments_json: item
                            .get("arguments")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_string(),
                    });
                }
                _ => {}
            }
        }
    }
    let stop_reason = if !tool_calls.is_empty() {
        InferenceStopReason::ToolCalls
    } else if value.get("status").and_then(Value::as_str) == Some("incomplete") {
        InferenceStopReason::Length
    } else {
        InferenceStopReason::Stop
    };
    let usage = value
        .get("usage")
        .and_then(|u| parse_usage(u, model.as_deref()));

    InferenceResponse {
        text,
        reasoning: None,
        tool_calls,
        stop_reason,
        usage,
        model,
        elapsed_ms,
    }
}

/// Executes a streaming `/responses` call and returns an [`InferenceEventStream`].
pub async fn run_responses_stream(
    client: &reqwest::Client,
    config: &DirectHttpConfig,
    request: InferenceRequest,
) -> Result<InferenceEventStream, ProviderError> {
    let started = Instant::now();
    let url = config.endpoint("/responses");
    let timeout = std::time::Duration::from_millis(config.effective_timeout_ms(request.timeout_ms));
    let mut builder = client
        .post(&url)
        .timeout(timeout)
        .json(&build_responses_body(&request, true));
    if let Some(key) = config.api_key.as_deref() {
        builder = builder.bearer_auth(key);
    }

    let response = tokio::select! {
        _ = request.cancellation.cancelled() => {
            return Err(ProviderError::Cancelled {
                message: "Direct HTTP inference cancelled".to_string(),
            });
        }
        res = builder.send() => res.map_err(|e| map_reqwest_error("responses", e))?,
    };

    let status = response.status();
    let headers = response.headers().clone();
    if !status.is_success() {
        let body = response.text().await.unwrap_or_default();
        return Err(map_http_status_error("responses", status, &headers, &body));
    }

    let is_sse = headers
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|ct| ct.to_ascii_lowercase().contains("text/event-stream"));

    if !is_sse {
        let body = response
            .text()
            .await
            .map_err(|e| map_reqwest_error("responses", e))?;
        let parsed: Value = serde_json::from_str(&body).map_err(|e| ProviderError::Protocol {
            operation: "responses".to_string(),
            message: format!("invalid JSON response: {e}"),
            retryable: false,
        })?;
        let resp = parse_non_stream_response(&parsed, started.elapsed().as_millis() as u64);
        return Ok(Box::pin(futures::stream::once(async move {
            Ok(InferenceEvent::Completed(resp))
        })));
    }

    let cancel = request.cancellation.clone();
    let byte_stream = response.bytes_stream();
    let fallback_model = Some(request.model.clone());
    Ok(Box::pin(async_stream_responses(
        byte_stream,
        cancel,
        started,
        fallback_model,
    )))
}

fn async_stream_responses<S, B>(
    mut byte_stream: S,
    cancel: agent_contracts::ExecutionCancellation,
    started: Instant,
    fallback_model: Option<String>,
) -> impl futures::Stream<Item = Result<InferenceEvent, ProviderError>> + Send
where
    B: AsRef<[u8]> + Send + 'static,
    S: futures::Stream<Item = Result<B, reqwest::Error>> + Send + Unpin + 'static,
{
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
    tokio::spawn(async move {
        let mut buffer = String::new();
        let mut text_acc = String::new();
        let mut reasoning_acc = String::new();
        let mut tool_calls = Vec::new();
        let mut usage: Option<TurnUsage> = None;
        let mut model = fallback_model;
        let mut stop_reason = InferenceStopReason::Stop;

        loop {
            let chunk = tokio::select! {
                _ = cancel.cancelled() => {
                    let _ = tx.send(Err(ProviderError::Cancelled {
                        message: "Direct HTTP inference cancelled".to_string(),
                    }));
                    return;
                }
                next = byte_stream.next() => next,
            };
            let Some(chunk) = chunk else {
                break;
            };
            let bytes = match chunk {
                Ok(b) => b,
                Err(error) => {
                    let _ = tx.send(Err(map_reqwest_error("responses", error)));
                    return;
                }
            };
            buffer.push_str(&String::from_utf8_lossy(bytes.as_ref()));
            while let Some(pos) = buffer.find('\n') {
                let raw_line = buffer[..pos].trim_end_matches('\r').to_string();
                buffer.drain(..=pos);
                let Some(data) = raw_line.strip_prefix("data:").map(str::trim) else {
                    continue;
                };
                if data.is_empty() || data == "[DONE]" {
                    continue;
                }
                let Ok(val) = serde_json::from_str::<Value>(data) else {
                    continue;
                };
                let kind = val.get("type").and_then(Value::as_str).unwrap_or_default();
                match kind {
                    "response.output_text.delta" => {
                        if let Some(delta) = val
                            .get("delta")
                            .and_then(Value::as_str)
                            .filter(|s| !s.is_empty())
                        {
                            text_acc.push_str(delta);
                            let _ = tx.send(Ok(InferenceEvent::TextDelta {
                                text: delta.to_string(),
                            }));
                        }
                    }
                    "response.reasoning_summary_text.delta" => {
                        if let Some(delta) = val
                            .get("delta")
                            .and_then(Value::as_str)
                            .filter(|s| !s.is_empty())
                        {
                            reasoning_acc.push_str(delta);
                            let _ = tx.send(Ok(InferenceEvent::ReasoningDelta {
                                text: delta.to_string(),
                            }));
                        }
                    }
                    "response.output_item.done" => {
                        if let Some(item) = val.get("item") {
                            if item.get("type").and_then(Value::as_str) == Some("function_call") {
                                tool_calls.push(InferenceToolCall {
                                    id: item
                                        .get("call_id")
                                        .or_else(|| item.get("id"))
                                        .and_then(Value::as_str)
                                        .unwrap_or_default()
                                        .to_string(),
                                    name: item
                                        .get("name")
                                        .and_then(Value::as_str)
                                        .unwrap_or_default()
                                        .to_string(),
                                    arguments_json: item
                                        .get("arguments")
                                        .and_then(Value::as_str)
                                        .unwrap_or_default()
                                        .to_string(),
                                });
                            }
                        }
                    }
                    "response.completed" => {
                        if let Some(resp_obj) = val.get("response") {
                            let parsed = parse_non_stream_response(
                                resp_obj,
                                started.elapsed().as_millis() as u64,
                            );
                            if text_acc.is_empty() {
                                text_acc = parsed.text;
                            }
                            if tool_calls.is_empty() {
                                tool_calls = parsed.tool_calls;
                            }
                            if parsed.usage.is_some() {
                                usage = parsed.usage;
                            }
                            if parsed.model.is_some() {
                                model = parsed.model;
                            }
                            stop_reason = parsed.stop_reason;
                        }
                        let _ = tx.send(Ok(InferenceEvent::Completed(InferenceResponse {
                            text: text_acc,
                            reasoning: (!reasoning_acc.is_empty()).then_some(reasoning_acc),
                            tool_calls,
                            stop_reason,
                            usage,
                            model,
                            elapsed_ms: started.elapsed().as_millis() as u64,
                        })));
                        return;
                    }
                    "response.failed" | "error" => {
                        let message = val
                            .get("response")
                            .and_then(|r| r.get("error"))
                            .or_else(|| val.get("error"))
                            .and_then(|e| e.get("message"))
                            .and_then(Value::as_str)
                            .unwrap_or("Responses stream failed")
                            .to_string();
                        let _ = tx.send(Err(ProviderError::Protocol {
                            operation: "responses".to_string(),
                            message,
                            retryable: false,
                        }));
                        return;
                    }
                    _ => {}
                }
            }
        }

        let _ = tx.send(Ok(InferenceEvent::Completed(InferenceResponse {
            text: text_acc,
            reasoning: (!reasoning_acc.is_empty()).then_some(reasoning_acc),
            tool_calls,
            stop_reason,
            usage,
            model,
            elapsed_ms: started.elapsed().as_millis() as u64,
        })));
    });

    futures::stream::unfold(rx, |mut rx| async move {
        rx.recv().await.map(|item| (item, rx))
    })
}

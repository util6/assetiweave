//! OpenAI Chat Completions dialect (`POST {base_url}/chat/completions`).
//!
//! Supports multi-turn messages (including tool calls/results for the future mini-agent loop),
//! structured `response_format`, SSE streaming with `stream_options.include_usage`, non-SSE JSON
//! fallback, and cooperative [`ExecutionCancellation`].

use std::{collections::BTreeMap, time::Instant};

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

/// Builds the JSON request body for `/chat/completions`.
pub fn build_chat_body(request: &InferenceRequest, stream: bool) -> Value {
    let mut messages: Vec<Value> = Vec::with_capacity(request.input.messages.len() + 1);
    if let Some(system) = request
        .input
        .system_instruction
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        messages.push(json!({ "role": "system", "content": system }));
    }
    for msg in &request.input.messages {
        messages.extend(encode_message(msg));
    }

    let mut body = json!({
        "model": request.model,
        "messages": messages,
        "stream": stream,
    });
    let map = body.as_object_mut().expect("json object");
    if stream {
        map.insert(
            "stream_options".to_string(),
            json!({ "include_usage": true }),
        );
    }
    if let Some(max_tokens) = request.input.max_output_tokens {
        map.insert("max_tokens".to_string(), json!(max_tokens));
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
                let mut function = json!({
                    "name": tool.name,
                    "parameters": tool.parameters_schema,
                });
                if let Some(desc) = tool.description.as_deref() {
                    function["description"] = json!(desc);
                }
                json!({ "type": "function", "function": function })
            })
            .collect();
        map.insert("tools".to_string(), Value::Array(tools));
    }
    if let Some(format) = request.input.response_format.as_ref() {
        let encoded = match format {
            InferenceResponseFormat::Text => json!({ "type": "text" }),
            InferenceResponseFormat::JsonObject => json!({ "type": "json_object" }),
            InferenceResponseFormat::JsonSchema {
                name,
                schema,
                strict,
            } => json!({
                "type": "json_schema",
                "json_schema": {
                    "name": name,
                    "schema": schema,
                    "strict": strict,
                }
            }),
        };
        map.insert("response_format".to_string(), encoded);
    }
    body
}

fn encode_message(msg: &InferenceMessage) -> Vec<Value> {
    match msg.role {
        InferenceRole::System => {
            let text = collect_text(&msg.content);
            if text.is_empty() {
                Vec::new()
            } else {
                vec![json!({ "role": "system", "content": text })]
            }
        }
        InferenceRole::User => {
            vec![json!({ "role": "user", "content": collect_text(&msg.content) })]
        }
        InferenceRole::Assistant => {
            let text = collect_text(&msg.content);
            let tool_calls: Vec<Value> = msg
                .content
                .iter()
                .filter_map(|part| match part {
                    InferenceContentPart::ToolCall(tc) => Some(json!({
                        "id": tc.id,
                        "type": "function",
                        "function": {
                            "name": tc.name,
                            "arguments": tc.arguments_json,
                        }
                    })),
                    _ => None,
                })
                .collect();
            let mut obj = json!({ "role": "assistant" });
            if !text.is_empty() {
                obj["content"] = json!(text);
            } else if tool_calls.is_empty() {
                obj["content"] = json!("");
            } else {
                obj["content"] = Value::Null;
            }
            if !tool_calls.is_empty() {
                obj["tool_calls"] = Value::Array(tool_calls);
            }
            vec![obj]
        }
        InferenceRole::Tool => msg
            .content
            .iter()
            .filter_map(|part| match part {
                InferenceContentPart::ToolResult {
                    tool_call_id,
                    content,
                    ..
                } => Some(json!({
                    "role": "tool",
                    "tool_call_id": tool_call_id,
                    "content": content,
                })),
                _ => None,
            })
            .collect(),
    }
}

fn collect_text(parts: &[InferenceContentPart]) -> String {
    let mut out = String::new();
    for part in parts {
        if let InferenceContentPart::Text { text } = part {
            out.push_str(text);
        }
    }
    out
}

fn parse_usage(value: &Value, model: Option<&str>) -> Option<TurnUsage> {
    let obj = value.as_object()?;
    let input_tokens = obj
        .get("prompt_tokens")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let output_tokens = obj
        .get("completion_tokens")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let cached_input_tokens = obj
        .get("prompt_tokens_details")
        .and_then(|d| d.get("cached_tokens"))
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let reasoning_tokens = obj
        .get("completion_tokens_details")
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

fn parse_stop_reason(raw: Option<&str>) -> InferenceStopReason {
    match raw {
        Some("stop") | None => InferenceStopReason::Stop,
        Some("length") => InferenceStopReason::Length,
        Some("tool_calls") | Some("function_call") => InferenceStopReason::ToolCalls,
        Some("content_filter") => InferenceStopReason::ContentFilter,
        Some(_) => InferenceStopReason::Other,
    }
}

fn parse_non_stream_response(
    value: &Value,
    elapsed_ms: u64,
) -> Result<InferenceResponse, ProviderError> {
    let model = value
        .get("model")
        .and_then(Value::as_str)
        .map(str::to_string);
    let choice = value
        .get("choices")
        .and_then(Value::as_array)
        .and_then(|arr| arr.first())
        .ok_or_else(|| ProviderError::Protocol {
            operation: "chat_completions".to_string(),
            message: "response missing choices[0]".to_string(),
            retryable: false,
        })?;
    let message = choice.get("message").unwrap_or(&Value::Null);
    let text = message
        .get("content")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let reasoning = message
        .get("reasoning_content")
        .or_else(|| message.get("reasoning"))
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let tool_calls = message
        .get("tool_calls")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|tc| {
                    let func = tc.get("function")?;
                    Some(InferenceToolCall {
                        id: tc
                            .get("id")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_string(),
                        name: func
                            .get("name")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_string(),
                        arguments_json: func
                            .get("arguments")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_string(),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    let stop_reason = parse_stop_reason(choice.get("finish_reason").and_then(Value::as_str));
    let usage = value
        .get("usage")
        .and_then(|u| parse_usage(u, model.as_deref()));

    Ok(InferenceResponse {
        text,
        reasoning,
        tool_calls,
        stop_reason,
        usage,
        model,
        elapsed_ms,
    })
}

/// Executes a streaming `/chat/completions` call and returns an [`InferenceEventStream`].
pub async fn run_chat_stream(
    client: &reqwest::Client,
    config: &DirectHttpConfig,
    request: InferenceRequest,
) -> Result<InferenceEventStream, ProviderError> {
    let started = Instant::now();
    let url = config.endpoint("/chat/completions");
    let timeout = std::time::Duration::from_millis(config.effective_timeout_ms(request.timeout_ms));
    let mut builder = client
        .post(&url)
        .timeout(timeout)
        .json(&build_chat_body(&request, true));
    if let Some(key) = config.api_key.as_deref() {
        builder = builder.bearer_auth(key);
    }

    let response = tokio::select! {
        _ = request.cancellation.cancelled() => {
            return Err(ProviderError::Cancelled {
                message: "Direct HTTP inference cancelled".to_string(),
            });
        }
        res = builder.send() => res.map_err(|e| map_reqwest_error("chat_completions", e))?,
    };

    let status = response.status();
    let headers = response.headers().clone();
    if !status.is_success() {
        let body = response.text().await.unwrap_or_default();
        return Err(map_http_status_error(
            "chat_completions",
            status,
            &headers,
            &body,
        ));
    }

    let is_sse = headers
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|ct| ct.to_ascii_lowercase().contains("text/event-stream"));

    if !is_sse {
        let body = response
            .text()
            .await
            .map_err(|e| map_reqwest_error("chat_completions", e))?;
        let parsed: Value = serde_json::from_str(&body).map_err(|e| ProviderError::Protocol {
            operation: "chat_completions".to_string(),
            message: format!("invalid JSON response: {e}"),
            retryable: false,
        })?;
        let resp = parse_non_stream_response(&parsed, started.elapsed().as_millis() as u64)?;
        return Ok(Box::pin(futures::stream::once(async move {
            Ok(InferenceEvent::Completed(resp))
        })));
    }

    let cancel = request.cancellation.clone();
    let byte_stream = response.bytes_stream();
    let fallback_model = Some(request.model.clone());
    let stream = async_stream_chat(byte_stream, cancel, started, fallback_model);
    Ok(Box::pin(stream))
}

fn async_stream_chat<S, B>(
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
        let mut tool_calls: BTreeMap<usize, InferenceToolCall> = BTreeMap::new();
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
                    let _ = tx.send(Err(map_reqwest_error("chat_completions", error)));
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
                if data.is_empty() {
                    continue;
                }
                if data == "[DONE]" {
                    let completed = InferenceResponse {
                        text: text_acc,
                        reasoning: (!reasoning_acc.is_empty()).then_some(reasoning_acc),
                        tool_calls: tool_calls.into_values().collect(),
                        stop_reason,
                        usage,
                        model,
                        elapsed_ms: started.elapsed().as_millis() as u64,
                    };
                    let _ = tx.send(Ok(InferenceEvent::Completed(completed)));
                    return;
                }
                let Ok(val) = serde_json::from_str::<Value>(data) else {
                    continue;
                };
                if let Some(m) = val.get("model").and_then(Value::as_str) {
                    model = Some(m.to_string());
                }
                if let Some(u) = val
                    .get("usage")
                    .and_then(|u| parse_usage(u, model.as_deref()))
                {
                    usage = Some(u);
                }
                let Some(choice) = val
                    .get("choices")
                    .and_then(Value::as_array)
                    .and_then(|a| a.first())
                else {
                    continue;
                };
                if let Some(reason) = choice.get("finish_reason").and_then(Value::as_str) {
                    stop_reason = parse_stop_reason(Some(reason));
                }
                let Some(delta) = choice.get("delta") else {
                    continue;
                };
                if let Some(piece) = delta
                    .get("reasoning_content")
                    .or_else(|| delta.get("reasoning"))
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                {
                    reasoning_acc.push_str(piece);
                    let _ = tx.send(Ok(InferenceEvent::ReasoningDelta {
                        text: piece.to_string(),
                    }));
                }
                if let Some(piece) = delta
                    .get("content")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                {
                    text_acc.push_str(piece);
                    let _ = tx.send(Ok(InferenceEvent::TextDelta {
                        text: piece.to_string(),
                    }));
                }
                if let Some(calls) = delta.get("tool_calls").and_then(Value::as_array) {
                    for call in calls {
                        let idx = call.get("index").and_then(Value::as_u64).unwrap_or(0) as usize;
                        let entry = tool_calls.entry(idx).or_insert_with(|| InferenceToolCall {
                            id: String::new(),
                            name: String::new(),
                            arguments_json: String::new(),
                        });
                        if let Some(id) = call.get("id").and_then(Value::as_str) {
                            entry.id = id.to_string();
                        }
                        if let Some(func) = call.get("function") {
                            if let Some(name) = func.get("name").and_then(Value::as_str) {
                                entry.name.push_str(name);
                            }
                            if let Some(args) = func.get("arguments").and_then(Value::as_str) {
                                entry.arguments_json.push_str(args);
                            }
                        }
                    }
                }
            }
        }

        let completed = InferenceResponse {
            text: text_acc,
            reasoning: (!reasoning_acc.is_empty()).then_some(reasoning_acc),
            tool_calls: tool_calls.into_values().collect(),
            stop_reason,
            usage,
            model,
            elapsed_ms: started.elapsed().as_millis() as u64,
        };
        let _ = tx.send(Ok(InferenceEvent::Completed(completed)));
    });

    futures::stream::unfold(rx, |mut rx| async move {
        rx.recv().await.map(|item| (item, rx))
    })
}

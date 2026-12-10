//! Deterministic ACP replay fixtures.
//!
//! Recorded JSON-RPC frame sequences are replayed at the same line boundary the real child
//! process uses. Tests never touch the network and can exercise streaming, approvals, early
//! cancellation, and crash settlement deterministically.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use futures::channel::mpsc;
use futures::StreamExt;
use serde_json::{json, Value};
use tokio::sync::{oneshot, watch};

use super::transport::{AcpLines, LineSink, LineStream};

/// One scripted agent action during a prompt turn.
#[derive(Clone, Debug)]
pub struct ReplayPhase {
    frame: Value,
    expects_response: bool,
    delay: Option<std::time::Duration>,
}

impl ReplayPhase {
    /// A notification frame (no response expected).
    pub fn notify(frame: Value) -> Self {
        Self {
            frame,
            expects_response: false,
            delay: None,
        }
    }

    /// A request frame; the harness assigns `id` and waits for the client response.
    pub fn request(frame: Value) -> Self {
        Self {
            frame,
            expects_response: true,
            delay: None,
        }
    }

    /// Pauses before the phase, used to exercise cancellation.
    pub fn delay(duration: std::time::Duration) -> Self {
        Self {
            frame: Value::Null,
            expects_response: false,
            delay: Some(duration),
        }
    }
}

/// Scripted ACP agent behavior.
#[derive(Clone, Debug)]
pub struct ReplayScript {
    /// Session ID returned by `session/new`.
    pub session_id: String,
    /// Phases executed for each prompt.
    pub prompt_phases: Vec<ReplayPhase>,
    /// Prompt stop reason (`end_turn`, `cancelled`, ...).
    pub stop_reason: String,
    /// If true, the transport closes instead of sending a prompt response.
    pub crash_on_prompt: bool,
    /// If set, the prompt is answered with a JSON-RPC error carrying this message.
    pub prompt_error: Option<String>,
    /// `session/new` `configOptions` payload (recorded ACP session config options).
    pub config_options: Vec<Value>,
    /// Overrides the `agentCapabilities` object returned by `initialize`.
    ///
    /// `None` keeps the historical fully-capable fixture. Tests that must prove a negative
    /// capability verdict (an agent that does **not** declare `sessionCapabilities.delete`)
    /// set this explicitly.
    pub agent_capabilities: Option<Value>,
    /// `agentInfo` returned by `initialize` (`{ name, version }`).
    pub agent_info: Option<Value>,
    /// `authMethods` returned by `initialize`.
    pub auth_methods: Option<Vec<Value>>,
    /// JSON-RPC error code the **first** `session/new` fails with, before succeeding.
    ///
    /// Models an agent that is still warming up on cold start and answers `-32603` once.
    pub new_session_error_once: Option<i64>,
}

impl Default for ReplayScript {
    fn default() -> Self {
        Self {
            session_id: "replay-session".to_string(),
            prompt_phases: Vec::new(),
            stop_reason: "end_turn".to_string(),
            crash_on_prompt: false,
            prompt_error: None,
            config_options: Vec::new(),
            agent_capabilities: None,
            agent_info: None,
            auth_methods: None,
            new_session_error_once: None,
        }
    }
}

/// Handle to inspect what the client sent to the scripted agent.
#[derive(Clone, Default)]
pub struct ReplayHandle {
    sent: Arc<Mutex<Vec<Value>>>,
}

impl ReplayHandle {
    /// Returns all client->agent frames observed so far.
    pub fn sent_frames(&self) -> Vec<Value> {
        self.sent
            .lock()
            .map(|frames| frames.clone())
            .unwrap_or_default()
    }

    /// Returns true when a `session/cancel` notification was observed.
    pub fn saw_cancel(&self) -> bool {
        self.sent_frames()
            .iter()
            .any(|frame| frame.get("method").and_then(Value::as_str) == Some("session/cancel"))
    }
}

/// Creates a replay transport plus an inspection handle.
pub fn replay_transport(script: ReplayScript) -> (AcpLines, ReplayHandle) {
    let (client_tx, mut client_rx) = mpsc::unbounded::<String>();
    let (agent_tx, agent_rx) = mpsc::unbounded::<std::io::Result<String>>();
    let handle = ReplayHandle::default();
    let sent = Arc::clone(&handle.sent);
    tokio::spawn(async move {
        run_agent(script, agent_tx, &mut client_rx, sent).await;
    });
    (
        agent_client_protocol::Lines::new(LineSink::new(client_tx), LineStream::new(agent_rx)),
        handle,
    )
}

async fn run_agent(
    mut script: ReplayScript,
    agent_tx: mpsc::UnboundedSender<std::io::Result<String>>,
    client_rx: &mut mpsc::UnboundedReceiver<String>,
    sent: Arc<Mutex<Vec<Value>>>,
) {
    let pending: Arc<Mutex<HashMap<u64, oneshot::Sender<Value>>>> =
        Arc::new(Mutex::new(HashMap::new()));
    let next_request_id = Arc::new(AtomicU64::new(1000));
    let cancel_sender: Arc<Mutex<Option<watch::Sender<bool>>>> = Arc::new(Mutex::new(None));
    let (crash_tx, mut crash_rx) = watch::channel(false);

    loop {
        let line = tokio::select! {
            line = client_rx.next() => line,
            changed = crash_rx.changed() => {
                if changed.is_ok() && *crash_rx.borrow() {
                    break;
                }
                continue;
            }
        };
        let Some(line) = line else { break };
        let Ok(frame) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        if let Ok(mut frames) = sent.lock() {
            frames.push(frame.clone());
        }
        if let Some(id) = frame.get("id") {
            if frame.get("method").is_none() {
                let key = id_key(id);
                if let Some(entry) = pending.lock().ok().and_then(|mut map| map.remove(&key)) {
                    let _ = entry.send(frame);
                }
                continue;
            }
        }
        let method = frame
            .get("method")
            .and_then(Value::as_str)
            .unwrap_or_default();
        match method {
            "initialize" => {
                let agent_capabilities = script
                    .agent_capabilities
                    .clone()
                    .unwrap_or_else(default_agent_capabilities);
                let mut result = json!({
                    "protocolVersion": 1,
                    "agentCapabilities": agent_capabilities
                });
                if let Some(agent_info) = script.agent_info.clone() {
                    result["agentInfo"] = agent_info;
                }
                if let Some(auth_methods) = script.auth_methods.clone() {
                    result["authMethods"] = Value::Array(auth_methods);
                }
                respond(&agent_tx, frame.get("id").cloned(), result);
            }
            "session/new" => {
                if let Some(code) = script.new_session_error_once {
                    script.new_session_error_once = None;
                    send(
                        &agent_tx,
                        json!({
                            "jsonrpc": "2.0",
                            "id": frame.get("id").cloned().unwrap_or(Value::Null),
                            "error": {
                                "code": code,
                                "message": "Internal error"
                            }
                        }),
                    );
                    continue;
                }
                respond(
                    &agent_tx,
                    frame.get("id").cloned(),
                    json!({
                        "sessionId": script.session_id,
                        "configOptions": script.config_options
                    }),
                );
            }
            "session/load" | "session/resume" => {
                respond(&agent_tx, frame.get("id").cloned(), json!({}));
            }
            "session/close" | "session/delete" => {
                respond(&agent_tx, frame.get("id").cloned(), json!({}));
            }
            "session/prompt" => {
                let prompt_id = frame.get("id").cloned();
                let (cancel_tx, cancel_rx) = watch::channel(false);
                if let Ok(mut slot) = cancel_sender.lock() {
                    *slot = Some(cancel_tx);
                }
                let script = script.clone();
                let agent_tx = agent_tx.clone();
                let pending = Arc::clone(&pending);
                let next_request_id = Arc::clone(&next_request_id);
                let crash_tx = crash_tx.clone();
                tokio::spawn(async move {
                    run_phases(
                        script,
                        prompt_id,
                        agent_tx,
                        pending,
                        cancel_rx,
                        next_request_id,
                        crash_tx,
                    )
                    .await;
                });
            }
            "session/cancel" => {
                if let Ok(slot) = cancel_sender.lock() {
                    if let Some(sender) = slot.as_ref() {
                        let _ = sender.send(true);
                    }
                }
            }
            _ => {
                if let Some(id) = frame.get("id") {
                    send(
                        &agent_tx,
                        json!({
                            "jsonrpc": "2.0",
                            "id": id,
                            "error": {"code": -32601, "message": "method not found"}
                        }),
                    );
                }
            }
        }
    }
}

async fn run_phases(
    script: ReplayScript,
    prompt_id: Option<Value>,
    agent_tx: mpsc::UnboundedSender<std::io::Result<String>>,
    pending: Arc<Mutex<HashMap<u64, oneshot::Sender<Value>>>>,
    mut cancel: watch::Receiver<bool>,
    next_request_id: Arc<AtomicU64>,
    crash: watch::Sender<bool>,
) {
    let cancelled = Arc::new(AtomicBool::new(false));
    for phase in &script.prompt_phases {
        if cancelled.load(Ordering::Acquire) {
            break;
        }
        if let Some(delay) = phase.delay {
            tokio::select! {
                _ = tokio::time::sleep(delay) => {}
                _ = cancel.changed() => {
                    cancelled.store(true, Ordering::Release);
                    break;
                }
            }
            continue;
        }
        if phase.frame.is_null() {
            continue;
        }
        if phase.expects_response {
            let id = next_request_id.fetch_add(1, Ordering::AcqRel);
            let mut frame = phase.frame.clone();
            if let Some(object) = frame.as_object_mut() {
                object.insert("id".to_string(), json!(id));
                object.insert("jsonrpc".to_string(), json!("2.0"));
            }
            let (tx, rx) = oneshot::channel();
            if let Ok(mut map) = pending.lock() {
                map.insert(id, tx);
            }
            send(&agent_tx, frame);
            tokio::select! {
                response = rx => {
                    if response.is_err() {
                        cancelled.store(true, Ordering::Release);
                        break;
                    }
                }
                _ = cancel.changed() => {
                    cancelled.store(true, Ordering::Release);
                    break;
                }
            }
        } else {
            let mut frame = phase.frame.clone();
            if let Some(object) = frame.as_object_mut() {
                object.insert("jsonrpc".to_string(), json!("2.0"));
            }
            send(&agent_tx, frame);
        }
    }
    if script.crash_on_prompt {
        let _ = crash.send(true);
        return;
    }
    if let Some(message) = &script.prompt_error {
        send(
            &agent_tx,
            json!({
                "jsonrpc": "2.0",
                "id": prompt_id.unwrap_or(Value::Null),
                "error": {"code": -32000, "message": message}
            }),
        );
        return;
    }
    let stop_reason = if cancelled.load(Ordering::Acquire) {
        "cancelled".to_string()
    } else {
        script.stop_reason
    };
    send(
        &agent_tx,
        json!({
            "jsonrpc": "2.0",
            "id": prompt_id.unwrap_or(Value::Null),
            "result": {"stopReason": stop_reason}
        }),
    );
}

fn respond(
    agent_tx: &mpsc::UnboundedSender<std::io::Result<String>>,
    id: Option<Value>,
    result: Value,
) {
    send(
        agent_tx,
        json!({"jsonrpc": "2.0", "id": id.unwrap_or(Value::Null), "result": result}),
    );
}

/// The fully-capable `agentCapabilities` object the historical fixture answered with.
fn default_agent_capabilities() -> Value {
    json!({
        "loadSession": true,
        "mcpCapabilities": {
            "http": true,
            "sse": true
        },
        "sessionCapabilities": {
            "resume": {},
            "close": {},
            "delete": {}
        }
    })
}

fn send(agent_tx: &mpsc::UnboundedSender<std::io::Result<String>>, frame: Value) {
    let _ = agent_tx.unbounded_send(Ok(frame.to_string()));
}

fn id_key(id: &Value) -> u64 {
    id.as_u64()
        .or_else(|| id.as_str().and_then(|text| text.parse().ok()))
        .unwrap_or_default()
}

//! Raw ACP protocol diagnostics with credential redaction.
//!
//! When a third-party ACP agent misbehaves, the normalized event stream is not enough to see the
//! wire-level deviation. This logger records every JSON-RPC frame as NDJSON, one file per thread,
//! after redacting credential-looking fields and tokens.

use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use chrono::Utc;
use regex::Regex;
use serde_json::{json, Map, Value};

static AUTH_SCHEME: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)\b(?:bearer|basic)\s+[^\s"',;]+"#).expect("auth scheme regex")
});
static WELL_KNOWN_TOKEN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(?:sk-|ghp_|xoxb-)[A-Za-z0-9_\-]{4,}").expect("token regex")
});
static KEY_VALUE_SECRET: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)\b(?:api_key|apikey|token|secret|password)\s*[=:]\s*[^\s"',;]+"#)
        .expect("key value regex")
});

/// Direction of a recorded protocol frame.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Direction {
    /// Agent -> client.
    Incoming,
    /// Client -> agent.
    Outgoing,
    /// Agent stderr.
    Stderr,
}

impl Direction {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Incoming => "in",
            Self::Outgoing => "out",
            Self::Stderr => "stderr",
        }
    }
}

/// Sink for raw protocol diagnostics.
pub trait ProtocolLogSink: Send + Sync {
    /// Records one frame or stderr chunk.
    fn log(&self, direction: Direction, payload: &str);
}

/// Discards all diagnostics.
#[derive(Clone, Copy, Debug, Default)]
pub struct NullProtocolLogger;

impl ProtocolLogSink for NullProtocolLogger {
    fn log(&self, _direction: Direction, _payload: &str) {}
}

/// Appends redacted NDJSON frames to `<dir>/<stem>-acp.ndjson`.
#[derive(Clone, Debug)]
pub struct NdjsonProtocolLogger {
    dir: PathBuf,
    stem: String,
}

impl NdjsonProtocolLogger {
    /// Creates a logger for one application thread.
    pub fn new(dir: impl AsRef<Path>, thread_id: impl AsRef<str>) -> Self {
        Self {
            dir: dir.as_ref().to_path_buf(),
            stem: sanitize_stem(thread_id.as_ref()),
        }
    }

    /// Returns the log file path.
    pub fn path(&self) -> PathBuf {
        self.dir.join(format!("{}-acp.ndjson", self.stem))
    }

    fn append(&self, direction: Direction, payload: &str) {
        if std::fs::create_dir_all(&self.dir).is_err() {
            return;
        }
        let Ok(mut file) = OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.path())
        else {
            return;
        };
        let record = json!({
            "observed_at": Utc::now().to_rfc3339(),
            "direction": direction.as_str(),
            "payload": redact_payload(payload),
        });
        let mut line = record.to_string();
        line.push('\n');
        let _ = file.write_all(line.as_bytes());
    }
}

impl ProtocolLogSink for NdjsonProtocolLogger {
    fn log(&self, direction: Direction, payload: &str) {
        self.append(direction, payload);
    }
}

/// Redacts sensitive keys inside an already-parsed JSON payload.
pub fn redact_value(value: &mut Value) {
    match value {
        Value::Object(map) => redact_map(map),
        Value::Array(items) => items.iter_mut().for_each(redact_value),
        Value::String(text) => *text = redact_text(text),
        _ => {}
    }
}

/// Redacts common bearer tokens / API keys embedded in free-form text.
pub fn redact_text(text: &str) -> String {
    let mut redacted = text.to_string();
    for pattern in [&*AUTH_SCHEME, &*WELL_KNOWN_TOKEN, &*KEY_VALUE_SECRET] {
        redacted = pattern.replace_all(&redacted, "<redacted>").into_owned();
    }
    redacted
}

fn redact_payload(payload: &str) -> Value {
    match serde_json::from_str::<Value>(payload) {
        Ok(mut value) => {
            redact_value(&mut value);
            value
        }
        Err(_) => Value::String(redact_text(payload)),
    }
}

fn redact_map(map: &mut Map<String, Value>) {
    for (key, value) in map.iter_mut() {
        if is_sensitive_key(key) {
            *value = Value::String("<redacted>".to_string());
        } else {
            redact_value(value);
        }
    }
}

fn is_sensitive_key(key: &str) -> bool {
    let lowered = key.to_ascii_lowercase();
    [
        "token",
        "secret",
        "password",
        "passwd",
        "api_key",
        "apikey",
        "authorization",
        "credential",
        "cookie",
        "private_key",
    ]
    .iter()
    .any(|fragment| lowered.contains(fragment))
}

fn sanitize_stem(stem: &str) -> String {
    let sanitized: String = stem
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() || matches!(character, '-' | '_' | '.') {
                character
            } else {
                '_'
            }
        })
        .collect();
    if sanitized.is_empty() {
        "thread".to_string()
    } else {
        sanitized
    }
}

#[cfg(test)]
#[path = "protocol_log_tests.rs"]
mod tests;

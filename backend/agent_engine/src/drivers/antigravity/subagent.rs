//! Read-only observation of Antigravity subagent and swarm-worker launches.
//!
//! Antigravity launches children through the `invoke_subagent`/`start_subagent` tool call or the
//! native `swarm` tool with `action: "add"`. These helpers normalize both shapes into a batch of
//! child launches; they never inject messages into the children.

use serde::Deserialize;
use sha2::{Digest, Sha256};

/// Maximum number of child launches accepted from one untrusted tool input.
pub const MAX_SWARM_ADD_LAUNCHES: usize = 64;

const NATIVE_SUBAGENT_TITLES: &[&str] = &[
    "Running start_subagent",
    "Run start_subagent?",
    "Running invoke_subagent",
    "Run invoke_subagent?",
    "Run invoke_subagent",
];

const SWARM_TITLES: &[&str] = &["Running swarm", "Run swarm?", "Run swarm"];

/// One observed child launch.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AntigravityChildLaunch {
    pub role: String,
    pub prompt: String,
}

/// A normalized subagent batch.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AntigravitySubagentBatch {
    pub title: String,
    pub prompt: String,
    pub launches: Vec<AntigravityChildLaunch>,
}

#[derive(Debug, Deserialize)]
struct LaunchInput {
    #[serde(rename = "Role")]
    role: String,
    #[serde(rename = "Prompt")]
    prompt: String,
}

#[derive(Debug, Deserialize)]
struct BatchInput {
    #[serde(rename = "Subagents")]
    subagents: Vec<LaunchInput>,
}

#[derive(Debug, Deserialize)]
struct SwarmAddInput {
    action: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    role: Option<String>,
    #[serde(default)]
    brief: Option<String>,
    #[serde(default)]
    n: Option<f64>,
    #[serde(default)]
    tasks: Vec<String>,
}

fn swarm_add_launches(input: &serde_json::Value) -> Option<Vec<AntigravityChildLaunch>> {
    let decoded: SwarmAddInput = serde_json::from_value(input.clone()).ok()?;
    if !decoded.action.trim().eq_ignore_ascii_case("add") {
        return None;
    }
    let base_name = decoded
        .name
        .as_deref()
        .unwrap_or_default()
        .trim()
        .trim_start_matches('@');
    let brief = decoded.brief.as_deref().unwrap_or_default().trim();
    let requested_count = decoded
        .n
        .filter(|value| value.is_finite())
        .map(|value| value.trunc() as usize)
        .unwrap_or(0);
    let count = decoded
        .tasks
        .len()
        .max(requested_count)
        .clamp(1, MAX_SWARM_ADD_LAUNCHES);
    let role_suffix = decoded
        .role
        .as_deref()
        .map(str::trim)
        .filter(|role| !role.is_empty() && *role != "worker")
        .map(|role| format!(" ({role})"))
        .unwrap_or_default();

    if count == 1 {
        let task = decoded
            .tasks
            .first()
            .map(|task| task.trim())
            .unwrap_or_default();
        let prompt = if !brief.is_empty() && !task.is_empty() {
            format!("{brief}\n\n{task}")
        } else if !brief.is_empty() {
            brief.to_string()
        } else {
            task.to_string()
        };
        let role = if base_name.is_empty() {
            format!("Swarm worker{role_suffix}")
        } else {
            format!("@{base_name}{role_suffix}")
        };
        return Some(vec![AntigravityChildLaunch { role, prompt }]);
    }

    Some(
        (0..count)
            .map(|index| {
                let task = decoded
                    .tasks
                    .get(index)
                    .map(|task| task.trim())
                    .unwrap_or_default();
                let prompt = if !brief.is_empty() && !task.is_empty() {
                    format!("{brief}\n\n{task}")
                } else if !task.is_empty() {
                    task.to_string()
                } else {
                    brief.to_string()
                };
                let role = if base_name.is_empty() {
                    format!("Swarm worker {}{role_suffix}", index + 1)
                } else {
                    format!("@{base_name}-{}{role_suffix}", index + 1)
                };
                AntigravityChildLaunch { role, prompt }
            })
            .collect(),
    )
}

/// Parses child launches from `invoke_subagent`/`start_subagent`/`swarm add` tool input.
pub fn subagent_launches(raw_input: &serde_json::Value) -> Option<Vec<AntigravityChildLaunch>> {
    if let Ok(batch) = serde_json::from_value::<BatchInput>(raw_input.clone()) {
        if !batch.subagents.is_empty() {
            return Some(
                batch
                    .subagents
                    .into_iter()
                    .map(|entry| AntigravityChildLaunch {
                        role: entry.role,
                        prompt: entry.prompt,
                    })
                    .collect(),
            );
        }
    }
    if let Ok(single) = serde_json::from_value::<LaunchInput>(raw_input.clone()) {
        return Some(vec![AntigravityChildLaunch {
            role: single.role,
            prompt: single.prompt,
        }]);
    }
    swarm_add_launches(raw_input)
}

/// Builds the batch title and combined prompt used by the UI and permission matching.
pub fn describe_batch(launches: &[AntigravityChildLaunch]) -> (String, String) {
    match launches {
        [only] => (only.role.clone(), only.prompt.clone()),
        _ => (
            launches
                .iter()
                .map(|launch| launch.role.trim())
                .collect::<Vec<_>>()
                .join(", "),
            launches
                .iter()
                .map(|launch| format!("{}\n{}", launch.role, launch.prompt))
                .collect::<Vec<_>>()
                .join("\n\n"),
        ),
    }
}

/// Builds a normalized batch, or `None` for tool input that launches no children.
pub fn subagent_batch(raw_input: &serde_json::Value) -> Option<AntigravitySubagentBatch> {
    let launches = subagent_launches(raw_input)?;
    if launches.is_empty() {
        return None;
    }
    let (title, prompt) = describe_batch(&launches);
    Some(AntigravitySubagentBatch {
        title,
        prompt,
        launches,
    })
}

fn is_swarm_title(title: &str) -> bool {
    SWARM_TITLES.contains(&title.trim())
}

/// Classifies a tool call that launches a subagent batch.
///
/// Calls carrying `_meta.is_mcp_tool_call` are another server's tool and must not be observed as
/// native Antigravity children.
pub fn classify_subagent_tool_call(
    title: &str,
    raw_input: &serde_json::Value,
    is_mcp_tool_call: bool,
) -> Option<AntigravitySubagentBatch> {
    if is_mcp_tool_call {
        return None;
    }
    let native = NATIVE_SUBAGENT_TITLES.contains(&title.trim());
    let swarm = is_swarm_title(title);
    if !native && !swarm {
        return None;
    }
    let batch = subagent_batch(raw_input)?;
    if swarm && !native {
        // Only `swarm add` launches children; status/kill/board calls stay plain tool calls.
        if serde_json::from_value::<SwarmAddInput>(raw_input.clone())
            .ok()
            .is_none_or(|input| !input.action.trim().eq_ignore_ascii_case("add"))
        {
            return None;
        }
    }
    Some(batch)
}

/// Returns a stable, contract-safe subagent identifier for a launch.
pub fn subagent_identifier(tool_call_id: &str, index: usize) -> String {
    let plain = format!("antigravity-{tool_call_id}-{index}");
    if plain.len() <= 200 {
        return plain;
    }
    let digest = Sha256::digest(plain.as_bytes());
    let mut suffix = String::with_capacity(16);
    for byte in &digest[..8] {
        use std::fmt::Write as _;
        let _ = write!(suffix, "{byte:02x}");
    }
    format!("antigravity-{suffix}-{index}")
}

/// Returns a bounded one-line summary of a child prompt.
pub fn prompt_summary(prompt: &str) -> Option<String> {
    let line = prompt
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())?;
    let mut chars = line.chars();
    let mut summary: String = chars.by_ref().take(200).collect();
    if chars.next().is_some() {
        summary.push_str("...");
    }
    Some(summary)
}

#[cfg(test)]
#[path = "subagent_tests.rs"]
mod tests;

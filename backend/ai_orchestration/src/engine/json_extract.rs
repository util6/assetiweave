//! Shared lenient-fence JSON extraction helper for capability `verify` hooks.

use serde::de::DeserializeOwned;

/// Extracts and deserializes a single JSON value from `raw_text`, allowing optional
/// surrounding markdown code fences (```` ```json ... ``` ````).
pub fn parse_json_payload<T: DeserializeOwned>(raw_text: &str) -> Result<T, String> {
    let trimmed = raw_text.trim();
    if trimmed.is_empty() {
        return Err("model returned empty output; expected a JSON object".to_string());
    }
    let candidate = unwrap_json_fence(trimmed);
    serde_json::from_str::<T>(candidate).or_else(|primary_err| {
        if let (Some(start), Some(end)) = (candidate.find('{'), candidate.rfind('}')) {
            if start < end {
                if let Ok(parsed) = serde_json::from_str::<T>(&candidate[start..=end]) {
                    return Ok(parsed);
                }
            }
        }
        Err(format!("invalid JSON output: {primary_err}"))
    })
}

fn unwrap_json_fence(text: &str) -> &str {
    let Some(rest) = text.strip_prefix("```") else {
        return text;
    };
    let Some(newline) = rest.find('\n') else {
        return text;
    };
    let after_open = &rest[newline + 1..];
    if let Some(close) = after_open.rfind("```") {
        after_open[..close].trim()
    } else {
        after_open.trim()
    }
}

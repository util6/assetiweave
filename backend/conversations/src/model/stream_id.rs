//! Portable `stream_id` / `source_id` validation and legacy pollution normalization (#492).

pub const CANONICAL_CHATGPT_WEB_EXPORT_SOURCE_ID: &str = "chatgpt-web-export";
pub const LEGACY_POLLUTED_CHATGPT_WEB_SOURCE_ID: &str =
    "chatgpt-web-users-util6-assetiweave-harvesters-chatgpt-web";

const SLUGIFIED_HOST_TOKENS: &[&str] = &[
    "-users-",
    "-home-",
    "-var-folders-",
    "-appdata-",
    "-local-temp-",
    "-private-tmp-",
    "-harvesters-",
    "-assetiweave-harvesters-",
];

const GENERIC_USERNAMES: &[&str] = &[
    "root",
    "runner",
    "admin",
    "ubuntu",
    "vscode",
    "user",
    "codespace",
];

fn has_windows_drive_prefix(value: &str) -> bool {
    let bytes = value.as_bytes();
    let mut i = 0;
    while i + 1 < bytes.len() {
        if bytes[i].is_ascii_alphabetic()
            && bytes[i + 1] == b':'
            && (i == 0 || !bytes[i - 1].is_ascii_alphanumeric() && bytes[i - 1] != b'-')
        {
            return true;
        }
        i += 1;
    }
    false
}

fn contains_os_username_segment(lower: &str, username: &str) -> bool {
    let user = username.trim().to_ascii_lowercase();
    if user.len() < 4 || GENERIC_USERNAMES.contains(&user.as_str()) {
        return false;
    }
    let mid = format!("-{user}-");
    let suffix = format!("-{user}");
    lower.contains(&mid) || lower.ends_with(&suffix)
}

/// Validates that a `stream_id` / `source_id` is portable across machines and
/// contains no host paths, home markers, harvesters directories, or OS usernames.
pub fn validate_portable_stream_id(stream_id: &str) -> Result<(), String> {
    validate_portable_stream_id_with_os_usernames(stream_id, &[])
}

/// Pure variant that checks the supplied OS usernames without reading process
/// environment variables, keeping the domain layer free of host IO.
pub fn validate_portable_stream_id_with_os_usernames(
    stream_id: &str,
    os_usernames: &[&str],
) -> Result<(), String> {
    let trimmed = stream_id.trim();
    if trimmed.is_empty() {
        return Err("stream_id must not be empty".to_string());
    }
    if trimmed != stream_id || trimmed.chars().any(char::is_whitespace) {
        return Err(format!(
            "stream_id must not contain whitespace: {stream_id:?}"
        ));
    }
    if trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.contains('~')
        || trimmed.contains("..")
    {
        return Err(format!(
            "stream_id must not contain path tokens: {stream_id:?}"
        ));
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.contains("file://") || has_windows_drive_prefix(trimmed) {
        return Err(format!(
            "stream_id must not contain file URI or drive prefix: {stream_id:?}"
        ));
    }
    if lower.starts_with("users-") || lower.starts_with("home-") {
        return Err(format!(
            "stream_id must not contain host user directory prefix: {stream_id:?}"
        ));
    }
    for token in SLUGIFIED_HOST_TOKENS {
        if lower.contains(token) {
            return Err(format!(
                "stream_id must not contain slugified host path token {token:?}: {stream_id:?}"
            ));
        }
    }
    for username in os_usernames {
        if contains_os_username_segment(&lower, username) {
            return Err(format!(
                "stream_id must not contain host username segment: {stream_id:?}"
            ));
        }
    }
    Ok(())
}

/// Normalizes historical path-polluted `chatgpt-web` source IDs to `chatgpt-web-export`.
#[allow(dead_code)]
pub fn normalize_polluted_chatgpt_web_source_id(
    adapter_id: &str,
    source_id: &str,
) -> Option<&'static str> {
    normalize_polluted_chatgpt_web_source_id_with_os_usernames(adapter_id, source_id, &[])
}

/// Pure variant of [`normalize_polluted_chatgpt_web_source_id`] that checks the
/// supplied OS usernames instead of reading process environment variables.
pub fn normalize_polluted_chatgpt_web_source_id_with_os_usernames(
    adapter_id: &str,
    source_id: &str,
    os_usernames: &[&str],
) -> Option<&'static str> {
    if adapter_id == "chatgpt-web"
        && (source_id == LEGACY_POLLUTED_CHATGPT_WEB_SOURCE_ID
            || validate_portable_stream_id_with_os_usernames(source_id, os_usernames).is_err())
    {
        return Some(CANONICAL_CHATGPT_WEB_EXPORT_SOURCE_ID);
    }
    None
}

#[cfg(test)]
#[path = "stream_id_tests.rs"]
mod tests;

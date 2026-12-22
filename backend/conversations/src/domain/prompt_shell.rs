//! Read-time stripping and folding of repetitive host instruction shells for
//! `aiwc conversation outline` (#491).
//!
//! Original prompts stored in SQLite and returned by `aiwc conversation card get`
//! remain completely untouched. This scanner is strictly deterministic and linear
//! in input size (zero regex backtracking) so multi-100 KiB `<cb_summary>` blobs
//! are processed in microseconds.

const SHELL_TAGS: &[(&str, &str)] = &[
    ("codex_internal_context", "codex_internal_context"),
    ("environment_context", "environment_context"),
    ("t3_code_instructions", "t3_code_instructions"),
    ("user_instructions", "user_instructions"),
    ("system-reminder", "system-reminder"),
    ("cb_summary", "cb_summary"),
    ("instructions", "INSTRUCTIONS"),
    ("permissions instructions", "permissions instructions"),
];

const UNCLOSED_TRUNCATION_TAGS: &[&str] = &[
    "cb_summary",
    "codex_internal_context",
    "t3_code_instructions",
];

fn starts_with_ascii_ci(haystack: &str, needle: &str) -> bool {
    let hb = haystack.as_bytes();
    let nb = needle.as_bytes();
    hb.len() >= nb.len() && hb[..nb.len()].eq_ignore_ascii_case(nb)
}

fn find_ascii_ci(haystack: &str, needle: &str) -> Option<usize> {
    let hb = haystack.as_bytes();
    let nb = needle.as_bytes();
    if nb.is_empty() || hb.len() < nb.len() {
        return None;
    }
    for i in 0..=(hb.len() - nb.len()) {
        if hb[i..i + nb.len()].eq_ignore_ascii_case(nb) {
            return Some(i);
        }
    }
    None
}

fn push_label_unique(labels: &mut Vec<&'static str>, label: &'static str) {
    if !labels.contains(&label) {
        labels.push(label);
    }
}

/// Checks whether `rest` starts with `<tag ...>` (case-insensitive) and returns
/// `(byte_end_of_open_tag, tag_name, label)` on match.
fn match_open_shell_tag(rest: &str) -> Option<(usize, &'static str, &'static str)> {
    if !rest.starts_with('<') {
        return None;
    }
    let after_lt = &rest[1..];
    for &(tag, label) in SHELL_TAGS {
        if !starts_with_ascii_ci(after_lt, tag) {
            continue;
        }
        let after_tag_idx = 1 + tag.len();
        let Some(next_byte) = rest.as_bytes().get(after_tag_idx).copied() else {
            continue;
        };
        if !matches!(next_byte, b'>' | b' ' | b'\t' | b'\r' | b'\n' | b'/') {
            continue;
        }
        let Some(close_rel) = rest[after_tag_idx..].find('>') else {
            continue;
        };
        let tag_end = after_tag_idx + close_rel + 1;
        // Skip self-closing tags like `<environment_context/>` cleanly.
        return Some((tag_end, tag, label));
    }
    None
}

/// Finds the end byte offset of the matching closing `</tag>` inside `rest`,
/// handling optional whitespace before `>`.
fn find_close_tag_end(rest: &str, tag: &str) -> Option<usize> {
    let needle = format!("</{tag}");
    let mut search_from = 0usize;
    while let Some(rel) = find_ascii_ci(&rest[search_from..], &needle) {
        let abs = search_from + rel;
        let after_name = abs + needle.len();
        let bytes = rest.as_bytes();
        let mut cursor = after_name;
        while cursor < bytes.len() && bytes[cursor].is_ascii_whitespace() {
            cursor += 1;
        }
        if bytes.get(cursor) == Some(&b'>') {
            return Some(cursor + 1);
        }
        search_from = after_name;
    }
    None
}

/// Matches a leading `# AGENTS.md instructions for ...` block followed by
/// `<INSTRUCTIONS>...</INSTRUCTIONS>` (or pre-truncated ending in `...`).
fn match_agents_md_block(rest: &str, at_start: bool) -> Option<usize> {
    let prefix = "# AGENTS.md instructions for ";
    if !rest.starts_with(prefix) {
        return None;
    }
    let line_end = rest.find('\n').unwrap_or(rest.len());
    let after_header = &rest[line_end..];
    let ws_len = after_header.len() - after_header.trim_start().len();
    let body = &after_header[ws_len..];
    if let Some((open_end, tag, _)) = match_open_shell_tag(body) {
        if tag == "instructions" {
            let body_start = line_end + ws_len;
            if let Some(close_end) = find_close_tag_end(&body[open_end..], tag) {
                return Some(body_start + open_end + close_end);
            }
            if at_start && rest.trim_end().ends_with("...") {
                return Some(rest.len());
            }
        }
    }
    // Pre-truncated before `<INSTRUCTIONS>` even opened (rare safety fallback).
    if at_start
        && rest.trim_end().ends_with("...")
        && find_ascii_ci(after_header, "<INSTRUCTIONS>").is_some()
    {
        return Some(rest.len());
    }
    None
}

fn unwrap_user_request_envelope(text: &str) -> String {
    let trimmed = text.trim();
    if !starts_with_ascii_ci(trimmed, "<user_request>") {
        return trimmed.to_string();
    }
    let open_end = "<user_request>".len();
    if let Some(close_rel) = find_ascii_ci(&trimmed[open_end..], "</user_request>") {
        let after_close = trimmed[open_end + close_rel + "</user_request>".len()..].trim();
        if after_close.is_empty() {
            return trimmed[open_end..open_end + close_rel].trim().to_string();
        }
    }
    trimmed.to_string()
}

/// Strips or folds repetitive host instruction shells from a prompt for read-time
/// outline presentation. Never alters persisted database content.
///
/// - If non-empty user text remains after stripping shells, returns the clean text
///   (unwrapping a `<user_request>...</user_request>` envelope when shells were stripped).
/// - If the prompt consists solely of host shells, returns a compact marker
///   `[folded: <labels> (<chars> chars)]`.
/// - If no shell pattern matches, returns `raw` unchanged.
pub fn strip_prompt_system_shells(raw: &str) -> String {
    if !raw.contains('<') && !raw.contains("# AGENTS.md instructions for ") {
        return raw.to_string();
    }

    let mut out = String::with_capacity(raw.len());
    let mut folded_labels: Vec<&'static str> = Vec::new();
    let mut cursor = 0usize;
    let bytes = raw.as_bytes();

    while cursor < raw.len() {
        let rest = &raw[cursor..];
        let at_start_of_prompt = raw[..cursor].trim().is_empty();
        let at_line_start = cursor == 0 || bytes[cursor - 1] == b'\n';

        if at_line_start {
            if let Some(block_len) = match_agents_md_block(rest, at_start_of_prompt) {
                push_label_unique(&mut folded_labels, "AGENTS.md");
                cursor += block_len;
                continue;
            }
        }

        if bytes[cursor] == b'<' {
            if let Some((open_end, tag, label)) = match_open_shell_tag(rest) {
                if rest[..open_end].trim_end().ends_with("/>") {
                    push_label_unique(&mut folded_labels, label);
                    cursor += open_end;
                    continue;
                }
                if let Some(close_end) = find_close_tag_end(&rest[open_end..], tag) {
                    push_label_unique(&mut folded_labels, label);
                    cursor += open_end + close_end;
                    continue;
                }
                if at_start_of_prompt
                    && UNCLOSED_TRUNCATION_TAGS.contains(&tag)
                    && rest.trim_end().ends_with("...")
                {
                    push_label_unique(&mut folded_labels, label);
                    cursor = raw.len();
                    continue;
                }
            }
        }

        // Advance to the next potential trigger character (`<` or `\n`) to stay O(N).
        let first_char_len = rest.chars().next().map_or(1, char::len_utf8);
        let next_lt = rest[first_char_len..].find('<').map(|i| i + first_char_len);
        let next_nl = rest.find('\n').map(|i| i + 1);
        let step = match (next_lt, next_nl) {
            (Some(a), Some(b)) => a.min(b),
            (Some(a), None) => a,
            (None, Some(b)) => b,
            (None, None) => rest.len(),
        };
        out.push_str(&rest[..step]);
        cursor += step;
    }

    if folded_labels.is_empty() {
        return raw.to_string();
    }

    let cleaned = unwrap_user_request_envelope(&out);
    if cleaned.is_empty() {
        let total_chars = raw.chars().count();
        format!(
            "[folded: {} ({total_chars} chars)]",
            folded_labels.join(", ")
        )
    } else {
        cleaned
    }
}

#[cfg(test)]
#[path = "prompt_shell_tests.rs"]
mod tests;

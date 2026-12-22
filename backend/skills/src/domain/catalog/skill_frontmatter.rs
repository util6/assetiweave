use super::normalize_markdown_text;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::path::Path;

pub const SKILL_LINE_BUDGET_LIMIT: u64 = 800;
pub const SKILL_PRELOAD_BYTE_BUDGET_LIMIT: u64 = 24 * 1024;
pub const SKILL_BYTE_BUDGET_LIMIT: u64 = 45 * 1024;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SkillInvocationMode {
    #[default]
    Auto,
    ManualOnly,
    ModelOnly,
}

impl SkillInvocationMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::ManualOnly => "manual_only",
            Self::ModelOnly => "model_only",
        }
    }

    pub fn from_db_str(raw: &str) -> Self {
        match raw.trim() {
            "manual_only" => Self::ManualOnly,
            "model_only" => Self::ModelOnly,
            _ => Self::Auto,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct SkillMetadata {
    pub entry_bytes: u64,
    pub entry_lines: u64,
    pub exceeds_line_budget: bool,
    pub exceeds_byte_budget: bool,
    pub exceeds_preload_budget: bool,
    pub has_scripts: bool,
    pub has_references: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ParsedSkillFrontmatter {
    pub name: Option<String>,
    pub description: Option<String>,
    pub invocation_mode: SkillInvocationMode,
    pub has_frontmatter: bool,
}

pub fn parse_skill_frontmatter(raw: &str) -> ParsedSkillFrontmatter {
    let normalized = normalize_markdown_text(raw);
    let lines: Vec<&str> = normalized.lines().collect();
    let Some(first) = lines.first() else {
        return ParsedSkillFrontmatter::default();
    };
    if first.trim() != "---" {
        return ParsedSkillFrontmatter {
            name: None,
            description: extract_body_description(&lines),
            invocation_mode: SkillInvocationMode::Auto,
            has_frontmatter: false,
        };
    }

    let Some(close_rel_idx) = lines[1..]
        .iter()
        .position(|line| matches!(line.trim(), "---" | "..."))
    else {
        return ParsedSkillFrontmatter {
            name: None,
            description: extract_body_description(&lines[1..]),
            invocation_mode: SkillInvocationMode::Auto,
            has_frontmatter: false,
        };
    };

    let close_idx = close_rel_idx + 1;
    let fm_lines = &lines[1..close_idx];
    let body_lines = &lines[close_idx + 1..];

    let mut name: Option<String> = None;
    let mut description: Option<String> = None;
    let mut disable_model: Option<bool> = None;
    let mut disable_slash: Option<bool> = None;
    let mut user_invocable: Option<bool> = None;

    let mut idx = 0;
    while idx < fm_lines.len() {
        let line = fm_lines[idx];
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            idx += 1;
            continue;
        }
        // Only interpret top-level keys; nested keys belong to previous blocks.
        if line.starts_with(' ') || line.starts_with('\t') {
            idx += 1;
            continue;
        }
        let Some((raw_key, raw_rest)) = line.split_once(':') else {
            idx += 1;
            continue;
        };
        let key = raw_key.trim().trim_matches('"').trim_matches('\'');
        let rest_no_comment = strip_yaml_inline_comment(raw_rest).trim();

        let (value, next_idx) = if is_yaml_block_indicator(rest_no_comment) {
            read_yaml_block_scalar(fm_lines, idx + 1, rest_no_comment)
        } else if rest_no_comment.is_empty() {
            read_indented_multiline_fallback(fm_lines, idx + 1)
        } else {
            (Some(parse_yaml_scalar(rest_no_comment)), idx + 1)
        };
        idx = next_idx;

        let Some(value) = value else {
            continue;
        };
        match key {
            "name" => {
                let cleaned = value.trim().to_string();
                if !cleaned.is_empty() {
                    name = Some(cleaned);
                }
            }
            "description" => {
                let cleaned = value.trim().to_string();
                if !cleaned.is_empty() {
                    description = Some(cleaned);
                }
            }
            "disable-model-invocation" | "disable_model_invocation" => {
                disable_model = parse_yaml_bool(&value);
            }
            "disable-slash-command" | "disable_slash_command" => {
                disable_slash = parse_yaml_bool(&value);
            }
            "user-invocable" | "user_invocable" => {
                user_invocable = parse_yaml_bool(&value);
            }
            _ => {}
        }
    }

    let invocation_mode = if disable_model == Some(true) {
        SkillInvocationMode::ManualOnly
    } else if disable_slash == Some(true) || user_invocable == Some(false) {
        SkillInvocationMode::ModelOnly
    } else {
        SkillInvocationMode::Auto
    };

    if description.is_none() {
        description = extract_body_description(body_lines);
    }

    ParsedSkillFrontmatter {
        name,
        description,
        invocation_mode,
        has_frontmatter: true,
    }
}

pub fn normalize_skill_slug(raw: &str) -> String {
    let trimmed = raw.trim();
    let mut slug = String::with_capacity(trimmed.len());
    let mut prev_hyphen = false;

    for ch in trimmed.chars() {
        if ch.is_ascii_whitespace() || matches!(ch, '/' | '\\' | ':') {
            if !slug.is_empty() && !prev_hyphen {
                slug.push('-');
                prev_hyphen = true;
            }
            continue;
        }
        if ch == '-' {
            if !slug.is_empty() && !prev_hyphen {
                slug.push('-');
                prev_hyphen = true;
            }
            continue;
        }
        if ch.is_ascii() {
            if ch.is_ascii_alphanumeric() || matches!(ch, '_' | '.') {
                slug.push(ch);
                prev_hyphen = false;
            } else if !slug.is_empty() && !prev_hyphen {
                slug.push('-');
                prev_hyphen = true;
            }
        } else {
            slug.push(ch);
            prev_hyphen = false;
        }
    }

    while slug.ends_with('-') {
        slug.pop();
    }
    if slug.is_empty() {
        trimmed.to_string()
    } else {
        slug
    }
}

pub fn compute_skill_metadata(skill_dir: Option<&Path>, raw: &str) -> SkillMetadata {
    let entry_bytes = raw.len() as u64;
    let normalized = normalize_markdown_text(raw);
    let entry_lines = normalized.lines().count() as u64;
    let (has_scripts, has_references) = match skill_dir {
        Some(dir) if dir.is_dir() => (
            dir.join("scripts").is_dir(),
            dir.join("references").is_dir(),
        ),
        _ => (false, false),
    };

    SkillMetadata {
        entry_bytes,
        entry_lines,
        exceeds_line_budget: entry_lines > SKILL_LINE_BUDGET_LIMIT,
        exceeds_byte_budget: entry_bytes > SKILL_BYTE_BUDGET_LIMIT,
        exceeds_preload_budget: entry_bytes > SKILL_PRELOAD_BYTE_BUDGET_LIMIT,
        has_scripts,
        has_references,
    }
}

fn extract_body_description(lines: &[&str]) -> Option<String> {
    for raw_line in lines {
        let trimmed = raw_line.trim();
        if trimmed.is_empty()
            || trimmed == "---"
            || trimmed.starts_with('#')
            || trimmed.starts_with("name:")
        {
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("description:") {
            let cleaned = rest.trim().trim_matches('"').trim_matches('\'').to_string();
            if !cleaned.is_empty() {
                return Some(cleaned.chars().take(260).collect());
            }
            continue;
        }
        return Some(trimmed.chars().take(260).collect());
    }
    None
}

fn is_yaml_block_indicator(token: &str) -> bool {
    matches!(token, "|" | "|-" | "|+" | ">" | ">-" | ">+")
}

fn read_yaml_block_scalar(
    lines: &[&str],
    start: usize,
    indicator: &str,
) -> (Option<String>, usize) {
    let folded = indicator.starts_with('>');
    let mut end = start;
    let mut base_indent: Option<usize> = None;
    let mut raw_block = Vec::new();

    while end < lines.len() {
        let line = lines[end];
        if line.trim().is_empty() {
            raw_block.push("");
            end += 1;
            continue;
        }
        let indent = leading_spaces(line);
        if indent == 0 {
            break;
        }
        let min_indent = *base_indent.get_or_insert(indent);
        if indent < min_indent {
            break;
        }
        let stripped = if line.len() >= min_indent {
            &line[min_indent..]
        } else {
            line.trim_start()
        };
        raw_block.push(stripped);
        end += 1;
    }

    while raw_block.last().is_some_and(|line| line.is_empty()) {
        raw_block.pop();
    }
    if raw_block.is_empty() {
        return (None, end);
    }

    let rendered = if folded {
        fold_yaml_block_lines(&raw_block)
    } else {
        raw_block.join("\n")
    };
    let trimmed = rendered.trim().to_string();
    if trimmed.is_empty() {
        (None, end)
    } else {
        (Some(trimmed), end)
    }
}

fn read_indented_multiline_fallback(lines: &[&str], start: usize) -> (Option<String>, usize) {
    let mut end = start;
    let mut collected = Vec::new();
    while end < lines.len() {
        let line = lines[end];
        if line.trim().is_empty() {
            end += 1;
            continue;
        }
        if leading_spaces(line) == 0 {
            break;
        }
        collected.push(line.trim());
        end += 1;
    }
    if collected.is_empty() {
        (None, end)
    } else {
        (Some(collected.join(" ")), end)
    }
}

fn fold_yaml_block_lines(lines: &[&str]) -> String {
    let mut paragraphs = Vec::new();
    let mut current = Vec::new();
    for line in lines {
        if line.is_empty() {
            if !current.is_empty() {
                paragraphs.push(current.join(" "));
                current.clear();
            }
        } else {
            current.push((*line).trim_end());
        }
    }
    if !current.is_empty() {
        paragraphs.push(current.join(" "));
    }
    paragraphs.join("\n")
}

fn leading_spaces(line: &str) -> usize {
    line.bytes()
        .take_while(|b| *b == b' ' || *b == b'\t')
        .count()
}

fn strip_yaml_inline_comment(input: &str) -> &str {
    let mut in_single = false;
    let mut in_double = false;
    let mut escaped = false;
    let bytes = input.as_bytes();
    for (i, &b) in bytes.iter().enumerate() {
        if in_double {
            if escaped {
                escaped = false;
            } else if b == b'\\' {
                escaped = true;
            } else if b == b'"' {
                in_double = false;
            }
            continue;
        }
        if in_single {
            if b == b'\'' {
                in_single = false;
            }
            continue;
        }
        match b {
            b'\'' => in_single = true,
            b'"' => in_double = true,
            b'#' if i == 0 || bytes[i - 1].is_ascii_whitespace() => {
                return &input[..i];
            }
            _ => {}
        }
    }
    input
}

fn parse_yaml_scalar(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.len() >= 2 && trimmed.starts_with('"') && trimmed.ends_with('"') {
        let inner = &trimmed[1..trimmed.len() - 1];
        let mut out = String::with_capacity(inner.len());
        let mut chars = inner.chars();
        while let Some(ch) = chars.next() {
            if ch == '\\' {
                match chars.next() {
                    Some('n') => out.push('\n'),
                    Some('t') => out.push('\t'),
                    Some('r') => out.push('\r'),
                    Some('"') => out.push('"'),
                    Some('\\') => out.push('\\'),
                    Some(other) => {
                        out.push('\\');
                        out.push(other);
                    }
                    None => out.push('\\'),
                }
            } else {
                out.push(ch);
            }
        }
        return out;
    }
    if trimmed.len() >= 2 && trimmed.starts_with('\'') && trimmed.ends_with('\'') {
        let inner = &trimmed[1..trimmed.len() - 1];
        return inner.replace("''", "'");
    }
    trimmed.to_string()
}

fn parse_yaml_bool(raw: &str) -> Option<bool> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "true" | "yes" | "on" => Some(true),
        "false" | "no" | "off" => Some(false),
        _ => None,
    }
}

#[cfg(test)]
#[path = "skill_frontmatter_tests.rs"]
mod tests;

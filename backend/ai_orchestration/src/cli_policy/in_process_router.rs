//! Zero-Shell in-process read-only CLI proxy for exploration Channel B (ADR-0031 T08).
//!
//! Enforces `CliPolicyScope` strictly before touching any domain service and truncates
//! oversized JSON payloads on a valid UTF-8 character boundary.

use asset_core::contracts::{
    is_command_allowed_at, normalize_cli_argv_for_policy, AppError, AppResult, CliPolicyScope,
};
use conversations::{
    find_layer, ConversationCardGetParams, ConversationOutlineDetailLevel,
    ConversationSearchParams, ConversationSessionListParams,
};
use memory::{MemoryProjectGetParams, MemoryRecentQueryParams};
use serde::{Deserialize, Serialize};
use skills::ListAssetsParams;

use crate::engine::CapabilityExecContext;

/// Hard upper bound applied even when a caller configures a larger `scope.max_output_bytes`.
pub const IN_PROCESS_DEFAULT_MAX_OUTPUT_BYTES: usize = 256 * 1024;

/// Serialized output returned by one policy-checked in-process CLI proxy invocation.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InProcessCliResult {
    pub output: String,
    pub truncated: bool,
    pub total_bytes: usize,
}

fn policy_denied(message: impl Into<String>) -> AppError {
    AppError::Domain {
        code: "POLICY_DENIED".to_string(),
        message: message.into(),
        retryable: false,
        details: None,
    }
}

fn truncate_utf8_safe(raw: String, max_bytes: usize) -> InProcessCliResult {
    let total_bytes = raw.len();
    if total_bytes <= max_bytes {
        return InProcessCliResult {
            output: raw,
            truncated: false,
            total_bytes,
        };
    }
    let mut end = max_bytes;
    while end > 0 && !raw.is_char_boundary(end) {
        end -= 1;
    }
    InProcessCliResult {
        output: raw[..end].to_string(),
        truncated: true,
        total_bytes,
    }
}

fn find_flag_value(args: &[String], names: &[&str]) -> Option<String> {
    let mut idx = 0;
    while idx < args.len() {
        let arg = &args[idx];
        for name in names {
            if arg == name {
                return args.get(idx + 1).cloned();
            }
            if let Some(rest) = arg.strip_prefix(name).and_then(|s| s.strip_prefix('=')) {
                return Some(rest.to_string());
            }
        }
        idx += 1;
    }
    None
}

fn has_flag(args: &[String], name: &str) -> bool {
    args.iter().any(|arg| arg == name)
}

fn collect_positionals(args: &[String], valued_flags: &[&str]) -> Vec<String> {
    let mut out = Vec::new();
    let mut idx = 0;
    while idx < args.len() {
        let arg = &args[idx];
        if valued_flags.iter().any(|f| arg == f) {
            idx += 2;
            continue;
        }
        if arg.starts_with('-') {
            idx += 1;
            continue;
        }
        out.push(arg.clone());
        idx += 1;
    }
    out
}

fn first_positional(args: &[String], valued_flags: &[&str]) -> Option<String> {
    collect_positionals(args, valued_flags).into_iter().next()
}

fn parse_usize_flag(args: &[String], name: &str) -> AppResult<Option<usize>> {
    match find_flag_value(args, &[name]) {
        Some(raw) => raw
            .parse::<usize>()
            .map(Some)
            .map_err(|_| AppError::Validation(format!("invalid integer for {name}: '{raw}'"))),
        None => Ok(None),
    }
}

fn require_arg(
    args: &[String],
    flags: &[&str],
    valued_flags: &[&str],
    label: &str,
) -> AppResult<String> {
    find_flag_value(args, flags)
        .or_else(|| first_positional(args, valued_flags))
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| AppError::Validation(format!("missing required argument: {label}")))
}

/// Dispatches an allowlisted read-only `aiwc` subcommand directly in-process without spawning a shell.
pub async fn execute_in_process_cli(
    ctx: &CapabilityExecContext,
    scope: &CliPolicyScope,
    argv: &[String],
) -> AppResult<InProcessCliResult> {
    let now = chrono::Utc::now().timestamp();
    execute_in_process_cli_at(ctx, scope, argv, now).await
}

pub(crate) async fn execute_in_process_cli_at(
    ctx: &CapabilityExecContext,
    scope: &CliPolicyScope,
    argv: &[String],
    now_unix_secs: i64,
) -> AppResult<InProcessCliResult> {
    let normalized =
        normalize_cli_argv_for_policy(argv).map_err(|err| policy_denied(err.to_string()))?;
    if !is_command_allowed_at(scope, &normalized, now_unix_secs) {
        return Err(policy_denied(format!(
            "command '{}' is not allowed by capability '{}' policy scope",
            normalized.join(" "),
            scope.capability_id
        )));
    }

    let payload = dispatch_read_only_command(ctx, &normalized).await?;
    let envelope = serde_json::json!({
        "ok": true,
        "data": payload,
    });
    let json = serde_json::to_string(&envelope)
        .map_err(|err| AppError::External(format!("failed to serialize proxy result: {err}")))?;
    let cap = scope
        .max_output_bytes
        .min(IN_PROCESS_DEFAULT_MAX_OUTPUT_BYTES);
    Ok(truncate_utf8_safe(json, cap))
}

async fn dispatch_read_only_command(
    ctx: &CapabilityExecContext,
    argv: &[String],
) -> AppResult<serde_json::Value> {
    let refs: Vec<&str> = argv.iter().map(String::as_str).collect();
    match refs.as_slice() {
        ["conversation", "list", ..] => {
            let tail = &argv[2..];
            let limit = parse_usize_flag(tail, "--limit")?;
            let project_path = find_flag_value(tail, &["--project", "--project-path"]);
            let items = ctx
                .conversations()
                .list_conversation_sessions(ConversationSessionListParams {
                    adapter_id: None,
                    source_id: None,
                    query: None,
                    limit,
                    offset: None,
                    project_path,
                    since: None,
                    until: None,
                    window: None,
                    range: None,
                    parent_session_id: None,
                    order_asc: false,
                    model_tag_ids: None,
                    skill_ids: None,
                })
                .await?;
            to_value(items)
        }
        ["conversation", "outline", ..] => {
            let tail = &argv[2..];
            let layer = find_flag_value(tail, &["--layer"]);
            if let Some(ref layer_id) = layer {
                if find_layer(layer_id).is_none() {
                    return Err(AppError::Validation(format!(
                        "unknown conversation outline layer '{layer_id}'"
                    )));
                }
            }
            let detail_level = if has_flag(tail, "--prompts") {
                ConversationOutlineDetailLevel::Prompts
            } else if has_flag(tail, "--full") {
                ConversationOutlineDetailLevel::Full
            } else {
                ConversationOutlineDetailLevel::Default
            };
            let mut ids = collect_positionals(tail, &["--layer", "--session", "--id"]);
            if ids.is_empty() {
                if let Some(id) = find_flag_value(tail, &["--session", "--id"]) {
                    ids.push(id);
                }
            }
            if ids.is_empty() {
                return Err(AppError::Validation(
                    "missing required argument: session/turn/card id".to_string(),
                ));
            }
            let outline = ctx
                .conversations()
                .get_conversation_outlines_with_layer(&ids, detail_level, layer)
                .await?;
            to_value(outline)
        }
        ["conversation", "card", "get", ..] => {
            let tail = &argv[3..];
            let card_id = require_arg(
                tail,
                &["--id", "--card-id"],
                &["--id", "--card-id"],
                "card id",
            )?;
            let card = ctx
                .conversations()
                .get_conversation_card(ConversationCardGetParams { card_id })
                .await?;
            to_value(card)
        }
        ["conversation", "search", ..] => {
            let tail = &argv[2..];
            let query = require_arg(
                tail,
                &["--query", "-q"],
                &["--query", "-q", "--limit"],
                "search query",
            )?;
            let limit = parse_usize_flag(tail, "--limit")?;
            let results = ctx
                .conversations()
                .search_conversation_records(ConversationSearchParams {
                    record_kind: None,
                    adapter_id: None,
                    source_id: None,
                    project_path: None,
                    query,
                    content_types: Vec::new(),
                    card_kinds: Vec::new(),
                    semantic_roles: Vec::new(),
                    include_prompts: None,
                    include_cards: None,
                    include_answers: None,
                    since: None,
                    until: None,
                    timeline: false,
                    limit,
                    offset: None,
                    search_options: None,
                })
                .await?;
            to_value(results)
        }
        ["memory", "state", "get", ..] => {
            let tail = &argv[3..];
            if let Some(slug) = find_flag_value(tail, &["--project"]) {
                let state = ctx.memory().get_memory_project_state_view(&slug).await?;
                to_value(state)
            } else {
                let recent = ctx
                    .memory()
                    .query_recent_memory_snapshot(MemoryRecentQueryParams::default())
                    .await?;
                to_value(recent)
            }
        }
        ["memory", "recent", "get", ..] => {
            let tail = &argv[3..];
            let window = find_flag_value(tail, &["--window"]);
            let recent = ctx
                .memory()
                .query_recent_memory_snapshot(MemoryRecentQueryParams {
                    window,
                    ..MemoryRecentQueryParams::default()
                })
                .await?;
            to_value(recent)
        }
        ["memory", "project", "get", ..] => {
            let tail = &argv[3..];
            let project_path = require_arg(
                tail,
                &["--project", "--project-path"],
                &["--project", "--project-path"],
                "project path",
            )?;
            let view = ctx
                .memory()
                .get_memory_project(MemoryProjectGetParams { project_path })
                .await?;
            to_value(view)
        }
        ["skill", "list", ..] => {
            let assets = ctx
                .skills()
                .list_assets(ListAssetsParams { kind: None })
                .await?;
            to_value(assets)
        }
        _ => Err(policy_denied(format!(
            "command '{}' is not supported by the read-only in-process CLI proxy",
            argv.join(" ")
        ))),
    }
}

fn to_value<T: Serialize>(value: T) -> AppResult<serde_json::Value> {
    serde_json::to_value(value).map_err(|err| {
        AppError::External(format!("failed to convert proxy payload to JSON: {err}"))
    })
}

#[cfg(test)]
#[path = "in_process_router_tests.rs"]
mod tests;

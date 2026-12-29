//! Hybrid push-pull L1 preloader and budget-based dynamic batching for `memory.cognition`.

use std::collections::{BTreeMap, HashMap};

use asset_core::contracts::AppResult;
use conversations::{
    ConversationOutline, ConversationOutlineDetailLevel, ConversationOutlineParams, SessionTurnRow,
};
use memory::{project_path_to_slug, UnprocessedSessionScanParams};

use super::MemoryCognitionInput;
use crate::engine::CapabilityExecContext;
use crate::runs::{get_run_detail, RunTaskStatus};

const MAX_SCAN_SESSIONS: usize = 500;
const FILTERED_SCAN_LIMIT: usize = 20_000;
const DEFAULT_MAX_SESSIONS_PER_BATCH: usize = 8;
const DEFAULT_BATCH_CHAR_BUDGET: usize = 24_000;
const LONG_SESSION_NEW_TURN_THRESHOLD: u32 = 25;
const LONG_SESSION_WINDOW_TURNS: u32 = 20;
const MAX_BACKGROUND_TURNS: usize = 2;
const MAX_TURN_PROMPT_CHARS: usize = 400;
const MAX_TURN_ANSWER_CHARS: usize = 600;
const MAX_COMPLETED_ANCHORS_PER_TOPIC: usize = 3;

#[derive(Clone, Debug)]
pub(super) struct PlannedTurnDigest {
    pub(super) index: u32,
    pub(super) started_at: Option<String>,
    pub(super) prompt: String,
    pub(super) answer: Option<String>,
}

#[derive(Clone, Debug)]
pub(super) struct PlannedSession {
    pub(super) session_id: String,
    pub(super) short_id: String,
    pub(super) title: String,
    pub(super) adapter_id: String,
    pub(super) turn_count: u32,
    pub(super) current_watermark: u32,
    pub(super) window_start_turn: u32,
    pub(super) window_end_turn: u32,
    pub(super) started_at: Option<String>,
    pub(super) updated_at: Option<String>,
    pub(super) skill_invocations: Vec<String>,
    pub(super) background_turns: Vec<PlannedTurnDigest>,
    pub(super) window_turns: Vec<PlannedTurnDigest>,
    pub(super) estimated_chars: usize,
}

#[derive(Clone, Debug)]
pub(super) struct SessionWindowSpec {
    pub(super) short_id: String,
    pub(super) window_start_turn: u32,
    pub(super) window_end_turn: u32,
}

#[derive(Clone, Debug)]
pub(crate) struct PlannedBatch {
    pub(super) ordinal: usize,
    pub(super) batch_key: String,
    pub(super) project_slug: String,
    pub(super) project_path: Option<String>,
    pub(super) existing_tree_prompt: String,
    pub(super) existing_node_topics: HashMap<String, String>,
    pub(super) sessions: Vec<PlannedSession>,
    pub(super) recommended_max_steps: usize,
}

impl PlannedBatch {
    pub(super) fn session_windows(&self) -> HashMap<String, SessionWindowSpec> {
        self.sessions
            .iter()
            .map(|s| {
                (
                    s.session_id.clone(),
                    SessionWindowSpec {
                        short_id: s.short_id.clone(),
                        window_start_turn: s.window_start_turn,
                        window_end_turn: s.window_end_turn,
                    },
                )
            })
            .collect()
    }

    pub(super) fn find_session(&self, session_id: &str) -> Option<&PlannedSession> {
        self.sessions.iter().find(|s| s.session_id == session_id)
    }
}

fn truncate_chars(text: &str, max_chars: usize) -> String {
    let collapsed = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut chars = collapsed.chars();
    let head: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{head}…")
    } else {
        head
    }
}

fn extract_turn_digests(outline: &ConversationOutline) -> Vec<PlannedTurnDigest> {
    let ConversationOutline::Session(session_outline) = outline else {
        return Vec::new();
    };
    session_outline
        .turns
        .rows
        .iter()
        .map(|row| {
            let (index, prompt, answer, started_at) = match row {
                SessionTurnRow::Default {
                    index,
                    prompt,
                    started_at,
                    ..
                } => (*index, prompt.as_str(), None, started_at.clone()),
                SessionTurnRow::Prompts {
                    index,
                    prompt,
                    started_at,
                    ..
                } => (*index, prompt.as_str(), None, started_at.clone()),
                SessionTurnRow::Summary {
                    index,
                    prompt,
                    answer,
                    started_at,
                    ..
                } => (
                    *index,
                    prompt.as_str(),
                    answer.as_deref(),
                    started_at.clone(),
                ),
                SessionTurnRow::Full {
                    index,
                    prompt,
                    answer,
                    started_at,
                    ..
                } => (
                    *index,
                    prompt.as_str(),
                    answer.as_deref(),
                    started_at.clone(),
                ),
            };
            PlannedTurnDigest {
                index: index as u32,
                started_at,
                prompt: truncate_chars(prompt, MAX_TURN_PROMPT_CHARS),
                answer: answer
                    .map(|a| truncate_chars(a, MAX_TURN_ANSWER_CHARS))
                    .filter(|a| !a.is_empty()),
            }
        })
        .collect()
}

fn estimate_session_chars(
    title: &str,
    skills: &[String],
    bg: &[PlannedTurnDigest],
    window: &[PlannedTurnDigest],
) -> usize {
    let mut total = title.chars().count() + 180;
    total += skills.iter().map(|s| s.chars().count() + 2).sum::<usize>();
    for turn in bg.iter().chain(window.iter()) {
        total += 40 + turn.prompt.chars().count();
        if let Some(ans) = &turn.answer {
            total += ans.chars().count();
        }
    }
    total
}

async fn resolve_target_session_filter(
    ctx: &CapabilityExecContext,
    input: &MemoryCognitionInput,
) -> AppResult<Option<Vec<String>>> {
    let mut has_filter = false;
    let mut ids = Vec::new();

    if let Some(ref run_id) = input.retry_run_id {
        let trimmed = run_id.trim();
        if !trimmed.is_empty() {
            has_filter = true;
            let detail = get_run_detail(ctx.kernel().read_pool(), trimmed).await?;
            for task in detail.tasks {
                if task.status != RunTaskStatus::Failed {
                    continue;
                }
                if let Some(arr) = task
                    .payload_json
                    .get("sessionIds")
                    .and_then(serde_json::Value::as_array)
                {
                    for val in arr {
                        if let Some(sid) = val.as_str().map(str::trim).filter(|s| !s.is_empty()) {
                            ids.push(sid.to_string());
                        }
                    }
                }
            }
        }
    }

    if let Some(ref explicit) = input.session_ids {
        has_filter = true;
        for raw in explicit {
            let trimmed = raw.trim();
            if !trimmed.is_empty() {
                ids.push(trimmed.to_string());
            }
        }
    }

    if !has_filter {
        return Ok(None);
    }
    ids.sort();
    ids.dedup();
    Ok(Some(ids))
}

fn matches_session_filter(session_id: &str, short_id: &str, filter: &[String]) -> bool {
    filter.iter().any(|entry| {
        let trimmed = entry.trim();
        trimmed == session_id
            || (!short_id.is_empty() && trimmed.eq_ignore_ascii_case(short_id))
            || asset_core::contracts::id_fragment::conversation_id_fragment(trimmed)
                .eq_ignore_ascii_case(short_id)
                && trimmed.len() <= 12
    })
}

fn normalize_filter_slug(raw: Option<&str>) -> Option<String> {
    raw.map(str::trim).filter(|s| !s.is_empty()).map(|s| {
        if s.contains('/') || s.contains('\\') {
            project_path_to_slug(s)
        } else {
            s.to_string()
        }
    })
}

pub(super) async fn plan_batches(
    ctx: &CapabilityExecContext,
    input: &MemoryCognitionInput,
) -> AppResult<Vec<PlannedBatch>> {
    let filter_slug = normalize_filter_slug(input.project_slug.as_deref());
    let session_filter = resolve_target_session_filter(ctx, input).await?;
    if matches!(session_filter.as_deref(), Some([])) {
        return Ok(Vec::new());
    }
    let max_sessions = input
        .max_sessions_per_batch
        .unwrap_or(DEFAULT_MAX_SESSIONS_PER_BATCH)
        .clamp(1, 20);

    let scan_limit = if filter_slug.is_some() || session_filter.is_some() {
        FILTERED_SCAN_LIMIT
    } else {
        MAX_SCAN_SESSIONS
    };
    let candidates = ctx
        .memory()
        .list_unprocessed_memory_candidates(UnprocessedSessionScanParams {
            limit: scan_limit,
            offset: 0,
            ..Default::default()
        })
        .await?;

    #[derive(Default)]
    struct ProjectGroup {
        project_path: Option<String>,
        sessions: Vec<(PlannedSession, bool)>,
    }
    let mut grouped: BTreeMap<String, ProjectGroup> = BTreeMap::new();
    let mut matched_sessions = 0usize;

    for candidate in candidates {
        if matched_sessions >= MAX_SCAN_SESSIONS {
            break;
        }
        let slug = candidate.canonical_project_slug;
        if let Some(ref target) = filter_slug {
            if &slug != target {
                continue;
            }
        }
        let session_id = candidate.item.session.id;
        let short_id = asset_core::contracts::id_fragment::conversation_id_fragment(&session_id);
        if let Some(ref filter) = session_filter {
            if !matches_session_filter(&session_id, &short_id, filter) {
                continue;
            }
        }
        matched_sessions += 1;

        let turn_count = (candidate.item.turn_count as u32).max(1);
        let current_watermark = candidate
            .current_watermark
            .min(turn_count.saturating_sub(1));
        let start = current_watermark.saturating_add(1).min(turn_count);
        let new_turns = turn_count.saturating_sub(current_watermark);
        let title = if candidate.item.session.title.trim().is_empty() {
            "(untitled)".to_string()
        } else {
            candidate.item.session.title
        };

        let outline = ctx
            .conversations()
            .get_conversation_outline(ConversationOutlineParams {
                id: session_id.clone(),
                detail_level: ConversationOutlineDetailLevel::Default,
                layer: Some("outline".to_string()),
            })
            .await?;
        let all_turns = extract_turn_digests(&outline);

        let mut skill_invocations: Vec<String> = ctx
            .conversations()
            .list_session_skill_invocations(&session_id)
            .await
            .unwrap_or_default()
            .into_iter()
            .map(|inv| inv.skill_slug)
            .collect();
        skill_invocations.sort();
        skill_invocations.dedup();

        let full_window_turns: Vec<PlannedTurnDigest> = all_turns
            .iter()
            .filter(|t| t.index >= start && t.index <= turn_count)
            .cloned()
            .collect();
        let full_bg_turns: Vec<PlannedTurnDigest> = all_turns
            .iter()
            .filter(|t| t.index < start)
            .rev()
            .take(MAX_BACKGROUND_TURNS)
            .cloned()
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect();
        let full_estimated = estimate_session_chars(
            &title,
            &skill_invocations,
            &full_bg_turns,
            &full_window_turns,
        );

        let entry = grouped.entry(slug).or_default();
        if entry.project_path.is_none() && candidate.canonical_project_path.is_some() {
            entry.project_path = candidate.canonical_project_path;
        }

        if new_turns > LONG_SESSION_NEW_TURN_THRESHOLD || full_estimated > DEFAULT_BATCH_CHAR_BUDGET
        {
            let mut win_start = start;
            while win_start <= turn_count {
                let win_end = win_start
                    .saturating_add(LONG_SESSION_WINDOW_TURNS - 1)
                    .min(turn_count);
                let window_turns: Vec<PlannedTurnDigest> = all_turns
                    .iter()
                    .filter(|t| t.index >= win_start && t.index <= win_end)
                    .cloned()
                    .collect();
                let background_turns: Vec<PlannedTurnDigest> = all_turns
                    .iter()
                    .filter(|t| t.index < win_start)
                    .rev()
                    .take(MAX_BACKGROUND_TURNS)
                    .cloned()
                    .collect::<Vec<_>>()
                    .into_iter()
                    .rev()
                    .collect();
                let estimated_chars = estimate_session_chars(
                    &title,
                    &skill_invocations,
                    &background_turns,
                    &window_turns,
                );
                entry.sessions.push((
                    PlannedSession {
                        session_id: session_id.clone(),
                        short_id: short_id.clone(),
                        title: title.clone(),
                        adapter_id: candidate.item.session.adapter_id.clone(),
                        turn_count,
                        current_watermark: win_start.saturating_sub(1),
                        window_start_turn: win_start,
                        window_end_turn: win_end,
                        started_at: candidate.item.session.started_at.clone(),
                        updated_at: candidate.item.session.updated_at.clone(),
                        skill_invocations: skill_invocations.clone(),
                        background_turns,
                        window_turns,
                        estimated_chars,
                    },
                    true,
                ));
                if win_end == turn_count {
                    break;
                }
                win_start = win_end.saturating_add(1);
            }
        } else {
            entry.sessions.push((
                PlannedSession {
                    session_id,
                    short_id,
                    title,
                    adapter_id: candidate.item.session.adapter_id,
                    turn_count,
                    current_watermark,
                    window_start_turn: start,
                    window_end_turn: turn_count,
                    started_at: candidate.item.session.started_at,
                    updated_at: candidate.item.session.updated_at,
                    skill_invocations,
                    background_turns: full_bg_turns,
                    window_turns: full_window_turns,
                    estimated_chars: full_estimated,
                },
                false,
            ));
        }
    }

    let mut batches = Vec::new();
    let mut ordinal = 0usize;
    for (
        project_slug,
        ProjectGroup {
            project_path,
            sessions: items,
        },
    ) in grouped
    {
        let (existing_tree_prompt, existing_node_topics) =
            load_existing_tree_context(ctx, &project_slug).await;
        let mut current: Vec<PlannedSession> = Vec::new();
        let mut current_chars = 0usize;

        let flush = |batches: &mut Vec<PlannedBatch>,
                     ordinal: &mut usize,
                     chunk: &mut Vec<PlannedSession>,
                     chars: &mut usize| {
            if chunk.is_empty() {
                return;
            }
            let sessions = std::mem::take(chunk);
            *chars = 0;
            let recommended_max_steps = if sessions.len() > 4 { 16 } else { 12 };
            let batch_key = format!("batch-{}-{project_slug}", *ordinal);
            batches.push(PlannedBatch {
                ordinal: *ordinal,
                batch_key,
                project_slug: project_slug.clone(),
                project_path: project_path.clone(),
                existing_tree_prompt: existing_tree_prompt.clone(),
                existing_node_topics: existing_node_topics.clone(),
                sessions,
                recommended_max_steps,
            });
            *ordinal += 1;
        };

        for (session, exclusive) in items {
            if exclusive {
                flush(&mut batches, &mut ordinal, &mut current, &mut current_chars);
                current.push(session);
                flush(&mut batches, &mut ordinal, &mut current, &mut current_chars);
                continue;
            }
            let would_overflow = !current.is_empty()
                && (current.len() >= max_sessions
                    || current_chars.saturating_add(session.estimated_chars)
                        > DEFAULT_BATCH_CHAR_BUDGET);
            if would_overflow {
                flush(&mut batches, &mut ordinal, &mut current, &mut current_chars);
            }
            current_chars = current_chars.saturating_add(session.estimated_chars);
            current.push(session);
        }
        flush(&mut batches, &mut ordinal, &mut current, &mut current_chars);
    }

    Ok(batches)
}

/// Refreshes a batch's view of its project topic tree right before execution so
/// consecutive batches (including long-session windows) see earlier commits.
pub(super) async fn refresh_batch_project_state(
    ctx: &CapabilityExecContext,
    batch: &mut PlannedBatch,
) {
    let (tree_prompt, node_topics) = load_existing_tree_context(ctx, &batch.project_slug).await;
    batch.existing_tree_prompt = tree_prompt;
    batch.existing_node_topics = node_topics;
}

pub(super) async fn load_existing_tree_context(
    ctx: &CapabilityExecContext,
    project_slug: &str,
) -> (String, HashMap<String, String>) {
    let Ok(Some(state)) = ctx.memory().get_project_memory_state(project_slug).await else {
        return ("None yet.".to_string(), HashMap::new());
    };
    if state.topic_trees.is_empty() {
        return ("None yet.".to_string(), HashMap::new());
    }

    let mut topic_ids: Vec<&String> = state.topic_trees.keys().collect();
    topic_ids.sort();
    let mut node_topics = HashMap::new();
    let mut lines = Vec::new();
    lines.push("Topics:".to_string());
    for tid in &topic_ids {
        let tree = &state.topic_trees[*tid];
        let desc = tree
            .description
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|d| format!(" — {d}"))
            .unwrap_or_default();
        lines.push(format!(
            "- topic_id={} name=\"{}\"{}",
            tree.topic_id, tree.topic_name, desc
        ));
        for nid in tree.nodes.keys() {
            node_topics.insert(nid.clone(), tree.topic_id.clone());
        }
    }

    let mut active_unexplored = Vec::new();
    for tid in &topic_ids {
        let tree = &state.topic_trees[*tid];
        for node in tree.active_unexplored_nodes() {
            let kind = node.kind.map(|k| k.as_str()).unwrap_or("unspecified");
            let ts = node.turn_started_at.as_deref().unwrap_or("-");
            let ctx_text = node.context.as_deref().unwrap_or("-");
            let (why, next) = node
                .todo
                .as_ref()
                .map(|t| (t.why_pending.as_str(), t.next_step.as_str()))
                .unwrap_or(("-", "-"));
            active_unexplored.push(format!(
                "- id={} topic_id={} kind={} at={} summary=\"{}\" context=\"{}\" why_pending=\"{}\" next_step=\"{}\"",
                node.id, tree.topic_id, kind, ts, node.summary, ctx_text, why, next
            ));
        }
    }
    if !active_unexplored.is_empty() {
        lines.push("\nActive unexplored nodes (open Todos):".to_string());
        lines.extend(active_unexplored);
    }

    let mut completed_anchors = Vec::new();
    for tid in &topic_ids {
        let tree = &state.topic_trees[*tid];
        let mut comp = tree.completed_nodes();
        comp.sort_by(|a, b| {
            let ts_a = a.turn_started_at.as_deref().unwrap_or(&a.updated_at);
            let ts_b = b.turn_started_at.as_deref().unwrap_or(&b.updated_at);
            ts_b.cmp(ts_a).then_with(|| b.id.cmp(&a.id))
        });
        for node in comp.into_iter().take(MAX_COMPLETED_ANCHORS_PER_TOPIC) {
            let kind = node.kind.map(|k| k.as_str()).unwrap_or("unspecified");
            completed_anchors.push(format!(
                "- id={} topic_id={} kind={} summary=\"{}\"",
                node.id, tree.topic_id, kind, node.summary
            ));
        }
    }
    if !completed_anchors.is_empty() {
        lines.push("\nRecent completed milestone anchors (up to 3 per topic):".to_string());
        lines.extend(completed_anchors);
    }

    (lines.join("\n"), node_topics)
}

//! Read-time Skill mention resolution and dynamic Markdown link projection (#534 / #537).
//!
//! Hydrates `ConversationTurnDetail.resolved_skill_mentions` exclusively for
//! visible main-session records without touching stored `conversation_turn_qa` text.

use std::collections::BTreeMap;

use asset_core::contracts::skill_invocation_ports::{
    ResolvedSkillInvocation, SkillInvocationFact, SkillInvocationResolutionStatus,
    TrackedSkillCatalogPort,
};
use asset_core::contracts::{AppError, AppResult};
use sqlx::SqlitePool;

use crate::model::id::parse_canonical_session_id_parts;
use crate::model::{ConversationSessionDetail, ConversationTurnDetail};
use crate::records::skill_attribution::{
    resolve_unique_raw_paths_blocking, TrackedSkillCatalogIndex,
};
use crate::storage::skill_invocations::{
    is_turn_eligible_for_skill_invocations, list_session_skill_invocations_for_turns_sqlx,
    list_session_skill_invocations_sqlx, load_session_adapter_and_visibility_sqlx,
};

const TURN_SCOPED_INVOCATION_LIMIT: usize = 32;

/// Hydrates resolved Skill mentions across every eligible turn of a visible main session.
pub(crate) async fn hydrate_session_detail_skill_mentions(
    pool: &SqlitePool,
    tracked_skills: &dyn TrackedSkillCatalogPort,
    detail: &mut ConversationSessionDetail,
) -> AppResult<()> {
    if !detail.session.user_visible || detail.turns.is_empty() {
        return Ok(());
    }
    hydrate_turn_details_for_session(
        pool,
        tracked_skills,
        &detail.session.id,
        &detail.session.adapter_id,
        detail.session.user_visible,
        &mut detail.turns,
    )
    .await
}

/// Hydrates resolved Skill mentions for one or more turn details belonging to `session_id`.
pub(crate) async fn hydrate_turn_details_skill_mentions(
    pool: &SqlitePool,
    tracked_skills: &dyn TrackedSkillCatalogPort,
    session_id: &str,
    turns: &mut [ConversationTurnDetail],
) -> AppResult<()> {
    if turns.is_empty() {
        return Ok(());
    }
    let Some((sid_bytes, _)) = parse_canonical_session_id_parts(session_id) else {
        return Ok(());
    };
    let Some((adapter_id, user_visible)) =
        load_session_adapter_and_visibility_sqlx(pool, sid_bytes)
            .await
            .map_err(AppError::external)?
    else {
        return Ok(());
    };
    if !user_visible {
        return Ok(());
    }
    hydrate_turn_details_for_session(pool, tracked_skills, session_id, &adapter_id, true, turns)
        .await
}

async fn hydrate_turn_details_for_session(
    pool: &SqlitePool,
    tracked_skills: &dyn TrackedSkillCatalogPort,
    session_id: &str,
    adapter_id: &str,
    session_user_visible: bool,
    turns: &mut [ConversationTurnDetail],
) -> AppResult<()> {
    if !session_user_visible || turns.is_empty() {
        return Ok(());
    }
    let raw_invocations = if turns.len() <= TURN_SCOPED_INVOCATION_LIMIT {
        let mut turn_indices: Vec<i64> =
            turns.iter().map(|detail| detail.turn.turn_index).collect();
        turn_indices.sort_unstable();
        turn_indices.dedup();
        list_session_skill_invocations_for_turns_sqlx(pool, session_id, &turn_indices)
            .await
            .map_err(AppError::external)?
    } else {
        list_session_skill_invocations_sqlx(pool, session_id)
            .await
            .map_err(AppError::external)?
    };
    if raw_invocations.is_empty() {
        return Ok(());
    }

    let snapshot = tracked_skills.load_tracked_skill_catalog().await?;
    let catalog_index = TrackedSkillCatalogIndex::from_snapshot(&snapshot);
    let resolved_paths = resolve_unique_raw_paths_blocking(
        raw_invocations
            .iter()
            .filter_map(|inv| inv.raw_skill_path.as_deref()),
    )
    .await?;
    let mut by_turn: BTreeMap<i64, Vec<ResolvedSkillInvocation>> = BTreeMap::new();

    for inv in raw_invocations {
        let path_info = inv
            .raw_skill_path
            .as_deref()
            .map(str::trim)
            .filter(|raw| !raw.is_empty())
            .and_then(|raw| resolved_paths.get(raw));
        let attribution = catalog_index.resolve_skill_invocation_with_path(
            &SkillInvocationFact {
                skill_slug: inv.skill_slug.clone(),
                adapter_id: adapter_id.to_string(),
                raw_skill_path: inv.raw_skill_path.clone(),
            },
            path_info,
        );
        if attribution.status == SkillInvocationResolutionStatus::Unmatched {
            continue;
        }
        let resolved = attribution.resolved.as_ref();
        by_turn
            .entry(inv.turn_index)
            .or_default()
            .push(ResolvedSkillInvocation {
                turn_index: inv.turn_index,
                occurrence_index: inv.occurrence_index,
                char_start: inv.char_start,
                char_end: inv.char_end,
                skill_slug: inv.skill_slug,
                syntax_kind: inv.syntax_kind,
                raw_token: inv.raw_token,
                raw_skill_path: inv.raw_skill_path,
                status: attribution.status,
                skill_id: resolved.map(|c| c.skill_id.clone()),
                skill_name: resolved.map(|c| c.skill_name.clone()),
                source_id: resolved.map(|c| c.source_id.clone()),
                source_name: resolved.map(|c| c.source_name.clone()),
                origin_type: resolved.map(|c| c.origin_type.clone()),
                display_path: resolved.map(|c| c.display_path.clone()),
                git_remote_url: resolved.and_then(|c| c.git_remote_url.clone()),
                candidates: attribution.candidates,
            });
    }

    for turn_detail in turns {
        let eligible = is_turn_eligible_for_skill_invocations(
            session_user_visible,
            turn_detail.turn.prompt_kind.as_deref(),
            turn_detail.turn.turn_kind.as_deref(),
        );
        if !eligible {
            turn_detail.resolved_skill_mentions.clear();
            continue;
        }
        if let Some(items) = by_turn.remove(&turn_detail.turn.turn_index) {
            turn_detail.resolved_skill_mentions = items;
        }
    }
    Ok(())
}

/// Converts a UTF-16 code unit offset in `text` to a UTF-8 byte index.
fn utf16_offset_to_byte_index(text: &str, target_utf16: usize) -> Option<usize> {
    let mut utf16_pos = 0usize;
    if target_utf16 == 0 {
        return Some(0);
    }
    for (byte_idx, ch) in text.char_indices() {
        if utf16_pos == target_utf16 {
            return Some(byte_idx);
        }
        utf16_pos += ch.len_utf16();
        if utf16_pos == target_utf16 {
            return Some(byte_idx + ch.len_utf8());
        }
        if utf16_pos > target_utf16 {
            return None;
        }
    }
    None
}

/// Projects resolved inline Skill mentions into Markdown `[token](display_path)` links
/// without altering the underlying prompt stored in SQLite.
pub(crate) fn render_prompt_with_resolved_skill_links(
    prompt: &str,
    mentions: &[ResolvedSkillInvocation],
) -> String {
    let mut replacements: Vec<(usize, usize, String)> = Vec::new();
    for mention in mentions {
        if mention.status != SkillInvocationResolutionStatus::Resolved {
            continue;
        }
        let Some(display_path) = mention
            .display_path
            .as_deref()
            .map(str::trim)
            .filter(|path| !path.is_empty())
        else {
            continue;
        };
        let (Some(start_u16), Some(end_u16)) = (mention.char_start, mention.char_end) else {
            continue;
        };
        if start_u16 < 0 || end_u16 <= start_u16 {
            continue;
        }
        let (Some(start_byte), Some(end_byte)) = (
            utf16_offset_to_byte_index(prompt, start_u16 as usize),
            utf16_offset_to_byte_index(prompt, end_u16 as usize),
        ) else {
            continue;
        };
        if start_byte >= end_byte || end_byte > prompt.len() {
            continue;
        }
        let token = &prompt[start_byte..end_byte];
        let destination = if display_path
            .chars()
            .any(|ch| ch.is_whitespace() || ch == '(' || ch == ')')
        {
            format!("<{display_path}>")
        } else {
            display_path.to_string()
        };
        replacements.push((start_byte, end_byte, format!("[{token}]({destination})")));
    }

    if replacements.is_empty() {
        return prompt.to_string();
    }

    // Apply from right to left while skipping any overlapping spans.
    replacements.sort_by(|left, right| right.0.cmp(&left.0).then_with(|| right.1.cmp(&left.1)));
    let mut out = prompt.to_string();
    let mut last_start = out.len();
    for (start_byte, end_byte, replacement) in replacements {
        if end_byte > last_start {
            continue;
        }
        out.replace_range(start_byte..end_byte, &replacement);
        last_start = start_byte;
    }
    out
}

#[cfg(test)]
#[path = "skill_mentions_tests.rs"]
mod tests;

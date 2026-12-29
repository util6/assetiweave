//! Zero-AI backlog statistics and per-project preview grouped by folded canonical project slug.

use std::collections::BTreeMap;

use asset_core::contracts::AppResult;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::unprocessed_sessions::{UnprocessedSessionScanParams, UNPROCESSED_SCAN_CAP};
use crate::model::project_path_to_slug;
use crate::service::MemoryService;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct MemoryBacklogSessionPreview {
    pub session_id: String,
    pub short_id: String,
    pub title: String,
    pub adapter_id: String,
    pub turn_count: u32,
    pub current_watermark: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct MemoryBacklogProjectSummary {
    pub project_slug: String,
    pub project_title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_path: Option<String>,
    pub pending_session_count: usize,
    pub pending_turn_count: u32,
    pub sessions: Vec<MemoryBacklogSessionPreview>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct MemoryCognitionBacklogView {
    pub total_pending_sessions: usize,
    pub total_pending_projects: usize,
    pub projects: Vec<MemoryBacklogProjectSummary>,
}

fn friendly_project_title(project_path: Option<&str>, fallback_slug: &str) -> String {
    if let Some(raw) = project_path {
        let trimmed = raw.trim().trim_end_matches(['/', '\\']);
        if !trimmed.is_empty() {
            if let Some(name) = trimmed
                .rsplit(['/', '\\'])
                .next()
                .filter(|segment| !segment.is_empty() && *segment != "~")
            {
                return name.to_string();
            }
        }
    }
    fallback_slug.to_string()
}

impl MemoryService {
    /// Returns a zero-LLM, zero-write preview of unprocessed sessions grouped by folded project slug.
    pub async fn get_memory_cognition_backlog(
        &self,
        project_slug: Option<&str>,
    ) -> AppResult<MemoryCognitionBacklogView> {
        let filter_slug = project_slug
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|raw| {
                if raw.contains('/') || raw.contains('\\') {
                    project_path_to_slug(raw)
                } else {
                    raw.to_string()
                }
            });

        let candidates = self
            .list_unprocessed_memory_candidates(UnprocessedSessionScanParams {
                limit: UNPROCESSED_SCAN_CAP,
                offset: 0,
                ..Default::default()
            })
            .await?;

        let mut grouped: BTreeMap<String, (Option<String>, Vec<MemoryBacklogSessionPreview>)> =
            BTreeMap::new();
        for candidate in candidates {
            if let Some(ref target) = filter_slug {
                if &candidate.canonical_project_slug != target {
                    continue;
                }
            }
            let turn_count = candidate.item.turn_count as u32;
            let short_id = asset_core::contracts::id_fragment::conversation_id_fragment(
                &candidate.item.session.id,
            );
            let title = if candidate.item.session.title.trim().is_empty() {
                "(untitled)".to_string()
            } else {
                candidate.item.session.title
            };
            let entry = grouped
                .entry(candidate.canonical_project_slug)
                .or_insert_with(|| (candidate.canonical_project_path.clone(), Vec::new()));
            if entry.0.is_none() && candidate.canonical_project_path.is_some() {
                entry.0 = candidate.canonical_project_path;
            }
            entry.1.push(MemoryBacklogSessionPreview {
                session_id: candidate.item.session.id,
                short_id,
                title,
                adapter_id: candidate.item.session.adapter_id,
                turn_count,
                current_watermark: candidate.current_watermark,
                updated_at: candidate.item.session.updated_at,
            });
        }

        let mut projects: Vec<MemoryBacklogProjectSummary> = grouped
            .into_iter()
            .map(|(slug, (path, sessions))| {
                let pending_session_count = sessions.len();
                let pending_turn_count = sessions
                    .iter()
                    .map(|s| s.turn_count.saturating_sub(s.current_watermark))
                    .sum();
                let project_title = friendly_project_title(path.as_deref(), &slug);
                MemoryBacklogProjectSummary {
                    project_slug: slug,
                    project_title,
                    project_path: path,
                    pending_session_count,
                    pending_turn_count,
                    sessions,
                }
            })
            .collect();

        projects.sort_by(|a, b| {
            b.pending_session_count
                .cmp(&a.pending_session_count)
                .then_with(|| a.project_slug.cmp(&b.project_slug))
        });

        let total_pending_sessions = projects.iter().map(|p| p.pending_session_count).sum();
        let total_pending_projects = projects.len();

        Ok(MemoryCognitionBacklogView {
            total_pending_sessions,
            total_pending_projects,
            projects,
        })
    }
}

#[cfg(test)]
#[path = "backlog_tests.rs"]
mod tests;

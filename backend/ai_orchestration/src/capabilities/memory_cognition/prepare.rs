//! Batch preparation and L1->L2/L3 read-only prompt construction for `memory.cognition`.

use std::collections::{BTreeMap, HashMap, HashSet};

use asset_core::contracts::AppResult;
use conversations::ConversationSessionListParams;
use memory::{project_path_to_slug, UnprocessedSessionScanParams};

use super::{MemoryCognitionInput, DEFAULT_MAX_SESSIONS_PER_BATCH};
use crate::engine::CapabilityExecContext;

const MAX_SCAN_SESSIONS: usize = 500;

pub(super) const MEMORY_COGNITION_SYSTEM_PROMPT: &str = "\
You are AssetIWeave's bounded memory cognition engine.
Use ONLY the allowlisted read-only CLI commands to drill down progressively from L1 outlines to L2/L3 details and exact cards when needed:
- conversation list --no-sync [--project <path>] [--limit <n>]
- conversation outline <session_id> --layer outline|process|detail
- conversation card get <card_id>
- conversation search --query <query> [--limit <n>]
- memory state get --project <slug>
Never attempt write commands or shell chaining.

Return strict JSON ONLY matching:
{
  \"commits\": [
    {
      \"session_id\": \"<exact session id from this batch>\",
      \"topic_id\": \"<specific-kebab-case-topic, NEVER 'general'>\",
      \"topic_name\": \"<concise topic label>\",
      \"parent_node_id\": \"<optional existing node id>\",
      \"parent_new_status\": \"<optional: completed|dismissed>\",
      \"status\": \"completed|unexplored|dismissed\",
      \"turn_index\": 1,
      \"summary\": \"<concise single-line technical conclusion>\",
      \"unexplored_branches\": [{ \"turn_index\": 1, \"summary\": \"<optional open branch>\" }]
    }
  ],
  \"skipped_sessions\": [
    { \"session_id\": \"<exact session id from this batch>\", \"reason\": \"<no-signal rationale>\" }
  ]
}
Every session in the batch MUST be covered in either `commits` or `skipped_sessions`.";

#[derive(Clone, Debug)]
pub(super) struct PlannedSession {
    pub(super) session_id: String,
    pub(super) short_id: String,
    pub(super) title: String,
    pub(super) turn_count: u32,
}

#[derive(Clone, Debug)]
pub(crate) struct PlannedBatch {
    pub(super) ordinal: usize,
    pub(super) batch_key: String,
    pub(super) project_slug: String,
    pub(super) existing_topics_summary: String,
    pub(super) existing_node_ids: HashSet<String>,
    pub(super) sessions: Vec<PlannedSession>,
}

impl PlannedBatch {
    pub(super) fn session_id_set(&self) -> HashSet<String> {
        self.sessions.iter().map(|s| s.session_id.clone()).collect()
    }

    pub(super) fn session_turn_counts(&self) -> HashMap<String, u32> {
        self.sessions
            .iter()
            .map(|s| (s.session_id.clone(), s.turn_count))
            .collect()
    }

    pub(super) fn find_session(&self, session_id: &str) -> Option<&PlannedSession> {
        self.sessions.iter().find(|s| s.session_id == session_id)
    }
}

pub(super) async fn plan_batches(
    ctx: &CapabilityExecContext,
    input: &MemoryCognitionInput,
) -> AppResult<Vec<PlannedBatch>> {
    let filter_slug = input
        .project_slug
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(project_path_to_slug);
    let batch_size = input
        .max_sessions_per_batch
        .unwrap_or(DEFAULT_MAX_SESSIONS_PER_BATCH)
        .clamp(1, 20);

    let unprocessed = ctx
        .memory()
        .list_unprocessed_conversation_sessions(UnprocessedSessionScanParams {
            list: ConversationSessionListParams {
                adapter_id: None,
                source_id: None,
                query: None,
                limit: None,
                offset: None,
                project_path: None,
                since: None,
                until: None,
                window: None,
                range: None,
                parent_session_id: None,
                order_asc: true,
                model_tag_ids: None,
                skill_ids: None,
            },
            limit: MAX_SCAN_SESSIONS,
            offset: 0,
        })
        .await?;

    let mut grouped: BTreeMap<String, Vec<PlannedSession>> = BTreeMap::new();
    for item in unprocessed {
        let slug = project_path_to_slug(item.session.project_path.as_deref().unwrap_or(""));
        if let Some(ref target) = filter_slug {
            if &slug != target {
                continue;
            }
        }
        let short_id =
            asset_core::contracts::id_fragment::conversation_id_fragment(&item.session.id);
        let title = if item.session.title.trim().is_empty() {
            "(untitled)".to_string()
        } else {
            item.session.title.clone()
        };
        grouped.entry(slug).or_default().push(PlannedSession {
            session_id: item.session.id,
            short_id,
            title,
            turn_count: item.turn_count as u32,
        });
    }

    let mut batches = Vec::new();
    let mut ordinal = 0usize;
    for (project_slug, sessions) in grouped {
        let (existing_topics_summary, existing_node_ids) =
            load_existing_topics_summary(ctx, &project_slug).await;
        for chunk in sessions.chunks(batch_size) {
            let batch_key = format!("batch-{ordinal}-{project_slug}");
            batches.push(PlannedBatch {
                ordinal,
                batch_key,
                project_slug: project_slug.clone(),
                existing_topics_summary: existing_topics_summary.clone(),
                existing_node_ids: existing_node_ids.clone(),
                sessions: chunk.to_vec(),
            });
            ordinal += 1;
        }
    }
    Ok(batches)
}

async fn load_existing_topics_summary(
    ctx: &CapabilityExecContext,
    project_slug: &str,
) -> (String, HashSet<String>) {
    let Ok(Some(state)) = ctx.memory().get_project_memory_state(project_slug).await else {
        return ("None yet.".to_string(), HashSet::new());
    };
    if state.topic_trees.is_empty() {
        return ("None yet.".to_string(), HashSet::new());
    }
    let mut lines = Vec::new();
    let mut node_ids = HashSet::new();
    for tree in state.topic_trees.values() {
        lines.push(format!(
            "- {} ({}): {} nodes",
            tree.topic_id,
            tree.topic_name,
            tree.nodes.len()
        ));
        for node_id in tree.nodes.keys() {
            node_ids.insert(node_id.clone());
        }
    }
    lines.sort();
    (lines.join("\n"), node_ids)
}

pub(super) fn build_batch_prompt(batch: &PlannedBatch) -> String {
    let mut out = format!(
        "Project slug: {}\nBatch key: {}\n\nExisting topic trees:\n{}\n\nSessions to analyze (L1 overview; drill down with read-only conversation outline/card/block commands before concluding):\n",
        batch.project_slug, batch.batch_key, batch.existing_topics_summary
    );
    for s in &batch.sessions {
        out.push_str(&format!(
            "- session_id={} short_id={} turns={} title={}\n",
            s.session_id, s.short_id, s.turn_count, s.title
        ));
    }
    out
}

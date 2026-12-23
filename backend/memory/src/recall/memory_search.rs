use crate::model::{MemoryRecallSearchHit, MemoryRecallSearchResult, MemoryRecordKind};
use crate::params::MemoryRecallSearchParams;
use std::collections::{BTreeMap, BTreeSet};

use super::memory_search_matching::*;
use crate::service::MemoryService;
use asset_core::contracts::{AppError, AppResult};
use conversations::ConversationSearchParams;

const RECALL_SEARCH_CANDIDATE_LIMIT: usize = 32;
const RECALL_SEARCH_MAX_LIMIT: usize = 128;

impl MemoryService {
    pub async fn search_memory_recall(
        &self,
        params: MemoryRecallSearchParams,
    ) -> AppResult<MemoryRecallSearchResult> {
        match tokio::time::timeout(
            std::time::Duration::from_secs(10),
            self.search_memory_recall_inner(params),
        )
        .await
        {
            Ok(result) => result,
            Err(_) => Err(AppError::Timeout(
                "Memory recall search timed out after 10s".to_string(),
            )),
        }
    }

    async fn search_memory_recall_inner(
        &self,
        params: MemoryRecallSearchParams,
    ) -> AppResult<MemoryRecallSearchResult> {
        validate_recall_search_params(&params)?;
        let query = params.query.trim().to_string();
        let limit = params.limit.unwrap_or(24).clamp(1, RECALL_SEARCH_MAX_LIMIT);
        let candidate_limit = limit.clamp(20, RECALL_SEARCH_CANDIDATE_LIMIT);

        let mut hits = BTreeMap::<String, MemoryRecallSearchHit>::new();
        let mut lexical_backends = BTreeSet::new();

        for (record_kind, label) in [
            (MemoryRecordKind::Session, "session"),
            (MemoryRecordKind::Web, "web"),
        ] {
            if record_kind == MemoryRecordKind::Web && params.scope.project_path.is_some() {
                continue;
            }
            let result = self
                .conversations
                .search_conversation_records(ConversationSearchParams {
                    record_kind: Some(label.to_string()),
                    adapter_id: params.scope.app_id.clone(),
                    source_id: params.scope.source_id.clone(),
                    project_path: params.scope.project_path.clone(),
                    query: query.clone(),
                    content_types: Vec::new(),
                    card_kinds: Vec::new(),
                    semantic_roles: Vec::new(),
                    include_prompts: None,
                    include_cards: None,
                    include_answers: None,
                    since: params.since.clone(),
                    until: params.until.clone(),
                    timeline: false,
                    limit: Some(candidate_limit),
                    offset: Some(0),
                    search_options: None,
                })
                .await?;

            if result.hits.is_empty() {
                continue;
            }
            lexical_backends.insert(result.backend);

            // Batch keep only real, recallable sessions: existing (`missing = 0`),
            // not the recall adapter's own output, and user-visible. History is
            // returned regardless of whether its adapter is currently enabled in
            // `plugin_enablements`: enablement gates new syncs, never the corpus
            // that has already been imported.
            let session_ids = result
                .hits
                .iter()
                .map(|hit| hit.session.session.id.clone())
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect::<Vec<_>>();

            let valid_session_ids =
                crate::recall::memory_recall_query_repo::filter_valid_recall_sessions_sqlx(
                    self.kernel.pool(),
                    record_kind,
                    &session_ids,
                )
                .await
                .map_err(AppError::Store)?;

            let candidate_hits: Vec<_> = result
                .hits
                .into_iter()
                .filter(|hit| valid_session_ids.contains(&hit.session.session.id))
                .collect();

            if candidate_hits.is_empty() {
                continue;
            }

            // Batch filter by hints (file, command, error) if present
            let has_hints =
                params.file.is_some() || params.command.is_some() || params.error.is_some();
            let matching_turn_ids = if has_hints {
                let candidate_turn_ids = candidate_hits
                    .iter()
                    .map(|h| h.turn_id.clone())
                    .collect::<BTreeSet<_>>()
                    .into_iter()
                    .collect::<Vec<_>>();
                let parts =
                    crate::recall::memory_recall_query_repo::load_recall_parts_for_turns_sqlx(
                        self.kernel.pool(),
                        record_kind,
                        &candidate_turn_ids,
                    )
                    .await
                    .map_err(AppError::Store)?;

                let mut parts_by_turn = BTreeMap::<
                    String,
                    Vec<crate::recall::memory_recall_query_repo::RecallPartFacts>,
                >::new();
                for part in parts {
                    parts_by_turn
                        .entry(part.turn_id.clone())
                        .or_default()
                        .push(part);
                }
                let mut matched = BTreeSet::new();
                for (turn_id, turn_parts) in parts_by_turn {
                    if part_facts_match_search_hints(&turn_parts, &params) {
                        matched.insert(turn_id);
                    }
                }
                Some(matched)
            } else {
                None
            };

            for hit in candidate_hits {
                if let Some(ref matched_ids) = matching_turn_ids {
                    if !matched_ids.contains(&hit.turn_id) {
                        continue;
                    }
                }

                let key = recall_locator_key(
                    record_kind,
                    &hit.session.session.id,
                    &hit.turn_id,
                    hit.part_id.as_deref(),
                    &hit.block_id,
                );

                merge_recall_search_hit(
                    &mut hits,
                    key,
                    MemoryRecallSearchHit {
                        record_kind,
                        source_id: hit.session.session.source_id,
                        session_id: hit.session.session.id,
                        session_title: hit.session.session.title,
                        project_path: hit.session.session.project_path,
                        turn_id: hit.turn_id,
                        turn_index: i64::try_from(hit.turn_index).unwrap_or(0),
                        part_id: hit.part_id,
                        block_id: hit.block_id,
                        card_type: hit.card_type.as_str().to_string(),
                        snippet: hit.snippet,
                        lexical_score: hit.score as u64,
                        semantic_score: 0,
                        score: (hit.score as u64).saturating_mul(RECALL_LEXICAL_WEIGHT),
                        sources: vec!["tantivy_bm25".to_string()],
                    },
                );
            }
        }

        let mut hits = hits.into_values().collect::<Vec<_>>();
        hits.sort_by(|left, right| {
            right
                .score
                .cmp(&left.score)
                .then_with(|| left.record_kind.as_str().cmp(right.record_kind.as_str()))
                .then_with(|| left.session_id.cmp(&right.session_id))
                .then_with(|| left.turn_id.cmp(&right.turn_id))
                .then_with(|| left.block_id.cmp(&right.block_id))
        });
        let total_count = hits.len();
        let offset = params.offset.unwrap_or(0);
        let hits = hits.into_iter().skip(offset).take(limit).collect();
        let backend = match lexical_backends.into_iter().collect::<Vec<_>>().as_slice() {
            [] => "tantivy_bm25".to_string(),
            backends => format!("tantivy_bm25({})", backends.join("+")),
        };

        Ok(MemoryRecallSearchResult {
            query,
            backend,
            total_count,
            hits,
        })
    }
}

#[cfg(test)]
#[path = "memory_search_tests.rs"]
mod tests;

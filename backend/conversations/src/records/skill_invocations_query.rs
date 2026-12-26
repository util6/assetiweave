//! Read-time Skill invocation aggregation, reverse turn lookup, and Session-list filter planning
//! (#534 / #539).
//!
//! All counts strictly deduplicate by `(session_id, turn_index)` across visible non-missing
//! main sessions and eligible human prompt turns, reusing [`TrackedSkillCatalogIndex`].

use std::collections::{BTreeMap, BTreeSet, HashMap};

use asset_core::contracts::id_fragment::SESSION_SHORT_ID_BASE_LEN;
use asset_core::contracts::skill_invocation_ports::{
    SkillInvocationCountEntry, SkillInvocationFact, SkillInvocationResolutionStatus,
    SkillInvocationStatsPort, SkillInvocationStatsSummary, TrackedSkillCatalogPort,
    TrackedSkillCatalogSnapshot,
};
use asset_core::contracts::{AppError, AppResult};
use asset_core::host::symlink_path::normalize_remapping_key;
use asset_core::runtime::KernelRuntime;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;
use std::sync::Arc;

use crate::model::id::{derive_conversation_turn_id, format_canonical_session_id, SessionIdBytes};
use crate::model::ConversationRecordKind;
use crate::params::{
    ConversationSkillInvocationOverviewParams, ConversationSkillInvocationSessionsParams,
};
use crate::records::skill_attribution::{
    format_tracked_skill_display_path, resolve_unique_raw_paths_blocking, TrackedSkillCatalogIndex,
};
use crate::service::ConversationsService;
use crate::storage::resolve_unique_short_ids_for_table_sqlx;
use crate::storage::skill_invocations::{
    list_visible_human_skill_invocation_facts_sqlx, load_turn_prompt_previews_sqlx,
};

const MAX_PROMPT_PREVIEW_CHARS: usize = 220;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ConversationSkillInvocationSummary {
    pub skill_id: String,
    pub skill_name: String,
    pub slug: String,
    pub source_id: String,
    pub source_name: String,
    pub origin_type: String,
    pub display_path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub git_remote_url: Option<String>,
    /// Deduplicated `(session_id, turn_index)` count attributed cleanly (`Resolved`) to this Skill.
    pub turn_count: i64,
    /// Distinct visible main session count attributed cleanly (`Resolved`) to this Skill.
    pub session_count: i64,
    /// Deduplicated turns where this Skill is one of the candidates of `AmbiguousMultiSource`.
    pub ambiguous_turn_count: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_invoked_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ConversationSkillNeedsRemappingItem {
    pub raw_path_key: String,
    pub raw_skill_path: String,
    pub skill_slug: String,
    pub turn_count: i64,
    pub session_count: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_invoked_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ConversationSkillInvocationOverview {
    pub skills: Vec<ConversationSkillInvocationSummary>,
    pub needs_remapping: Vec<ConversationSkillNeedsRemappingItem>,
    pub total_turn_invocations: i64,
    pub total_invoked_skills: usize,
    pub total_needs_remapping: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ConversationSkillInvocationTurnHit {
    pub turn_id: String,
    pub turn_index: i64,
    pub prompt_preview: String,
    pub mention_count: i64,
    pub attribution_status: SkillInvocationResolutionStatus,
    pub started_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub raw_skill_path: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ConversationSkillInvocationSessionHit {
    pub session_id: String,
    pub short_id: String,
    pub title: String,
    pub adapter_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_path: Option<String>,
    pub updated_at: String,
    pub turn_count: i64,
    pub matched_turns: Vec<ConversationSkillInvocationTurnHit>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ConversationSkillInvocationSessionsPage {
    pub items: Vec<ConversationSkillInvocationSessionHit>,
    pub total_sessions: usize,
    pub has_more: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_offset: Option<usize>,
}

fn empty_sessions_page(total_sessions: usize) -> ConversationSkillInvocationSessionsPage {
    ConversationSkillInvocationSessionsPage {
        items: Vec::new(),
        total_sessions,
        has_more: false,
        next_offset: None,
    }
}

fn touch_latest_timestamp(slot: &mut Option<String>, ts: &str) {
    if slot.as_deref().is_none_or(|current| ts > current) {
        *slot = Some(ts.to_string());
    }
}

#[derive(Debug, Default)]
struct SkillAccumulator {
    resolved_turns: BTreeSet<(SessionIdBytes, i64)>,
    resolved_sessions: BTreeSet<SessionIdBytes>,
    ambiguous_turns: BTreeSet<(SessionIdBytes, i64)>,
    last_invoked_at: Option<String>,
}

#[derive(Debug, Default)]
struct RemappingAccumulator {
    raw_skill_path: String,
    skill_slug: String,
    turns: BTreeSet<(SessionIdBytes, i64)>,
    sessions: BTreeSet<SessionIdBytes>,
    last_invoked_at: Option<String>,
}

#[derive(Debug, Clone)]
pub(crate) struct SessionListSkillPlan {
    pub skill_slugs: Vec<String>,
    pub session_ids: Vec<SessionIdBytes>,
}

fn truncate_preview(raw: &str) -> String {
    let trimmed = raw.trim().replace(['\r', '\n'], " ");
    let collapsed = trimmed.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.chars().count() <= MAX_PROMPT_PREVIEW_CHARS {
        return collapsed;
    }
    let prefix: String = collapsed.chars().take(MAX_PROMPT_PREVIEW_CHARS).collect();
    format!("{prefix}…")
}

/// Resolves `params.skill_ids` into both normalized slugs (for native SQL `EXISTS`) and exact
/// attributed session IDs (so duplicate slugs across repos or disabled local paths never leak).
pub(crate) async fn prepare_session_list_skill_plan(
    pool: &SqlitePool,
    tracked_skills: &dyn TrackedSkillCatalogPort,
    raw_skill_ids: Option<&[String]>,
) -> AppResult<Option<SessionListSkillPlan>> {
    let Some(ids) = raw_skill_ids else {
        return Ok(None);
    };
    let wanted_ids: BTreeSet<String> = ids
        .iter()
        .map(|id| id.trim().to_string())
        .filter(|id| !id.is_empty())
        .collect();
    if wanted_ids.is_empty() {
        return Ok(None);
    }

    let snapshot = tracked_skills.load_tracked_skill_catalog().await?;
    let mut slug_set: BTreeSet<String> = BTreeSet::new();
    for skill in &snapshot.skills {
        if wanted_ids.contains(&skill.skill_id) {
            let slug = skill.slug.trim().to_ascii_lowercase();
            if !slug.is_empty() {
                slug_set.insert(slug);
            }
        }
    }
    if slug_set.is_empty() {
        return Ok(Some(SessionListSkillPlan {
            skill_slugs: Vec::new(),
            session_ids: Vec::new(),
        }));
    }

    let skill_slugs: Vec<String> = slug_set.into_iter().collect();
    let facts = list_visible_human_skill_invocation_facts_sqlx(pool, Some(&skill_slugs))
        .await
        .map_err(AppError::external)?;
    let index = TrackedSkillCatalogIndex::from_snapshot(&snapshot);
    let resolved_paths = resolve_unique_raw_paths_blocking(
        facts
            .iter()
            .filter_map(|fact| fact.raw_skill_path.as_deref()),
    )
    .await?;
    let mut matched_sessions: BTreeSet<SessionIdBytes> = BTreeSet::new();

    for fact in facts {
        let path_info = fact
            .raw_skill_path
            .as_deref()
            .map(str::trim)
            .filter(|raw| !raw.is_empty())
            .and_then(|raw| resolved_paths.get(raw));
        let attribution = index.resolve_skill_invocation_with_path(
            &SkillInvocationFact {
                skill_slug: fact.skill_slug,
                adapter_id: fact.adapter_id,
                raw_skill_path: fact.raw_skill_path,
            },
            path_info,
        );
        let matches = match attribution.status {
            SkillInvocationResolutionStatus::Resolved => attribution
                .resolved
                .as_ref()
                .is_some_and(|c| wanted_ids.contains(&c.skill_id)),
            SkillInvocationResolutionStatus::AmbiguousMultiSource => attribution
                .candidates
                .iter()
                .any(|c| wanted_ids.contains(&c.skill_id)),
            _ => false,
        };
        if matches {
            matched_sessions.insert(fact.session_id_bytes);
        }
    }

    Ok(Some(SessionListSkillPlan {
        skill_slugs,
        session_ids: matched_sessions.into_iter().collect(),
    }))
}

#[derive(Debug)]
struct SessionAgg {
    session_id: String,
    session_id_bytes: SessionIdBytes,
    title: String,
    adapter_id: String,
    project_path: Option<String>,
    updated_at: String,
    turns: BTreeMap<i64, TurnAgg>,
}

#[derive(Debug)]
struct TurnAgg {
    mention_count: i64,
    attribution_status: SkillInvocationResolutionStatus,
    started_at: String,
    raw_skill_path: Option<String>,
}

fn normalized_filter_query(raw: Option<&str>) -> Option<String> {
    raw.map(str::trim)
        .filter(|q| !q.is_empty())
        .map(|q| q.to_ascii_lowercase())
}

/// Read-only cross-slice adapter implementing [`SkillInvocationStatsPort`] directly over the
/// kernel read pool (avoids any construction cycle between `skills` and `conversations`).
#[derive(Clone)]
pub struct ConversationsSkillInvocationStats {
    kernel: Arc<KernelRuntime>,
}

impl ConversationsSkillInvocationStats {
    pub fn new(kernel: Arc<KernelRuntime>) -> Self {
        Self { kernel }
    }
}

#[async_trait::async_trait]
impl SkillInvocationStatsPort for ConversationsSkillInvocationStats {
    async fn summarize_skill_invocations(
        &self,
        catalog: &TrackedSkillCatalogSnapshot,
    ) -> AppResult<SkillInvocationStatsSummary> {
        let agg = aggregate_skill_invocations_for_snapshot(self.kernel.read_pool(), catalog, false)
            .await?;
        let mut by_skill_id = BTreeMap::new();
        let mut total_invoked_skills = 0usize;
        for skill in &catalog.skills {
            let counts = skill_accumulator_counts(agg.skill_acc.get(&skill.skill_id));
            if counts.is_invoked {
                total_invoked_skills += 1;
            }
            by_skill_id.insert(
                skill.skill_id.clone(),
                SkillInvocationCountEntry {
                    skill_id: skill.skill_id.clone(),
                    turn_count: counts.turn_count,
                    session_count: counts.session_count,
                    ambiguous_turn_count: counts.ambiguous_turn_count,
                    last_invoked_at: counts.last_invoked_at,
                },
            );
        }
        Ok(SkillInvocationStatsSummary {
            by_skill_id,
            total_turn_invocations: agg.global_resolved_turns.len() as i64,
            total_invoked_skills,
        })
    }
}

struct SkillAccumulatorCounts {
    turn_count: i64,
    session_count: i64,
    ambiguous_turn_count: i64,
    last_invoked_at: Option<String>,
    is_invoked: bool,
}

fn skill_accumulator_counts(acc: Option<&SkillAccumulator>) -> SkillAccumulatorCounts {
    let turn_count = acc.map_or(0, |a| a.resolved_turns.len() as i64);
    let session_count = acc.map_or(0, |a| a.resolved_sessions.len() as i64);
    let ambiguous_turn_count = acc.map_or(0, |a| a.ambiguous_turns.len() as i64);
    let last_invoked_at = acc.and_then(|a| a.last_invoked_at.clone());
    SkillAccumulatorCounts {
        turn_count,
        session_count,
        ambiguous_turn_count,
        last_invoked_at,
        is_invoked: turn_count > 0 || ambiguous_turn_count > 0,
    }
}

struct AggregatedSkillInvocations {
    skill_acc: HashMap<String, SkillAccumulator>,
    remap_acc: BTreeMap<String, RemappingAccumulator>,
    global_resolved_turns: BTreeSet<(SessionIdBytes, i64, String)>,
}

async fn aggregate_skill_invocations_for_snapshot(
    pool: &SqlitePool,
    snapshot: &TrackedSkillCatalogSnapshot,
    collect_remappings: bool,
) -> AppResult<AggregatedSkillInvocations> {
    let facts = list_visible_human_skill_invocation_facts_sqlx(pool, None)
        .await
        .map_err(AppError::external)?;
    let index = TrackedSkillCatalogIndex::from_snapshot(snapshot);
    let resolved_paths = resolve_unique_raw_paths_blocking(
        facts
            .iter()
            .filter_map(|fact| fact.raw_skill_path.as_deref()),
    )
    .await?;

    let mut skill_acc: HashMap<String, SkillAccumulator> = HashMap::new();
    let mut remap_acc: BTreeMap<String, RemappingAccumulator> = BTreeMap::new();
    let mut global_resolved_turns: BTreeSet<(SessionIdBytes, i64, String)> = BTreeSet::new();

    for fact in facts {
        let turn_key = (fact.session_id_bytes, fact.turn_index);
        let path_info = fact
            .raw_skill_path
            .as_deref()
            .map(str::trim)
            .filter(|raw| !raw.is_empty())
            .and_then(|raw| resolved_paths.get(raw));
        let attribution = index.resolve_skill_invocation_with_path(
            &SkillInvocationFact {
                skill_slug: fact.skill_slug.clone(),
                adapter_id: fact.adapter_id,
                raw_skill_path: fact.raw_skill_path.clone(),
            },
            path_info,
        );
        match attribution.status {
            SkillInvocationResolutionStatus::Resolved => {
                if let Some(resolved) = attribution.resolved {
                    let entry = skill_acc.entry(resolved.skill_id.clone()).or_default();
                    entry.resolved_turns.insert(turn_key);
                    entry.resolved_sessions.insert(fact.session_id_bytes);
                    touch_latest_timestamp(&mut entry.last_invoked_at, &fact.turn_started_at);
                    global_resolved_turns.insert((
                        fact.session_id_bytes,
                        fact.turn_index,
                        resolved.skill_id,
                    ));
                }
            }
            SkillInvocationResolutionStatus::AmbiguousMultiSource => {
                for candidate in attribution.candidates {
                    let entry = skill_acc.entry(candidate.skill_id).or_default();
                    entry.ambiguous_turns.insert(turn_key);
                    touch_latest_timestamp(&mut entry.last_invoked_at, &fact.turn_started_at);
                }
            }
            SkillInvocationResolutionStatus::NeedsRemapping => {
                if collect_remappings {
                    if let Some(raw_path) = fact.raw_skill_path {
                        let key = normalize_remapping_key(&raw_path);
                        let entry = remap_acc
                            .entry(key)
                            .or_insert_with(|| RemappingAccumulator {
                                raw_skill_path: raw_path.clone(),
                                skill_slug: fact.skill_slug.clone(),
                                ..Default::default()
                            });
                        entry.turns.insert(turn_key);
                        entry.sessions.insert(fact.session_id_bytes);
                        touch_latest_timestamp(&mut entry.last_invoked_at, &fact.turn_started_at);
                    }
                }
            }
            SkillInvocationResolutionStatus::Unmatched => {}
        }
    }

    Ok(AggregatedSkillInvocations {
        skill_acc,
        remap_acc,
        global_resolved_turns,
    })
}

impl ConversationsService {
    pub async fn list_conversation_skill_invocation_overview(
        &self,
        params: ConversationSkillInvocationOverviewParams,
    ) -> AppResult<ConversationSkillInvocationOverview> {
        let pool = self.kernel.read_pool();
        let snapshot = self.tracked_skills.load_tracked_skill_catalog().await?;
        let AggregatedSkillInvocations {
            mut skill_acc,
            remap_acc,
            global_resolved_turns,
        } = aggregate_skill_invocations_for_snapshot(pool, &snapshot, true).await?;

        let needle = normalized_filter_query(params.query.as_deref());
        let filter_mode = params
            .filter
            .as_deref()
            .map(str::trim)
            .unwrap_or("all")
            .to_ascii_lowercase();

        let mut total_invoked_skills = 0usize;
        let mut skills: Vec<ConversationSkillInvocationSummary> = Vec::new();
        for skill in &snapshot.skills {
            let acc = skill_acc.remove(&skill.skill_id);
            let counts = skill_accumulator_counts(acc.as_ref());
            if counts.is_invoked {
                total_invoked_skills += 1;
            }
            let display_path = format_tracked_skill_display_path(skill);
            let git_remote_url = skill
                .git_remote_url
                .as_deref()
                .map(asset_core::host::symlink_path::normalize_git_remote_key)
                .filter(|coord| !coord.is_empty());

            if let Some(ref q) = needle {
                let haystack = format!(
                    "{} {} {} {}",
                    skill.name, skill.slug, skill.source_name, display_path
                )
                .to_ascii_lowercase();
                if !haystack.contains(q.as_str()) {
                    continue;
                }
            }
            let keep_by_filter = match filter_mode.as_str() {
                "invoked" => counts.is_invoked,
                "unused" => !counts.is_invoked,
                "needs_remapping" => false,
                _ => true,
            };
            if !keep_by_filter {
                continue;
            }

            skills.push(ConversationSkillInvocationSummary {
                skill_id: skill.skill_id.clone(),
                skill_name: skill.name.clone(),
                slug: skill.slug.to_ascii_lowercase(),
                source_id: skill.source_id.clone(),
                source_name: skill.source_name.clone(),
                origin_type: skill.origin_type.clone(),
                display_path,
                git_remote_url,
                turn_count: counts.turn_count,
                session_count: counts.session_count,
                ambiguous_turn_count: counts.ambiguous_turn_count,
                last_invoked_at: counts.last_invoked_at,
            });
        }

        skills.sort_by(|left, right| {
            right
                .turn_count
                .cmp(&left.turn_count)
                .then_with(|| right.ambiguous_turn_count.cmp(&left.ambiguous_turn_count))
                .then_with(|| {
                    left.skill_name
                        .to_ascii_lowercase()
                        .cmp(&right.skill_name.to_ascii_lowercase())
                })
                .then_with(|| {
                    left.source_name
                        .to_ascii_lowercase()
                        .cmp(&right.source_name.to_ascii_lowercase())
                })
                .then_with(|| left.skill_id.cmp(&right.skill_id))
        });

        let total_needs_remapping = remap_acc.len();
        let mut needs_remapping: Vec<ConversationSkillNeedsRemappingItem> = remap_acc
            .into_iter()
            .filter_map(|(raw_path_key, acc)| {
                if let Some(ref q) = needle {
                    let hay = format!("{} {} {}", acc.skill_slug, acc.raw_skill_path, raw_path_key)
                        .to_ascii_lowercase();
                    if !hay.contains(q.as_str()) {
                        return None;
                    }
                }
                if filter_mode == "invoked" || filter_mode == "unused" {
                    return None;
                }
                Some(ConversationSkillNeedsRemappingItem {
                    raw_path_key,
                    raw_skill_path: acc.raw_skill_path,
                    skill_slug: acc.skill_slug,
                    turn_count: acc.turns.len() as i64,
                    session_count: acc.sessions.len() as i64,
                    last_invoked_at: acc.last_invoked_at,
                })
            })
            .collect();
        needs_remapping.sort_by(|left, right| {
            right
                .turn_count
                .cmp(&left.turn_count)
                .then_with(|| left.raw_path_key.cmp(&right.raw_path_key))
        });

        Ok(ConversationSkillInvocationOverview {
            skills,
            needs_remapping,
            total_turn_invocations: global_resolved_turns.len() as i64,
            total_invoked_skills,
            total_needs_remapping,
        })
    }

    pub async fn list_conversation_skill_invocation_sessions(
        &self,
        params: ConversationSkillInvocationSessionsParams,
    ) -> AppResult<ConversationSkillInvocationSessionsPage> {
        let wanted_skill_id = params
            .skill_id
            .as_deref()
            .map(str::trim)
            .filter(|v| !v.is_empty());
        let wanted_raw_path_key = params
            .raw_path_key
            .as_deref()
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .map(normalize_remapping_key);
        if wanted_skill_id.is_none() && wanted_raw_path_key.is_none() {
            return Ok(empty_sessions_page(0));
        }

        let pool = self.kernel.read_pool();
        let snapshot = self.tracked_skills.load_tracked_skill_catalog().await?;
        let slug_filter: Option<Vec<String>> = wanted_skill_id.and_then(|skill_id| {
            snapshot
                .skills
                .iter()
                .find(|s| s.skill_id == skill_id)
                .map(|s| vec![s.slug.trim().to_ascii_lowercase()])
        });
        if wanted_skill_id.is_some() && slug_filter.is_none() {
            return Ok(empty_sessions_page(0));
        }

        let facts = list_visible_human_skill_invocation_facts_sqlx(pool, slug_filter.as_deref())
            .await
            .map_err(AppError::external)?;
        let index = TrackedSkillCatalogIndex::from_snapshot(&snapshot);
        let resolved_paths = resolve_unique_raw_paths_blocking(
            facts
                .iter()
                .filter_map(|fact| fact.raw_skill_path.as_deref()),
        )
        .await?;
        let needle = normalized_filter_query(params.query.as_deref());
        let mut sessions_map: HashMap<SessionIdBytes, SessionAgg> = HashMap::new();

        for fact in facts {
            let path_info = fact
                .raw_skill_path
                .as_deref()
                .map(str::trim)
                .filter(|raw| !raw.is_empty())
                .and_then(|raw| resolved_paths.get(raw));
            let attribution = index.resolve_skill_invocation_with_path(
                &SkillInvocationFact {
                    skill_slug: fact.skill_slug.clone(),
                    adapter_id: fact.adapter_id.clone(),
                    raw_skill_path: fact.raw_skill_path.clone(),
                },
                path_info,
            );
            let matched_status = if let Some(skill_id) = wanted_skill_id {
                match attribution.status {
                    SkillInvocationResolutionStatus::Resolved
                        if attribution
                            .resolved
                            .as_ref()
                            .is_some_and(|c| c.skill_id == skill_id) =>
                    {
                        Some(SkillInvocationResolutionStatus::Resolved)
                    }
                    SkillInvocationResolutionStatus::AmbiguousMultiSource
                        if params.include_ambiguous
                            && attribution
                                .candidates
                                .iter()
                                .any(|c| c.skill_id == skill_id) =>
                    {
                        Some(SkillInvocationResolutionStatus::AmbiguousMultiSource)
                    }
                    _ => None,
                }
            } else if let Some(ref target_key) = wanted_raw_path_key {
                if attribution.status == SkillInvocationResolutionStatus::NeedsRemapping {
                    let matches_key = fact
                        .raw_skill_path
                        .as_deref()
                        .is_some_and(|raw| normalize_remapping_key(raw) == *target_key);
                    matches_key.then_some(SkillInvocationResolutionStatus::NeedsRemapping)
                } else {
                    None
                }
            } else {
                None
            };
            let Some(status) = matched_status else {
                continue;
            };

            if let Some(ref q) = needle {
                let hay = format!(
                    "{} {} {}",
                    fact.session_title,
                    fact.project_path.as_deref().unwrap_or_default(),
                    fact.adapter_id
                )
                .to_ascii_lowercase();
                if !hay.contains(q.as_str()) {
                    continue;
                }
            }

            let session_id = format_canonical_session_id(
                ConversationRecordKind::Session,
                &fact.session_id_bytes,
                &fact.id_hash_tail,
            );
            let session_entry = sessions_map
                .entry(fact.session_id_bytes)
                .or_insert_with(|| SessionAgg {
                    session_id,
                    session_id_bytes: fact.session_id_bytes,
                    title: fact.session_title,
                    adapter_id: fact.adapter_id,
                    project_path: fact.project_path,
                    updated_at: fact.session_updated_at,
                    turns: BTreeMap::new(),
                });
            session_entry
                .turns
                .entry(fact.turn_index)
                .and_modify(|turn| {
                    turn.mention_count += 1;
                    if turn.raw_skill_path.is_none() {
                        turn.raw_skill_path = fact.raw_skill_path.clone();
                    }
                })
                .or_insert(TurnAgg {
                    mention_count: 1,
                    attribution_status: status,
                    started_at: fact.turn_started_at,
                    raw_skill_path: fact.raw_skill_path,
                });
        }

        let mut sessions: Vec<SessionAgg> = sessions_map.into_values().collect();
        sessions.sort_by(|left, right| {
            right
                .updated_at
                .cmp(&left.updated_at)
                .then_with(|| left.title.cmp(&right.title))
                .then_with(|| left.session_id.cmp(&right.session_id))
        });

        let total_sessions = sessions.len();
        let limit = params.limit.unwrap_or(50).clamp(1, 200);
        let offset = params.offset.unwrap_or(0);
        let page: Vec<SessionAgg> = sessions.into_iter().skip(offset).take(limit).collect();
        if page.is_empty() {
            return Ok(empty_sessions_page(total_sessions));
        }
        let loaded_end = offset.saturating_add(page.len());
        let has_more = loaded_end < total_sessions;
        let next_offset = has_more.then_some(loaded_end);

        let session_ids: Vec<String> = page.iter().map(|s| s.session_id.clone()).collect();
        let short_map = resolve_unique_short_ids_for_table_sqlx(
            pool,
            "conversation_sessions",
            "conversation-session-",
            &session_ids,
            SESSION_SHORT_ID_BASE_LEN,
        )
        .await?;

        let mut preview_keys: Vec<(SessionIdBytes, i64)> = Vec::new();
        for s in &page {
            for &turn_index in s.turns.keys() {
                preview_keys.push((s.session_id_bytes, turn_index));
            }
        }
        let previews = load_turn_prompt_previews_sqlx(pool, &preview_keys)
            .await
            .map_err(AppError::external)?;

        let items = page
            .into_iter()
            .map(|s| {
                let short_id = short_map.get(&s.session_id).cloned().unwrap_or_else(|| {
                    asset_core::contracts::id_fragment::conversation_id_fragment(&s.session_id)
                });
                let matched_turns: Vec<ConversationSkillInvocationTurnHit> = s
                    .turns
                    .into_iter()
                    .map(|(turn_index, turn)| {
                        let preview = previews
                            .get(&(s.session_id_bytes, turn_index))
                            .map(|p| truncate_preview(p))
                            .unwrap_or_default();
                        ConversationSkillInvocationTurnHit {
                            turn_id: derive_conversation_turn_id(&s.session_id, turn_index),
                            turn_index,
                            prompt_preview: preview,
                            mention_count: turn.mention_count,
                            attribution_status: turn.attribution_status,
                            started_at: turn.started_at,
                            raw_skill_path: turn.raw_skill_path,
                        }
                    })
                    .collect();
                ConversationSkillInvocationSessionHit {
                    session_id: s.session_id,
                    short_id,
                    title: s.title,
                    adapter_id: s.adapter_id,
                    project_path: s.project_path,
                    updated_at: s.updated_at,
                    turn_count: matched_turns.len() as i64,
                    matched_turns,
                }
            })
            .collect();
        Ok(ConversationSkillInvocationSessionsPage {
            items,
            total_sessions,
            has_more,
            next_offset,
        })
    }
}

#[cfg(test)]
#[path = "skill_invocations_query_tests.rs"]
mod tests;

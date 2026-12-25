//! Cross-slice read-only Skill catalog port and pure 3-tier Skill attribution resolver
//! (#534 / #537).
//!
//! `skills` implements [`TrackedSkillCatalogPort`] over enabled `skill_sources`;
//! `conversations` consumes it at read time so write paths stay completely decoupled
//! from the Skill catalog.

use std::collections::HashMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::error::AppResult;
use crate::host::path_utils::display_path_or_original;
use crate::host::symlink_path::{
    normalize_skill_path_key, resolve_real_path_lossy, skill_dir_key_from_path_key,
    ResolvedLocalPath,
};
use crate::runtime::app_registry::normalize_app_kind;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct TrackedSkillDescriptor {
    pub skill_id: String,
    pub slug: String,
    pub name: String,
    pub source_id: String,
    pub source_name: String,
    /// `git_repo` | `system` | `library` | `local_folder` | `app_import`
    pub origin_type: String,
    pub relative_path: String,
    pub stored_path: String,
    pub entry_file: String,
    pub resolved_real_path: Option<String>,
    pub git_remote_url: Option<String>,
    pub mounted_provider_ids: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SkillLocalPathRemappingEntry {
    pub raw_path_key: String,
    pub target_skill_id: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct TrackedSkillCatalogSnapshot {
    pub skills: Vec<TrackedSkillDescriptor>,
    pub remappings: Vec<SkillLocalPathRemappingEntry>,
}

#[async_trait::async_trait]
pub trait TrackedSkillCatalogPort: Send + Sync {
    async fn load_tracked_skill_catalog(&self) -> AppResult<TrackedSkillCatalogSnapshot>;
}

/// Default empty port implementation for isolated slice test harnesses.
#[derive(Debug, Default)]
pub struct NoopTrackedSkillCatalogPort;

#[async_trait::async_trait]
impl TrackedSkillCatalogPort for NoopTrackedSkillCatalogPort {
    async fn load_tracked_skill_catalog(&self) -> AppResult<TrackedSkillCatalogSnapshot> {
        Ok(TrackedSkillCatalogSnapshot::default())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillInvocationFact {
    pub skill_slug: String,
    pub adapter_id: String,
    pub raw_skill_path: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SkillInvocationResolutionStatus {
    Resolved,
    AmbiguousMultiSource,
    NeedsRemapping,
    Unmatched,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ResolvedSkillCandidate {
    pub skill_id: String,
    pub skill_name: String,
    pub slug: String,
    pub source_id: String,
    pub source_name: String,
    pub origin_type: String,
    pub display_path: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ResolvedSkillInvocation {
    pub turn_index: i64,
    pub occurrence_index: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub char_start: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub char_end: Option<i64>,
    pub skill_slug: String,
    pub syntax_kind: String,
    pub raw_token: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub raw_skill_path: Option<String>,
    pub status: SkillInvocationResolutionStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skill_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skill_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin_type: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_path: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub candidates: Vec<ResolvedSkillCandidate>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillAttributionResult {
    pub status: SkillInvocationResolutionStatus,
    pub resolved: Option<ResolvedSkillCandidate>,
    pub candidates: Vec<ResolvedSkillCandidate>,
}

impl SkillAttributionResult {
    fn resolved(candidate: ResolvedSkillCandidate) -> Self {
        Self {
            status: SkillInvocationResolutionStatus::Resolved,
            resolved: Some(candidate),
            candidates: Vec::new(),
        }
    }

    fn ambiguous(mut candidates: Vec<ResolvedSkillCandidate>) -> Self {
        candidates.sort_by(|left, right| {
            left.source_name
                .cmp(&right.source_name)
                .then_with(|| left.skill_id.cmp(&right.skill_id))
        });
        Self {
            status: SkillInvocationResolutionStatus::AmbiguousMultiSource,
            resolved: None,
            candidates,
        }
    }

    fn needs_remapping() -> Self {
        Self {
            status: SkillInvocationResolutionStatus::NeedsRemapping,
            resolved: None,
            candidates: Vec::new(),
        }
    }

    fn unmatched() -> Self {
        Self {
            status: SkillInvocationResolutionStatus::Unmatched,
            resolved: None,
            candidates: Vec::new(),
        }
    }
}

/// Canonicalizes host/adapter/profile identifiers (e.g. `claude-code` -> `claude`).
pub fn canonical_host_provider_id(raw: &str) -> String {
    if let Some(canonical) = normalize_app_kind(raw) {
        return canonical.to_string();
    }
    raw.trim().to_ascii_lowercase().replace('_', "-")
}

/// Formats the human-facing Skill path for pills, popovers, and dynamic Markdown exports.
pub fn format_tracked_skill_display_path(skill: &TrackedSkillDescriptor) -> String {
    let entry_file = if skill.entry_file.trim().is_empty() {
        "SKILL.md"
    } else {
        skill.entry_file.trim()
    };
    if skill.origin_type == "git_repo" {
        let rel = skill
            .relative_path
            .replace('\\', "/")
            .trim_matches('/')
            .to_string();
        if rel.is_empty() {
            return entry_file.to_string();
        }
        let lower_rel = rel.to_ascii_lowercase();
        let lower_entry = entry_file.to_ascii_lowercase();
        if lower_rel == lower_entry || lower_rel.ends_with(&format!("/{lower_entry}")) {
            return rel;
        }
        return format!("{rel}/{entry_file}");
    }

    let base = skill
        .resolved_real_path
        .as_deref()
        .filter(|path| !path.trim().is_empty())
        .unwrap_or(skill.stored_path.as_str());
    let portable = display_path_or_original(base);
    let trimmed = portable.trim_end_matches(['/', '\\']);
    let lower_trimmed = trimmed.to_ascii_lowercase().replace('\\', "/");
    let lower_entry = entry_file.to_ascii_lowercase();
    if lower_trimmed == lower_entry || lower_trimmed.ends_with(&format!("/{lower_entry}")) {
        portable
    } else {
        format!("{trimmed}/{entry_file}")
    }
}

fn to_candidate(skill: &TrackedSkillDescriptor) -> ResolvedSkillCandidate {
    ResolvedSkillCandidate {
        skill_id: skill.skill_id.clone(),
        skill_name: skill.name.clone(),
        slug: skill.slug.to_ascii_lowercase(),
        source_id: skill.source_id.clone(),
        source_name: skill.source_name.clone(),
        origin_type: skill.origin_type.clone(),
        display_path: format_tracked_skill_display_path(skill),
    }
}

fn is_cross_machine_auto_origin(origin_type: &str) -> bool {
    matches!(origin_type, "git_repo" | "system")
}

#[derive(Debug, Default)]
pub struct TrackedSkillCatalogIndex {
    skills: Vec<TrackedSkillDescriptor>,
    by_id: HashMap<String, usize>,
    by_slug: HashMap<String, Vec<usize>>,
    by_path_key: HashMap<String, Vec<usize>>,
    remappings: HashMap<String, String>,
}

impl TrackedSkillCatalogIndex {
    pub fn from_snapshot(snapshot: &TrackedSkillCatalogSnapshot) -> Self {
        let mut index = Self {
            skills: snapshot.skills.clone(),
            ..Default::default()
        };
        for (idx, skill) in index.skills.iter().enumerate() {
            index.by_id.insert(skill.skill_id.clone(), idx);
            let slug = skill.slug.trim().to_ascii_lowercase();
            if !slug.is_empty() {
                index.by_slug.entry(slug).or_default().push(idx);
            }
            for raw_path in [
                Some(skill.stored_path.as_str()),
                skill.resolved_real_path.as_deref(),
            ]
            .into_iter()
            .flatten()
            {
                let key = normalize_skill_path_key(raw_path);
                if key.is_empty() {
                    continue;
                }
                push_unique(&mut index.by_path_key, key.clone(), idx);
                if let Some(dir_key) = skill_dir_key_from_path_key(&key) {
                    push_unique(&mut index.by_path_key, dir_key, idx);
                }
            }
        }
        for remapping in &snapshot.remappings {
            let key = normalize_skill_path_key(&remapping.raw_path_key);
            if !key.is_empty() && index.by_id.contains_key(&remapping.target_skill_id) {
                index
                    .remappings
                    .insert(key.clone(), remapping.target_skill_id.clone());
                if let Some(dir_key) = skill_dir_key_from_path_key(&key) {
                    index
                        .remappings
                        .entry(dir_key)
                        .or_insert_with(|| remapping.target_skill_id.clone());
                }
            }
        }
        index
    }

    pub fn is_empty(&self) -> bool {
        self.skills.is_empty()
    }

    /// Resolves a persisted Skill invocation fact using live host path canonicalization.
    pub fn resolve_skill_invocation(&self, fact: &SkillInvocationFact) -> SkillAttributionResult {
        let resolved_path = fact
            .raw_skill_path
            .as_deref()
            .map(str::trim)
            .filter(|raw| !raw.is_empty())
            .map(resolve_real_path_lossy);
        self.resolve_skill_invocation_with_path(fact, resolved_path.as_ref())
    }

    /// Pure deterministic resolver accepting a pre-resolved local path snapshot.
    pub fn resolve_skill_invocation_with_path(
        &self,
        fact: &SkillInvocationFact,
        resolved_path: Option<&ResolvedLocalPath>,
    ) -> SkillAttributionResult {
        let slug = fact.skill_slug.trim().to_ascii_lowercase();
        let host_provider = canonical_host_provider_id(&fact.adapter_id);

        if let Some(path_info) = resolved_path {
            // 1. Local explicit remapping always wins.
            if let Some(skill) = self.lookup_remapped_skill(path_info) {
                return SkillAttributionResult::resolved(to_candidate(skill));
            }

            if path_info.exists_locally {
                // 2a. Canonical local path (dereferencing symlinks) matches active catalog.
                let mut path_keys = Vec::new();
                if let Some(canonical) = path_info.canonical_path.as_deref() {
                    path_keys.push(normalize_skill_path_key(canonical));
                }
                if let Some(canonical_dir) = path_info.canonical_dir.as_deref() {
                    path_keys.push(normalize_skill_path_key(canonical_dir));
                }
                path_keys.push(path_info.normalized_key.clone());
                if let Some(dir_key) = path_info.normalized_dir_key.as_ref() {
                    path_keys.push(dir_key.clone());
                }
                let matched = self.match_indices_by_path_keys(&path_keys);
                if !matched.is_empty() {
                    return self.disambiguate_indices(&matched, &host_provider);
                }
                // Local path exists but does not belong to any active tracked skill:
                // try slug 3-tier attribution before treating it as unmatched.
                return self.resolve_by_slug(&slug, &host_provider, false);
            }

            // 2b. Cross-machine missing path: try exact portable key match first.
            let mut portable_keys = vec![path_info.normalized_key.clone()];
            if let Some(dir_key) = path_info.normalized_dir_key.as_ref() {
                portable_keys.push(dir_key.clone());
            }
            let matched = self.match_indices_by_path_keys(&portable_keys);
            if !matched.is_empty() {
                return self.disambiguate_indices(&matched, &host_provider);
            }
            // Git / builtin system skills auto-map across machines without prompting.
            let auto_result = self.resolve_by_slug(&slug, &host_provider, true);
            if auto_result.status != SkillInvocationResolutionStatus::Unmatched {
                return auto_result;
            }
            return SkillAttributionResult::needs_remapping();
        }

        // 3. No raw path attached: use 3-tier slug attribution across all active tracked skills.
        self.resolve_by_slug(&slug, &host_provider, false)
    }

    fn lookup_remapped_skill(
        &self,
        path_info: &ResolvedLocalPath,
    ) -> Option<&TrackedSkillDescriptor> {
        let mut keys = vec![path_info.normalized_key.as_str()];
        if let Some(dir_key) = path_info.normalized_dir_key.as_deref() {
            keys.push(dir_key);
        }
        for key in keys {
            if let Some(skill_id) = self.remappings.get(key) {
                if let Some(&idx) = self.by_id.get(skill_id) {
                    return self.skills.get(idx);
                }
            }
        }
        None
    }

    fn match_indices_by_path_keys(&self, keys: &[String]) -> Vec<usize> {
        let mut matched = Vec::new();
        for key in keys {
            if key.is_empty() {
                continue;
            }
            if let Some(indices) = self.by_path_key.get(key) {
                for &idx in indices {
                    if !matched.contains(&idx) {
                        matched.push(idx);
                    }
                }
            }
        }
        matched
    }

    fn resolve_by_slug(
        &self,
        slug: &str,
        host_provider: &str,
        auto_origins_only: bool,
    ) -> SkillAttributionResult {
        let Some(indices) = self.by_slug.get(slug) else {
            return SkillAttributionResult::unmatched();
        };
        let filtered: Vec<usize> = indices
            .iter()
            .copied()
            .filter(|&idx| {
                !auto_origins_only || is_cross_machine_auto_origin(&self.skills[idx].origin_type)
            })
            .collect();
        if filtered.is_empty() {
            return SkillAttributionResult::unmatched();
        }
        self.disambiguate_indices(&filtered, host_provider)
    }

    fn disambiguate_indices(
        &self,
        indices: &[usize],
        host_provider: &str,
    ) -> SkillAttributionResult {
        if indices.is_empty() {
            return SkillAttributionResult::unmatched();
        }
        if indices.len() == 1 {
            return SkillAttributionResult::resolved(to_candidate(&self.skills[indices[0]]));
        }

        // Tier 1: uniquely mounted on the conversation's host provider.
        let host_mounted: Vec<usize> = indices
            .iter()
            .copied()
            .filter(|&idx| {
                self.skills[idx]
                    .mounted_provider_ids
                    .iter()
                    .any(|pid| canonical_host_provider_id(pid) == host_provider)
            })
            .collect();
        if host_mounted.len() == 1 {
            return SkillAttributionResult::resolved(to_candidate(&self.skills[host_mounted[0]]));
        }
        if host_mounted.len() > 1 {
            let candidates = host_mounted
                .into_iter()
                .map(|idx| to_candidate(&self.skills[idx]))
                .collect();
            return SkillAttributionResult::ambiguous(candidates);
        }

        // Tier 2: uniquely mounted on any enabled target across this machine.
        let any_mounted: Vec<usize> = indices
            .iter()
            .copied()
            .filter(|&idx| !self.skills[idx].mounted_provider_ids.is_empty())
            .collect();
        if any_mounted.len() == 1 {
            return SkillAttributionResult::resolved(to_candidate(&self.skills[any_mounted[0]]));
        }

        // Tier 3: cannot determine uniquely; expose all candidates without guessing.
        let candidates = indices
            .iter()
            .copied()
            .map(|idx| to_candidate(&self.skills[idx]))
            .collect();
        SkillAttributionResult::ambiguous(candidates)
    }
}

fn push_unique(map: &mut HashMap<String, Vec<usize>>, key: String, value: usize) {
    let entry = map.entry(key).or_default();
    if !entry.contains(&value) {
        entry.push(value);
    }
}

#[cfg(test)]
#[path = "skill_invocation_ports_tests.rs"]
mod tests;

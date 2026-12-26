//! Pure 3-tier Skill attribution and display path formatting (#534 / #537).
//!
//! Lives inside the `conversations` slice so `asset_core::contracts` stays zero-logic.
//! Both read-time turn hydration and future cross-slice aggregation reuse this single index.

use std::collections::{BTreeSet, HashMap};

use asset_core::contracts::skill_invocation_ports::{
    ResolvedSkillCandidate, SkillAttributionResult, SkillInvocationFact,
    SkillInvocationResolutionStatus, TrackedSkillCatalogSnapshot, TrackedSkillDescriptor,
};
use asset_core::contracts::{AppError, AppResult};
use asset_core::host::path_utils::display_path_or_original;
use asset_core::host::symlink_path::{
    normalize_git_remote_key, normalize_remapping_key, normalize_skill_path_key,
    resolve_real_path_lossy, skill_dir_key_from_path_key, ResolvedLocalPath,
};
use asset_core::runtime::app_registry::normalize_app_kind;

fn resolved_result(candidate: ResolvedSkillCandidate) -> SkillAttributionResult {
    SkillAttributionResult {
        status: SkillInvocationResolutionStatus::Resolved,
        resolved: Some(candidate),
        candidates: Vec::new(),
    }
}

fn ambiguous_result(mut candidates: Vec<ResolvedSkillCandidate>) -> SkillAttributionResult {
    candidates.sort_by(|left, right| {
        left.source_name
            .cmp(&right.source_name)
            .then_with(|| left.skill_id.cmp(&right.skill_id))
    });
    SkillAttributionResult {
        status: SkillInvocationResolutionStatus::AmbiguousMultiSource,
        resolved: None,
        candidates,
    }
}

fn needs_remapping_result() -> SkillAttributionResult {
    SkillAttributionResult {
        status: SkillInvocationResolutionStatus::NeedsRemapping,
        resolved: None,
        candidates: Vec::new(),
    }
}

fn unmatched_result() -> SkillAttributionResult {
    SkillAttributionResult {
        status: SkillInvocationResolutionStatus::Unmatched,
        resolved: None,
        candidates: Vec::new(),
    }
}

/// Canonicalizes host/adapter/profile identifiers (e.g. `claude-code` -> `claude`).
pub fn canonical_host_provider_id(raw: &str) -> String {
    if let Some(canonical) = normalize_app_kind(raw) {
        return canonical.to_string();
    }
    raw.trim().to_ascii_lowercase().replace('_', "-")
}

fn is_absolute_entry_file(entry: &str) -> bool {
    let bytes = entry.as_bytes();
    entry.starts_with('/')
        || entry.starts_with('\\')
        || entry.starts_with('~')
        || entry.starts_with('@')
        || (bytes.len() >= 3
            && bytes[0].is_ascii_alphabetic()
            && bytes[1] == b':'
            && (bytes[2] == b'/' || bytes[2] == b'\\'))
}

fn normalize_slashes_trimmed(raw: &str) -> String {
    raw.replace('\\', "/").trim_matches('/').to_string()
}

fn strip_relative_prefix_ci<'a>(entry: &'a str, rel: &str) -> &'a str {
    if rel.is_empty() {
        return entry;
    }
    let lower_entry = entry.to_ascii_lowercase();
    let lower_rel = rel.to_ascii_lowercase();
    let prefix = format!("{lower_rel}/");
    if lower_entry.starts_with(&prefix) {
        entry[prefix.len()..].trim_start_matches('/')
    } else if lower_entry == lower_rel {
        ""
    } else {
        entry
    }
}

fn path_ends_with_entry_ci(base: &str, entry: &str) -> bool {
    let lower_base = base.to_ascii_lowercase();
    let lower_entry = entry.to_ascii_lowercase();
    lower_base == lower_entry || lower_base.ends_with(&format!("/{lower_entry}"))
}

/// Formats the human-facing Skill path for pills, popovers, and dynamic Markdown exports.
///
/// Scanner-produced `entry_file` values are relative to `source.root_path` (e.g.
/// `skills/canvas-design/SKILL.md`), whereas fixtures or single-skill rows may store just
/// `SKILL.md` or an empty string. Handles all forms without duplicating `relative_path`.
pub fn format_tracked_skill_display_path(skill: &TrackedSkillDescriptor) -> String {
    let raw_entry = skill.entry_file.trim();
    let entry_norm = raw_entry.replace('\\', "/");
    if !raw_entry.is_empty() && is_absolute_entry_file(&entry_norm) {
        return display_path_or_original(raw_entry);
    }
    let entry = normalize_slashes_trimmed(if raw_entry.is_empty() {
        "SKILL.md"
    } else {
        raw_entry
    });
    let rel = normalize_slashes_trimmed(&skill.relative_path);

    if skill.origin_type == "git_repo" {
        if rel.is_empty() {
            return entry;
        }
        let lower_entry = entry.to_ascii_lowercase();
        let lower_rel = rel.to_ascii_lowercase();
        if lower_entry == lower_rel || lower_entry.starts_with(&format!("{lower_rel}/")) {
            return entry;
        }
        if path_ends_with_entry_ci(&rel, &entry) {
            return rel;
        }
        return format!("{rel}/{entry}");
    }

    let base = skill
        .resolved_real_path
        .as_deref()
        .filter(|path| !path.trim().is_empty())
        .unwrap_or(skill.stored_path.as_str());
    let portable = display_path_or_original(base);
    let trimmed = portable.trim_end_matches(['/', '\\']);
    let norm_base = trimmed.replace('\\', "/");
    let entry_suffix = strip_relative_prefix_ci(&entry, &rel);
    if entry_suffix.is_empty() {
        return trimmed.to_string();
    }
    if path_ends_with_entry_ci(&norm_base, entry_suffix) {
        portable
    } else {
        format!("{trimmed}/{entry_suffix}")
    }
}

fn format_git_coordinate(raw_url: Option<&str>) -> Option<String> {
    raw_url
        .map(normalize_git_remote_key)
        .filter(|coord| !coord.is_empty())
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
        git_remote_url: format_git_coordinate(skill.git_remote_url.as_deref()),
    }
}

fn is_cross_machine_auto_origin(origin_type: &str) -> bool {
    matches!(origin_type, "git_repo" | "system")
}

/// Deduplicates raw Skill paths and resolves them on a blocking worker thread
/// so async query/hydration paths never invoke filesystem canonicalization inline.
pub(crate) async fn resolve_unique_raw_paths_blocking<'a>(
    raw_paths: impl IntoIterator<Item = &'a str>,
) -> AppResult<HashMap<String, ResolvedLocalPath>> {
    let unique: BTreeSet<String> = raw_paths
        .into_iter()
        .map(str::trim)
        .filter(|path| !path.is_empty())
        .map(str::to_string)
        .collect();
    if unique.is_empty() {
        return Ok(HashMap::new());
    }
    tokio::task::spawn_blocking(move || {
        let mut resolved = HashMap::with_capacity(unique.len());
        for path in unique {
            let info = resolve_real_path_lossy(&path);
            resolved.insert(path, info);
        }
        resolved
    })
    .await
    .map_err(AppError::external)
}

/// Looks up a pre-resolved local path snapshot using the exact same trimmed key
/// normalization as [`resolve_unique_raw_paths_blocking`].
pub(crate) fn lookup_resolved_path<'a>(
    resolved_paths: &'a HashMap<String, ResolvedLocalPath>,
    raw_path: Option<&str>,
) -> Option<&'a ResolvedLocalPath> {
    raw_path
        .map(str::trim)
        .filter(|raw| !raw.is_empty())
        .and_then(|raw| resolved_paths.get(raw))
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
            let key = normalize_remapping_key(&remapping.raw_path_key);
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

    /// Resolves a persisted Skill invocation fact using live host path canonicalization.
    /// Production async paths must use [`resolve_unique_raw_paths_blocking`] plus
    /// [`Self::resolve_skill_invocation_with_path`].
    #[cfg(test)]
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
                return resolved_result(to_candidate(skill));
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
                // Explicit local path exists on disk but does not belong to any active tracked
                // skill (e.g. disabled source or unmanaged folder); never silently mis-attribute.
                return unmatched_result();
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
            return needs_remapping_result();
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
            return unmatched_result();
        };
        let filtered: Vec<usize> = indices
            .iter()
            .copied()
            .filter(|&idx| {
                !auto_origins_only || is_cross_machine_auto_origin(&self.skills[idx].origin_type)
            })
            .collect();
        if filtered.is_empty() {
            return unmatched_result();
        }
        self.disambiguate_indices(&filtered, host_provider)
    }

    fn disambiguate_indices(
        &self,
        indices: &[usize],
        host_provider: &str,
    ) -> SkillAttributionResult {
        if indices.is_empty() {
            return unmatched_result();
        }
        if indices.len() == 1 {
            return resolved_result(to_candidate(&self.skills[indices[0]]));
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
            return resolved_result(to_candidate(&self.skills[host_mounted[0]]));
        }
        if host_mounted.len() > 1 {
            // Multiple copies mounted on the same host: expose all matching candidates.
            let candidates = indices
                .iter()
                .copied()
                .map(|idx| to_candidate(&self.skills[idx]))
                .collect();
            return ambiguous_result(candidates);
        }

        // Tier 2: uniquely mounted on any enabled target across this machine.
        let any_mounted: Vec<usize> = indices
            .iter()
            .copied()
            .filter(|&idx| !self.skills[idx].mounted_provider_ids.is_empty())
            .collect();
        if any_mounted.len() == 1 {
            return resolved_result(to_candidate(&self.skills[any_mounted[0]]));
        }

        // Tier 3: cannot determine uniquely; expose all candidates without guessing.
        let candidates = indices
            .iter()
            .copied()
            .map(|idx| to_candidate(&self.skills[idx]))
            .collect();
        ambiguous_result(candidates)
    }
}

fn push_unique(map: &mut HashMap<String, Vec<usize>>, key: String, value: usize) {
    let entry = map.entry(key).or_default();
    if !entry.contains(&value) {
        entry.push(value);
    }
}

#[cfg(test)]
#[path = "skill_attribution_tests.rs"]
mod tests;

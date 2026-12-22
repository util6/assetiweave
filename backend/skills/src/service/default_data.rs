use crate::domain::{
    AssetKind, ProfileSafety, RuleSet, Source, SourceKind, SourceOrigin, SourceScannerKind,
    TargetProfile,
};
use crate::infra::target_catalog::TargetCatalog;

#[allow(dead_code)]
pub fn is_default_app_profile_id(profile_id: &str) -> bool {
    crate::infra::app_registry::is_default_profile_id(profile_id)
}

pub fn default_sources() -> Vec<Source> {
    let mut sources = vec![crate::domain::system_skill_source(
        "~/.assetiweave/skills/.system".to_string(),
    )];
    let default_skill_root =
        crate::infra::scanner::skill_paths::default_skill_backup_root()
            .and_then(|path| {
                crate::infra::path_utils::normalize_std_path_for_storage(&path)
            })
            .unwrap_or_else(|_| "~/.assetiweave/skills".to_string());
    let candidates = [
        (
            "assetiweave-library-skills",
            "AssetIWeave Skill Backup Library",
            default_skill_root.as_str(),
            vec!["**/SKILL.md"],
            Some(AssetKind::Skill),
            SourceOrigin::AssetiweaveLibrary,
        ),
        (
            "codex-skills",
            "Codex Skills",
            "~/.codex/skills",
            vec!["**/SKILL.md"],
            Some(AssetKind::Skill),
            SourceOrigin::AppTarget,
        ),
        (
            "agents-skills",
            "Agents Skills",
            "~/.agents/skills",
            vec!["**/SKILL.md"],
            Some(AssetKind::Skill),
            SourceOrigin::GitRepo,
        ),
        (
            "project-specs",
            "当前项目 Specs",
            "specs",
            vec!["**/*.md"],
            Some(AssetKind::Rule),
            SourceOrigin::LocalFolder,
        ),
    ];

    for (priority, (id, name, path, includes, default_kind, source_origin)) in
        candidates.into_iter().enumerate()
    {
        sources.push(Source {
            id: id.to_string(),
            name: name.to_string(),
            kind: SourceKind::Local,
            root_path: path.to_string(),
            scanner_kind: if default_kind == Some(AssetKind::Skill) {
                SourceScannerKind::Skill
            } else {
                SourceScannerKind::Rule
            },
            source_origin,
            repo_root: None,
            scan_root: String::new(),
            git_remote_url: None,
            git_branch: None,
            git_commit_sha: None,
            git_last_fetched_at: None,
            git_sync_status: None,
            origin_app_kind: None,
            origin_provider_id: None,
            include_globs: includes.into_iter().map(str::to_string).collect(),
            exclude_globs: if id == "assetiweave-library-skills" {
                vec![
                    "**/.git/**".to_string(),
                    "**/.system/**".to_string(),
                    "**/node_modules/**".to_string(),
                    "**/target/**".to_string(),
                    "**/dist/**".to_string(),
                ]
            } else {
                vec![
                    "**/.git/**".to_string(),
                    "**/node_modules/**".to_string(),
                    "**/target/**".to_string(),
                    "**/dist/**".to_string(),
                ]
            },
            default_kind,
            enabled: true,
            priority: priority as i32 * 10,
            last_scanned_at: None,
            last_scan_status: Some("pending".to_string()),
        });
    }

    sources
}

pub fn active_default_sources() -> Vec<Source> {
    default_sources()
        .into_iter()
        .filter(|source| {
            if source.id == "assetiweave-system-skills" || source.id == "assetiweave-library-skills"
            {
                return true;
            }
            if let Ok(expanded) =
                crate::infra::path_utils::expand_path(&source.root_path)
            {
                expanded.exists()
            } else {
                false
            }
        })
        .collect()
}

pub fn default_profiles_from_catalog(catalog: &TargetCatalog) -> Vec<TargetProfile> {
    default_profiles_from_descriptors(catalog.descriptors())
}

fn default_profiles_from_descriptors(
    descriptors: &[crate::domain::TargetProfileDescriptor],
) -> Vec<TargetProfile> {
    descriptors
        .iter()
        .map(|descriptor| {
            let mut supported_kinds = descriptor
                .default_targets
                .iter()
                .map(|target| target.asset_kind)
                .collect::<Vec<_>>();
            for kind in &descriptor.supported_kinds {
                if !supported_kinds.contains(kind) {
                    supported_kinds.push(*kind);
                }
            }
            TargetProfile {
                id: descriptor.id.clone(),
                name: descriptor.name.clone(),
                app_kind: descriptor.app_kind_compat,
                target_provider_id: descriptor.id.clone(),
                scope: crate::domain::TargetScope::Global,
                workspace_root: None,
                target_paths: descriptor
                    .default_targets
                    .iter()
                    .map(|target| target.path.clone())
                    .collect(),
                display_target_paths: Vec::new(),
                supported_kinds,
                deployment_strategy: descriptor.deployment_strategy,
                manifest_path: descriptor.manifest_path.clone(),
                projection_path: descriptor.projection_path.clone(),
                last_reconciled_at: None,
                last_reconcile_status: None,
                enabled: true,
                include: RuleSet {
                    kinds: vec![AssetKind::Skill, AssetKind::Prompt, AssetKind::Rule],
                    tags: vec![],
                    groups: vec![],
                    sources: vec![],
                    path_patterns: vec![],
                },
                exclude: RuleSet {
                    kinds: vec![AssetKind::Unclassified],
                    tags: vec![],
                    groups: vec![],
                    sources: vec![],
                    path_patterns: vec![],
                },
                safety: ProfileSafety {
                    allow_remove: false,
                    allow_overwrite: false,
                },
            }
        })
        .collect()
}

pub fn default_app_shortcuts() -> Vec<(&'static str, &'static str, &'static str, bool)> {
    let mut shortcuts = crate::infra::app_registry::default_app_shortcuts();
    // The generic "custom" placeholder is intentionally not a brand entry.
    shortcuts.push(("custom", "+", "#8c909f", false));
    shortcuts
}

#[cfg(test)]
#[path = "default_data_tests.rs"]
mod tests;

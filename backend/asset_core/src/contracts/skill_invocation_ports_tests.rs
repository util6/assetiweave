use super::*;

fn skill(
    id: &str,
    slug: &str,
    source_name: &str,
    origin_type: &str,
    relative_path: &str,
    stored_path: &str,
    mounted_provider_ids: &[&str],
) -> TrackedSkillDescriptor {
    TrackedSkillDescriptor {
        skill_id: id.to_string(),
        slug: slug.to_string(),
        name: slug.to_string(),
        source_id: format!("src-{source_name}"),
        source_name: source_name.to_string(),
        origin_type: origin_type.to_string(),
        relative_path: relative_path.to_string(),
        stored_path: stored_path.to_string(),
        entry_file: "SKILL.md".to_string(),
        resolved_real_path: Some(stored_path.to_string()),
        git_remote_url: (origin_type == "git_repo")
            .then(|| format!("https://github.com/util6/{source_name}.git")),
        mounted_provider_ids: mounted_provider_ids
            .iter()
            .map(|id| id.to_string())
            .collect(),
    }
}

#[test]
fn three_tier_slug_disambiguation_handles_host_unique_global_unique_and_ambiguous() {
    let snapshot = TrackedSkillCatalogSnapshot {
        skills: vec![
            skill(
                "s1",
                "tdd",
                "repo-a",
                "git_repo",
                "skills/tdd",
                "/repos/a/skills/tdd/SKILL.md",
                &["claude"],
            ),
            skill(
                "s2",
                "tdd",
                "repo-b",
                "git_repo",
                "skills/tdd",
                "/repos/b/skills/tdd/SKILL.md",
                &[],
            ),
            skill(
                "s3",
                "teach",
                "repo-c",
                "git_repo",
                "teach/SKILL.md",
                "/repos/c/teach/SKILL.md",
                &[],
            ),
            skill(
                "s4",
                "teach",
                "repo-d",
                "git_repo",
                "teach",
                "/repos/d/teach/SKILL.md",
                &[],
            ),
        ],
        remappings: Vec::new(),
    };
    let index = TrackedSkillCatalogIndex::from_snapshot(&snapshot);

    // Tier 1: adapter alias `claude-code` matches mounted provider `claude`.
    let tier1 = index.resolve_skill_invocation_with_path(
        &SkillInvocationFact {
            skill_slug: "tdd".to_string(),
            adapter_id: "claude-code".to_string(),
            raw_skill_path: None,
        },
        None,
    );
    assert_eq!(tier1.status, SkillInvocationResolutionStatus::Resolved);
    assert_eq!(tier1.resolved.as_ref().unwrap().skill_id, "s1");
    assert_eq!(
        tier1.resolved.as_ref().unwrap().display_path,
        "skills/tdd/SKILL.md"
    );

    // Tier 2: codex has no mount, but `s1` is uniquely mounted globally.
    let tier2 = index.resolve_skill_invocation_with_path(
        &SkillInvocationFact {
            skill_slug: "tdd".to_string(),
            adapter_id: "codex".to_string(),
            raw_skill_path: None,
        },
        None,
    );
    assert_eq!(tier2.status, SkillInvocationResolutionStatus::Resolved);
    assert_eq!(tier2.resolved.as_ref().unwrap().skill_id, "s1");

    // Tier 3: neither copy mounted -> AmbiguousMultiSource with stable sorted candidates.
    let tier3 = index.resolve_skill_invocation_with_path(
        &SkillInvocationFact {
            skill_slug: "teach".to_string(),
            adapter_id: "codex".to_string(),
            raw_skill_path: None,
        },
        None,
    );
    assert_eq!(
        tier3.status,
        SkillInvocationResolutionStatus::AmbiguousMultiSource
    );
    assert!(tier3.resolved.is_none());
    assert_eq!(
        tier3
            .candidates
            .iter()
            .map(|c| (c.skill_id.as_str(), c.display_path.as_str()))
            .collect::<Vec<_>>(),
        vec![("s3", "teach/SKILL.md"), ("s4", "teach/SKILL.md")]
    );

    // Unmatched slash command without raw path stays unmatched.
    let unmatched = index.resolve_skill_invocation_with_path(
        &SkillInvocationFact {
            skill_slug: "compact".to_string(),
            adapter_id: "codex".to_string(),
            raw_skill_path: None,
        },
        None,
    );
    assert_eq!(unmatched.status, SkillInvocationResolutionStatus::Unmatched);
}

#[test]
fn missing_cross_machine_paths_auto_map_git_and_system_but_flag_local_for_remapping() {
    let snapshot = TrackedSkillCatalogSnapshot {
        skills: vec![
            skill(
                "git-1",
                "to-spec",
                "team-skills",
                "git_repo",
                "skills/to-spec",
                "/mac/team-skills/skills/to-spec/SKILL.md",
                &[],
            ),
            skill(
                "sys-1",
                "memory-gen",
                "System",
                "system",
                "memory-gen",
                "/mac/.assetiweave/skills/.system/memory-gen/SKILL.md",
                &[],
            ),
            skill(
                "local-1",
                "my-local",
                "Local",
                "local_folder",
                "my-local",
                "/mac/local/my-local/SKILL.md",
                &[],
            ),
        ],
        remappings: vec![SkillLocalPathRemappingEntry {
            raw_path_key: "D:\\old-pc\\remapped\\SKILL.md".to_string(),
            target_skill_id: "local-1".to_string(),
        }],
    };
    let index = TrackedSkillCatalogIndex::from_snapshot(&snapshot);

    // Git skill on another OS auto-maps without remapping.
    let missing_git = ResolvedLocalPath {
        exists_locally: false,
        canonical_path: None,
        canonical_dir: None,
        normalized_key: normalize_skill_path_key(r"D:\win\team-skills\skills\to-spec\SKILL.md"),
        normalized_dir_key: Some(normalize_skill_path_key(
            r"D:\win\team-skills\skills\to-spec",
        )),
    };
    let res_git = index.resolve_skill_invocation_with_path(
        &SkillInvocationFact {
            skill_slug: "to-spec".to_string(),
            adapter_id: "codex".to_string(),
            raw_skill_path: Some(r"D:\win\team-skills\skills\to-spec\SKILL.md".to_string()),
        },
        Some(&missing_git),
    );
    assert_eq!(res_git.status, SkillInvocationResolutionStatus::Resolved);
    assert_eq!(res_git.resolved.unwrap().skill_id, "git-1");

    // Non-git local skill missing on this machine requests remapping.
    let missing_local = ResolvedLocalPath {
        exists_locally: false,
        canonical_path: None,
        canonical_dir: None,
        normalized_key: normalize_skill_path_key(r"D:\other-pc\my-local\SKILL.md"),
        normalized_dir_key: Some(normalize_skill_path_key(r"D:\other-pc\my-local")),
    };
    let res_local = index.resolve_skill_invocation_with_path(
        &SkillInvocationFact {
            skill_slug: "my-local".to_string(),
            adapter_id: "codex".to_string(),
            raw_skill_path: Some(r"D:\other-pc\my-local\SKILL.md".to_string()),
        },
        Some(&missing_local),
    );
    assert_eq!(
        res_local.status,
        SkillInvocationResolutionStatus::NeedsRemapping
    );

    // Explicitly remapped path wins immediately.
    let remapped_path = ResolvedLocalPath {
        exists_locally: false,
        canonical_path: None,
        canonical_dir: None,
        normalized_key: normalize_skill_path_key(r"D:\old-pc\remapped\SKILL.md"),
        normalized_dir_key: Some(normalize_skill_path_key(r"D:\old-pc\remapped")),
    };
    let res_remapped = index.resolve_skill_invocation_with_path(
        &SkillInvocationFact {
            skill_slug: "unknown-slug".to_string(),
            adapter_id: "codex".to_string(),
            raw_skill_path: Some(r"D:\old-pc\remapped\SKILL.md".to_string()),
        },
        Some(&remapped_path),
    );
    assert_eq!(
        res_remapped.status,
        SkillInvocationResolutionStatus::Resolved
    );
    assert_eq!(res_remapped.resolved.unwrap().skill_id, "local-1");
}

#[test]
fn canonical_local_path_match_prefers_exact_source_even_with_duplicate_slug() {
    let snapshot = TrackedSkillCatalogSnapshot {
        skills: vec![
            skill(
                "s1",
                "tdd",
                "repo-a",
                "git_repo",
                "tdd",
                "/repos/a/tdd/SKILL.md",
                &[],
            ),
            skill(
                "s2",
                "tdd",
                "repo-b",
                "git_repo",
                "tdd",
                "/repos/b/tdd/SKILL.md",
                &[],
            ),
        ],
        remappings: Vec::new(),
    };
    let index = TrackedSkillCatalogIndex::from_snapshot(&snapshot);
    let canonical_b = ResolvedLocalPath {
        exists_locally: true,
        canonical_path: Some("/repos/b/tdd/SKILL.md".to_string()),
        canonical_dir: Some("/repos/b/tdd".to_string()),
        normalized_key: normalize_skill_path_key("/Users/alice/.codex/skills/tdd/SKILL.md"),
        normalized_dir_key: Some(normalize_skill_path_key("/Users/alice/.codex/skills/tdd")),
    };
    let resolved = index.resolve_skill_invocation_with_path(
        &SkillInvocationFact {
            skill_slug: "tdd".to_string(),
            adapter_id: "codex".to_string(),
            raw_skill_path: Some("/Users/alice/.codex/skills/tdd/SKILL.md".to_string()),
        },
        Some(&canonical_b),
    );
    assert_eq!(resolved.status, SkillInvocationResolutionStatus::Resolved);
    assert_eq!(resolved.resolved.unwrap().skill_id, "s2");
}

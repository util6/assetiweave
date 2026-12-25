//! 统一引用解析器单测：精确 ID、唯一前缀、source:name、大小写与歧义报错。

use super::*;
use asset_service::skills::{
    AppKind, Asset, AssetFormat, AssetGroup, AssetGroupDetail, AssetGroupMemberOrigin,
    AssetGroupResolvedMember, AssetGroupRules, AssetKind, DeploymentStrategy, ProfileSafety,
    RuleSet, Source, SourceKind, SourceOrigin, SourceScannerKind, TargetProfile,
};

fn source(id: &str, name: &str) -> Source {
    Source {
        id: id.to_string(),
        name: name.to_string(),
        kind: SourceKind::Local,
        root_path: "/tmp/source".to_string(),
        scanner_kind: SourceScannerKind::Skill,
        source_origin: SourceOrigin::LocalFolder,
        repo_root: None,
        scan_root: String::new(),
        git_remote_url: None,
        git_branch: None,
        git_commit_sha: None,
        git_last_fetched_at: None,
        git_sync_status: None,
        origin_app_kind: None,
        origin_provider_id: None,
        include_globs: vec!["**/SKILL.md".to_string()],
        exclude_globs: vec![],
        default_kind: Some(AssetKind::Skill),
        enabled: true,
        priority: 0,
        last_scanned_at: None,
        last_scan_status: None,
    }
}

fn asset(id: &str, source_id: &str, name: &str) -> CatalogAsset {
    CatalogAsset {
        asset: Asset {
            id: id.to_string(),
            source_id: source_id.to_string(),
            slug: name.to_string(),
            name: name.to_string(),
            kind: AssetKind::Skill,
            detector_id: "builtin.skill".to_string(),
            detector_version: 1,
            format: AssetFormat::Directory,
            relative_path: name.to_string(),
            stored_path: format!("~/{name}"),
            entry_file: Some(format!("{name}/SKILL.md")),
            description: Some(format!("{name} description")),
            invocation_mode: Default::default(),
            content_hash: Some("hash".to_string()),
            metadata: Default::default(),
            discovered_at: "2026-01-01T00:00:00Z".to_string(),
            updated_at: "2026-01-01T00:00:00Z".to_string(),
        },
        display_path: format!("~/{name}"),
        repository: None,
        backup_status: None,
        hidden_asset_ids: Vec::new(),
    }
}

fn group(id: &str, name: &str) -> AssetGroupDetail {
    AssetGroupDetail {
        group: AssetGroup {
            id: id.to_string(),
            name: name.to_string(),
            description: None,
            color: "#10b981".to_string(),
            asset_kind: AssetKind::Skill,
            display_icon: None,
            icon_svg: None,
            enabled: true,
            sort_order: 0,
            rules: AssetGroupRules {
                source_ids: vec![],
                relative_path_globs: vec![],
                name_contains: None,
            },
            created_at: "2026-01-01T00:00:00Z".to_string(),
            updated_at: "2026-01-01T00:00:00Z".to_string(),
        },
        members: vec![AssetGroupResolvedMember {
            asset_id: "asset-1".to_string(),
            origin: AssetGroupMemberOrigin::Manual,
        }],
        manual_asset_ids: vec!["asset-1".to_string()],
    }
}

fn profile(id: &str, name: &str, app_kind: Option<AppKind>) -> TargetProfile {
    TargetProfile {
        id: id.to_string(),
        name: name.to_string(),
        app_kind,
        target_provider_id: id.to_string(),
        scope: asset_service::skills::TargetScope::Global,
        workspace_root: None,
        target_paths: vec!["~/.codex/skills".to_string()],
        display_target_paths: vec![],
        supported_kinds: vec![AssetKind::Skill],
        deployment_strategy: DeploymentStrategy::SymlinkToSource,
        manifest_path: None,
        projection_path: None,
        last_reconciled_at: None,
        last_reconcile_status: None,
        enabled: true,
        include: RuleSet {
            kinds: vec![AssetKind::Skill],
            tags: vec![],
            groups: vec![],
            sources: vec![],
            path_patterns: vec![],
        },
        exclude: RuleSet {
            kinds: vec![],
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
}

fn skill_fixtures() -> (Vec<CatalogAsset>, Vec<Source>) {
    (
        vec![
            asset("abcdef0123456789", "src-alpha", "alpha-skill"),
            asset("abcdef0987654321", "src-beta", "beta-skill"),
            asset("deadbeef11111111", "src-alpha", "shared-name"),
            asset("deadbeef22222222", "src-beta", "shared-name"),
            asset("cafebabe33333333", "src-gamma", "Gamma-Skill"),
        ],
        vec![
            source("src-alpha", "Alpha Source"),
            source("src-beta", "Beta Source"),
            source("src-gamma", "Gamma Source"),
        ],
    )
}

#[test]
fn skill_resolves_exact_asset_id() {
    let (assets, sources) = skill_fixtures();
    let resolved =
        resolve_skill_ref(&assets, &sources, "abcdef0123456789").expect("exact id resolves");
    assert_eq!(resolved.asset.asset.name, "alpha-skill");
    assert_eq!(resolved.source_name, "Alpha Source");
}

#[test]
fn skill_resolves_unique_id_prefix_of_six_or_more() {
    let (assets, sources) = skill_fixtures();
    let resolved = resolve_skill_ref(&assets, &sources, "cafeba").expect("6-char prefix resolves");
    assert_eq!(resolved.asset.asset.name, "Gamma-Skill");
}

#[test]
fn skill_short_prefix_is_not_treated_as_id_prefix() {
    let (assets, sources) = skill_fixtures();
    let err = resolve_skill_ref(&assets, &sources, "abcdef").expect_err("must resolve exact");
    // `abcdef` is 6 chars and matches two assets -> ambiguous prefix.
    assert_eq!(err.code, "AMBIGUOUS_SKILL_REF");
    let short_err = resolve_skill_ref(&assets, &sources, "abcde").expect_err("5-char prefix");
    assert_eq!(short_err.code, "SKILL_NOT_FOUND");
}

#[test]
fn skill_ambiguous_prefix_lists_all_candidates() {
    let (assets, sources) = skill_fixtures();
    let err = resolve_skill_ref(&assets, &sources, "abcdef0").expect_err("ambiguous prefix");
    assert_eq!(err.code, "AMBIGUOUS_SKILL_REF");
    assert!(err.message.contains("abcdef0987654321"));
    assert!(err.message.contains("abcdef0123456789"));
    assert!(err.message.contains("Beta Source"));
    assert!(err.message.contains("Alpha Source"));
    let candidates = err.details.expect("details")["candidates"]
        .as_array()
        .cloned()
        .expect("candidates array");
    assert_eq!(candidates.len(), 2);
    // 确定性排序：按 asset_id 升序。
    assert_eq!(candidates[0]["asset_id"], "abcdef0123456789");
    assert_eq!(candidates[1]["asset_id"], "abcdef0987654321");
}

#[test]
fn skill_resolves_source_id_and_case_insensitive_source_name() {
    let (assets, sources) = skill_fixtures();
    let by_id = resolve_skill_ref(&assets, &sources, "src-beta:shared-name").expect("source id");
    assert_eq!(by_id.asset.asset.id, "deadbeef22222222");
    assert_eq!(by_id.source_name, "Beta Source");

    let by_name = resolve_skill_ref(&assets, &sources, "alpha source:shared-name")
        .expect("source name is case-insensitive");
    assert_eq!(by_name.asset.asset.id, "deadbeef11111111");

    let by_ci_skill = resolve_skill_ref(&assets, &sources, "src-gamma:gamma-skill")
        .expect("skill name case-insensitive within source");
    assert_eq!(by_ci_skill.asset.asset.id, "cafebabe33333333");

    let mut colon_sources = sources.clone();
    colon_sources.push(source("src-colon", "GitHub: Mattpocock"));
    let mut colon_assets = assets.clone();
    colon_assets.push(asset("1122334455667788", "src-colon", "tdd"));
    let by_colon_source =
        resolve_skill_ref(&colon_assets, &colon_sources, "GitHub: Mattpocock:tdd")
            .expect("source name containing ':' resolves via rsplit_once");
    assert_eq!(by_colon_source.asset.asset.id, "1122334455667788");
    assert_eq!(by_colon_source.source_name, "GitHub: Mattpocock");
}

#[test]
fn skill_source_name_unknown_reports_source_not_found() {
    let (assets, sources) = skill_fixtures();
    let err = resolve_skill_ref(&assets, &sources, "missing:shared-name").expect_err("no source");
    assert_eq!(err.code, "SOURCE_NOT_FOUND");
}

#[test]
fn skill_source_name_missing_skill_reports_not_found() {
    let (assets, sources) = skill_fixtures();
    let err = resolve_skill_ref(&assets, &sources, "src-alpha:does-not-exist")
        .expect_err("no skill in source");
    assert_eq!(err.code, "SKILL_NOT_FOUND");
    assert!(err.message.contains("does-not-exist"));
    assert!(err.message.contains("Alpha Source"));
}

#[test]
fn skill_resolves_unique_bare_name_case_insensitively() {
    let (assets, sources) = skill_fixtures();
    let resolved = resolve_skill_ref(&assets, &sources, "alpha-skill").expect("exact name");
    assert_eq!(resolved.asset.asset.id, "abcdef0123456789");
    let ci = resolve_skill_ref(&assets, &sources, "GAMMA-SKILL").expect("case-insensitive name");
    assert_eq!(ci.asset.asset.id, "cafebabe33333333");
}

#[test]
fn skill_ambiguous_bare_name_lists_candidates_with_sources() {
    let (assets, sources) = skill_fixtures();
    let err = resolve_skill_ref(&assets, &sources, "shared-name").expect_err("ambiguous name");
    assert_eq!(err.code, "AMBIGUOUS_SKILL_REF");
    assert!(err.message.contains("deadbeef11111111"));
    assert!(err.message.contains("deadbeef22222222"));
    assert!(err.message.contains("Alpha Source"));
    assert!(err.message.contains("Beta Source"));
}

#[test]
fn skill_not_found_is_clear() {
    let (assets, sources) = skill_fixtures();
    let err = resolve_skill_ref(&assets, &sources, "nope").expect_err("not found");
    assert_eq!(err.code, "SKILL_NOT_FOUND");
    assert!(err.message.contains("nope"));
}

#[test]
fn group_resolves_exact_id_then_case_insensitive_unique_name() {
    let groups = vec![
        group("grp-1", "Writing Kit"),
        group("grp-2", "Research Kit"),
    ];
    let by_id = resolve_group_ref(&groups, "grp-2").expect("exact id");
    assert_eq!(by_id.group.name, "Research Kit");
    let by_name = resolve_group_ref(&groups, "writing kit").expect("case-insensitive name");
    assert_eq!(by_name.group.id, "grp-1");
}

#[test]
fn group_ambiguous_name_lists_all_candidates() {
    let groups = vec![group("grp-b", "Duplicate"), group("grp-a", "duplicate")];
    let err = resolve_group_ref(&groups, "DUPLICATE").expect_err("ambiguous group");
    assert_eq!(err.code, "AMBIGUOUS_GROUP_REF");
    assert!(err.message.contains("grp-a"));
    assert!(err.message.contains("grp-b"));
    assert_eq!(
        err.details.expect("details")["candidates"][0]["group_id"],
        "grp-a"
    );
}

#[test]
fn group_not_found_is_clear() {
    let groups = vec![group("grp-1", "Writing Kit")];
    let err = resolve_group_ref(&groups, "missing").expect_err("not found");
    assert_eq!(err.code, "GROUP_NOT_FOUND");
}

#[test]
fn source_resolves_exact_id_then_case_insensitive_unique_name() {
    let sources = vec![
        source("src-1", "Alpha Source"),
        source("src-2", "Beta Source"),
    ];
    let by_id = resolve_source_ref(&sources, "src-2").expect("exact id");
    assert_eq!(by_id.name, "Beta Source");
    let by_name = resolve_source_ref(&sources, "ALPHA SOURCE").expect("case-insensitive name");
    assert_eq!(by_name.id, "src-1");
}

#[test]
fn source_ambiguous_name_lists_all_candidates() {
    let sources = vec![source("src-1", "Same"), source("src-2", "same")];
    let err = resolve_source_ref(&sources, "Same").expect_err("ambiguous source");
    assert_eq!(err.code, "AMBIGUOUS_SOURCE_REF");
    assert!(err.message.contains("src-1"));
    assert!(err.message.contains("src-2"));
}

#[test]
fn source_not_found_is_clear() {
    let sources = vec![source("src-1", "Alpha Source")];
    let err = resolve_source_ref(&sources, "missing").expect_err("not found");
    assert_eq!(err.code, "SOURCE_NOT_FOUND");
}

#[test]
fn profile_resolves_exact_id_app_kind_alias_and_case_insensitive_name() {
    let profiles = vec![
        profile("codex", "Codex", Some(AppKind::Codex)),
        profile("claude", "Claude", Some(AppKind::Claude)),
        profile("team-cursor", "Cursor Team", Some(AppKind::Cursor)),
        profile("custom-dir", "My Custom", Some(AppKind::Custom)),
    ];
    assert_eq!(
        resolve_profile_ref(&profiles, "team-cursor")
            .expect("exact id")
            .id,
        "team-cursor"
    );
    assert_eq!(
        resolve_profile_ref(&profiles, "codex")
            .expect("app_kind")
            .id,
        "codex"
    );
    assert_eq!(
        resolve_profile_ref(&profiles, "CLAUDE")
            .expect("app_kind case-insensitive")
            .id,
        "claude"
    );
    assert_eq!(
        resolve_profile_ref(&profiles, "cursor team")
            .expect("profile name case-insensitive")
            .id,
        "team-cursor"
    );
    assert_eq!(
        resolve_profile_ref(&profiles, "my custom")
            .expect("custom profile name")
            .id,
        "custom-dir"
    );
}

#[test]
fn profile_ambiguous_app_kind_or_name_lists_all_candidates() {
    let profiles = vec![
        profile("codex-a", "Codex A", Some(AppKind::Codex)),
        profile("codex-b", "Codex B", Some(AppKind::Codex)),
    ];
    let err = resolve_profile_ref(&profiles, "codex").expect_err("ambiguous app_kind");
    assert_eq!(err.code, "AMBIGUOUS_PROFILE_REF");
    assert!(err.message.contains("codex-a"));
    assert!(err.message.contains("codex-b"));
    let details = err.details.expect("details");
    assert_eq!(details["candidates"].as_array().unwrap().len(), 2);

    let same_name = vec![
        profile("p-1", "Writer", None),
        profile("p-2", "writer", None),
    ];
    let name_err = resolve_profile_ref(&same_name, "WRITER").expect_err("ambiguous name");
    assert_eq!(name_err.code, "AMBIGUOUS_PROFILE_REF");
}

#[test]
fn profile_not_found_is_clear() {
    let profiles = vec![profile("codex", "Codex", Some(AppKind::Codex))];
    let err = resolve_profile_ref(&profiles, "nope").expect_err("not found");
    assert_eq!(err.code, "PROFILE_NOT_FOUND");
}

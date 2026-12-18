use super::*;
use crate::backend::domain::catalog::{
    Asset, AssetFormat, AssetKind, Source, SourceKind, SourceOrigin, SourceScannerKind,
};

fn fixture_asset(
    id: &str,
    name: &str,
    source_id: &str,
    format: AssetFormat,
    relative_path: &str,
) -> Asset {
    Asset {
        id: id.to_string(),
        source_id: source_id.to_string(),
        slug: name.to_string(),
        name: name.to_string(),
        kind: AssetKind::Skill,
        detector_id: "test".to_string(),
        detector_version: 1,
        format,
        relative_path: relative_path.to_string(),
        stored_path: format!("/tmp/{relative_path}"),
        entry_file: None,
        description: None,
        invocation_mode: Default::default(),
        content_hash: None,
        metadata: Default::default(),
        discovered_at: "2026-01-01T00:00:00Z".to_string(),
        updated_at: "2026-01-01T00:00:00Z".to_string(),
    }
}

fn fixture_source(id: &str, name: &str) -> Source {
    Source {
        id: id.to_string(),
        name: name.to_string(),
        kind: SourceKind::Local,
        root_path: format!("/tmp/{id}"),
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
        include_globs: vec!["**/*".to_string()],
        exclude_globs: Vec::new(),
        default_kind: Some(AssetKind::Skill),
        enabled: true,
        priority: 0,
        last_scanned_at: None,
        last_scan_status: None,
    }
}

#[test]
fn detects_directory_assets_sharing_a_link_name_with_source_details() {
    let assets = [
        fixture_asset(
            "asset-b",
            "same-name",
            "source-b",
            AssetFormat::Directory,
            "b/same",
        ),
        fixture_asset(
            "asset-a",
            "same-name",
            "source-a",
            AssetFormat::Directory,
            "a/same",
        ),
        fixture_asset(
            "asset-c",
            "other-name",
            "source-a",
            AssetFormat::Directory,
            "a/other",
        ),
    ];
    let sources = [
        fixture_source("source-a", "Source A"),
        fixture_source("source-b", "Source B"),
    ];

    let conflicts = detect_asset_name_conflicts(&assets, &sources);

    assert_eq!(conflicts.len(), 1);
    let conflict = &conflicts[0];
    assert_eq!(conflict.link_name, "same-name");
    assert_eq!(
        conflict
            .members
            .iter()
            .map(|member| member.asset_id.as_str())
            .collect::<Vec<_>>(),
        vec!["asset-a", "asset-b"]
    );
    assert_eq!(conflict.members[0].name, "same-name");
    assert_eq!(conflict.members[0].source_id, "source-a");
    assert_eq!(conflict.members[0].source_name, "Source A");
    assert_eq!(conflict.members[1].source_name, "Source B");
}

#[test]
fn repeated_references_to_the_same_asset_are_not_a_conflict() {
    let asset = fixture_asset(
        "asset-a",
        "same-name",
        "source-a",
        AssetFormat::Directory,
        "a/same",
    );

    let conflicts = detect_asset_name_conflicts(&[asset.clone(), asset], &[]);

    assert!(conflicts.is_empty());
}

#[test]
fn file_assets_include_relative_path_extension_in_the_link_name() {
    let assets = [
        fixture_asset(
            "asset-a",
            "same-name",
            "source-a",
            AssetFormat::Markdown,
            "a/one.md",
        ),
        fixture_asset(
            "asset-b",
            "same-name",
            "source-a",
            AssetFormat::Markdown,
            "b/two.md",
        ),
        fixture_asset(
            "asset-c",
            "same-name",
            "source-a",
            AssetFormat::Yaml,
            "c/three.yaml",
        ),
    ];

    let conflicts = detect_asset_name_conflicts(&assets, &[]);

    assert_eq!(conflicts.len(), 1);
    assert_eq!(conflicts[0].link_name, "same-name.md");
    assert_eq!(
        conflicts[0]
            .members
            .iter()
            .map(|member| member.asset_id.as_str())
            .collect::<Vec<_>>(),
        vec!["asset-a", "asset-b"]
    );
}

#[test]
fn ensure_no_asset_name_conflicts_returns_structured_domain_error() {
    let assets = [
        fixture_asset(
            "asset-a",
            "same-name",
            "source-a",
            AssetFormat::Directory,
            "a/same",
        ),
        fixture_asset(
            "asset-b",
            "same-name",
            "source-b",
            AssetFormat::Directory,
            "b/same",
        ),
    ];
    let sources = [
        fixture_source("source-a", "Source A"),
        fixture_source("source-b", "Source B"),
    ];

    let error = ensure_no_asset_name_conflicts(&assets, &sources)
        .expect_err("duplicate link names must be rejected");
    let view = error.view();

    assert_eq!(view.code, ASSET_NAME_CONFLICT_CODE);
    assert!(view.message.contains("same-name"));
    let details = view.details.expect("structured conflict details");
    let conflicts = details["conflicts"]
        .as_array()
        .expect("details carry a conflicts array");
    assert_eq!(conflicts.len(), 1);
    assert_eq!(conflicts[0]["link_name"], "same-name");
    assert_eq!(conflicts[0]["members"][0]["asset_id"], "asset-a");
    assert_eq!(conflicts[0]["members"][0]["source_name"], "Source A");
    assert_eq!(conflicts[0]["members"][1]["asset_id"], "asset-b");
}

#[test]
fn detects_conflicts_using_normalized_slug_even_when_display_names_differ() {
    let mut alpha = fixture_asset(
        "asset-a",
        "Review Skill",
        "source-a",
        AssetFormat::Directory,
        "a/review",
    );
    alpha.slug = "review-skill".to_string();
    let mut beta = fixture_asset(
        "asset-b",
        "review skill!",
        "source-b",
        AssetFormat::Directory,
        "b/review",
    );
    beta.slug = "review-skill".to_string();

    let conflicts = detect_asset_name_conflicts(&[alpha, beta], &[]);
    assert_eq!(conflicts.len(), 1);
    assert_eq!(conflicts[0].link_name, "review-skill");
}

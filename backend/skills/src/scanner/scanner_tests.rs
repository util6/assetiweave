use super::{refresh_recorded_asset, scan_skill_source, scan_source};
use crate::catalog::{
    Asset, AssetFormat, AssetKind, Source, SourceKind, SourceOrigin, SourceScannerKind,
};
use std::fs;
use std::path::{Path, PathBuf};

#[test]
fn refresh_recorded_asset_returns_none_for_deleted_asset() {
    let root = unique_temp_dir("assetiweave-recorded-missing");
    fs::create_dir_all(&root).expect("create source root");
    let source = test_source(&root);
    let asset = test_skill_asset(&root.join("missing-skill"));

    let refreshed =
        refresh_recorded_asset(&source, &asset, "2026-01-01T00:00:00Z").expect("refresh asset");

    fs::remove_dir_all(&root).ok();
    assert!(refreshed.is_none());
}

#[test]
fn refresh_recorded_asset_updates_existing_directory_without_discovery() {
    let root = unique_temp_dir("assetiweave-recorded-existing");
    let recorded_dir = root.join("recorded-skill");
    let new_dir = root.join("new-skill");
    fs::create_dir_all(&recorded_dir).expect("create recorded skill");
    fs::create_dir_all(&new_dir).expect("create new skill");
    fs::write(recorded_dir.join("SKILL.md"), "description: recorded")
        .expect("write recorded skill");
    fs::write(recorded_dir.join("script.sh"), "one").expect("write script");
    fs::write(new_dir.join("SKILL.md"), "description: new").expect("write new skill");

    let source = test_source(&root);
    let mut asset = test_skill_asset(&recorded_dir);
    asset.content_hash = Some("stale".to_string());
    let refreshed =
        refresh_recorded_asset(&source, &asset, "2026-01-01T00:00:00Z").expect("refresh asset");

    fs::remove_dir_all(&root).ok();
    let refreshed = refreshed.expect("recorded asset should remain");
    assert_eq!(refreshed.name, "recorded-skill");
    assert_eq!(refreshed.description.as_deref(), Some("recorded"));
    assert_ne!(refreshed.content_hash, Some("stale".to_string()));
}

#[test]
fn scan_skill_source_finds_nested_skill_directories() {
    let root = unique_temp_dir("assetiweave-scan-nested-skills");
    fs::create_dir_all(root.join("office-utils").join("kitchen")).expect("create nested skill");
    fs::create_dir_all(root.join("codex-token-usage")).expect("create top skill");
    fs::write(
        root.join("office-utils").join("kitchen").join("SKILL.md"),
        "description: kitchen",
    )
    .expect("write nested skill");
    fs::write(
        root.join("codex-token-usage").join("SKILL.md"),
        "description: token usage",
    )
    .expect("write top skill");

    let assets = scan_skill_source(&test_source(&root)).expect("scan skills");

    fs::remove_dir_all(&root).ok();
    let asset_names: Vec<_> = assets.iter().map(|asset| asset.name.as_str()).collect();
    assert_eq!(asset_names, vec!["codex-token-usage", "kitchen"]);
}

#[test]
fn scan_skill_source_keeps_canonical_locale_for_duplicate_skill_names() {
    let root = unique_temp_dir("assetiweave-scan-canonical-skill");
    fs::create_dir_all(root.join("zh-cn").join("learn-project")).expect("create zh skill");
    fs::create_dir_all(root.join("en-us").join("learn-project")).expect("create en skill");
    fs::create_dir_all(
        root.join("en-us")
            .join("office-utils")
            .join("learn-project"),
    )
    .expect("create nested en skill");
    fs::write(
        root.join("zh-cn").join("learn-project").join("SKILL.md"),
        "description: zh",
    )
    .expect("write zh skill");
    fs::write(
        root.join("en-us").join("learn-project").join("SKILL.md"),
        "description: en",
    )
    .expect("write en skill");
    fs::write(
        root.join("en-us")
            .join("office-utils")
            .join("learn-project")
            .join("SKILL.md"),
        "description: nested en",
    )
    .expect("write nested en skill");

    let assets = scan_skill_source(&test_source(&root)).expect("scan skills");

    fs::remove_dir_all(&root).ok();
    assert_eq!(assets.len(), 1);
    assert_eq!(assets[0].name, "learn-project");
    assert_eq!(assets[0].relative_path, "zh-cn/learn-project");
    assert_eq!(assets[0].description.as_deref(), Some("zh"));
}

#[test]
fn scanned_home_assets_store_portable_anchors_instead_of_host_absolute_paths() {
    let home = dirs::home_dir().expect("resolve home directory");
    let root = home.join(format!(".assetiweave-portable-{}", uuid::Uuid::new_v4()));
    let skill_dir = root.join("portable-skill");
    fs::create_dir_all(&skill_dir).expect("create portable skill");
    fs::write(skill_dir.join("SKILL.md"), "description: portable").expect("write skill");

    let assets = scan_skill_source(&test_source(&root)).expect("scan skill source");
    fs::remove_dir_all(&root).ok();

    let home_text = home.to_string_lossy().to_string();
    let asset = assets.first().expect("scanned asset");
    assert!(
        asset.stored_path.starts_with("~/"),
        "home assets must be stored with the portable home anchor, got {}",
        asset.stored_path
    );
    assert!(
        !asset.stored_path.contains(&home_text),
        "stored path must not leak the host absolute home path: {}",
        asset.stored_path
    );
}

#[test]
fn scan_skill_source_parses_descriptions_from_bom_crlf_and_lone_cr_frontmatter() {
    let root = unique_temp_dir("assetiweave-scan-mixed-line-endings");
    let crlf_skill = root.join("alpha-crlf");
    let lone_cr_skill = root.join("beta-lone-cr");
    fs::create_dir_all(&crlf_skill).expect("create CRLF skill");
    fs::create_dir_all(&lone_cr_skill).expect("create lone-CR skill");
    fs::write(
        crlf_skill.join("SKILL.md"),
        "\u{feff}---\r\nname: alpha-crlf\r\ndescription: Alpha CRLF skill\r\n---\r\n# Alpha\r\n",
    )
    .expect("write CRLF skill");
    fs::write(
        lone_cr_skill.join("SKILL.md"),
        "---\rname: beta-lone-cr\rdescription: Beta lone CR skill\r---\r# Beta",
    )
    .expect("write lone-CR skill");

    let assets = scan_skill_source(&test_source(&root)).expect("scan skills with mixed endings");
    fs::remove_dir_all(&root).ok();

    let descriptions: Vec<_> = assets
        .iter()
        .map(|asset| (asset.name.as_str(), asset.description.as_deref()))
        .collect();
    assert_eq!(
        descriptions,
        vec![
            ("alpha-crlf", Some("Alpha CRLF skill")),
            ("beta-lone-cr", Some("Beta lone CR skill")),
        ]
    );
}

#[test]
fn scan_mixed_source_parses_resource_bom_crlf_and_lone_cr_descriptions() {
    let root = unique_temp_dir("assetiweave-scan-mixed-resources");
    let nested = root.join("prompts");
    fs::create_dir_all(&nested).expect("create prompt resource dir");
    fs::write(
        nested.join("prompt-crlf.md"),
        "\u{feff}---\r\nname: prompt-crlf\r\ndescription: CRLF prompt resource\r\n---\r\nBody\r\n",
    )
    .expect("write CRLF prompt");
    fs::write(
        nested.join("prompt-lone-cr.md"),
        "---\rname: prompt-lone-cr\rdescription: Lone CR prompt resource\r---\rBody",
    )
    .expect("write lone-CR prompt");

    let mut source = test_source(&root);
    source.scanner_kind = SourceScannerKind::Mixed;
    source.include_globs = vec!["**/*".to_string()];
    source.default_kind = Some(AssetKind::Prompt);

    let assets = scan_source(&source).expect("scan mixed resources");
    fs::remove_dir_all(&root).ok();

    let descriptions: Vec<_> = assets
        .iter()
        .map(|asset| (asset.name.as_str(), asset.description.as_deref()))
        .collect();
    assert_eq!(
        descriptions,
        vec![
            ("prompt-crlf", Some("CRLF prompt resource")),
            ("prompt-lone-cr", Some("Lone CR prompt resource")),
        ]
    );
}

#[test]
fn scan_skill_source_extracts_invocation_mode_slug_and_budget_metadata() {
    let root = unique_temp_dir("assetiweave-scan-frontmatter-meta");
    let manual_dir = root.join("manual-skill");
    let model_dir = root.join("model-skill");
    fs::create_dir_all(manual_dir.join("scripts")).unwrap();
    fs::create_dir_all(model_dir.join("references")).unwrap();

    let mut long_body = String::from(
        "\u{feff}---\r\nname: manual-skill\r\ndescription: >\r\n  Manual workflow\r\n  multiline summary\r\ndisable-model-invocation: true\r\n---\r\n",
    );
    for idx in 0..805 {
        long_body.push_str(&format!("line {idx}\r\n"));
    }
    fs::write(manual_dir.join("SKILL.md"), &long_body).unwrap();
    fs::write(
        model_dir.join("SKILL.md"),
        "---\nname: model-skill\ndescription: Background helper\ndisable-slash-command: true\n---\n",
    )
    .unwrap();

    let assets = scan_skill_source(&test_source(&root)).expect("scan skills");
    fs::remove_dir_all(&root).ok();

    let manual = assets
        .iter()
        .find(|asset| asset.name == "manual-skill")
        .expect("manual skill scanned");
    assert_eq!(manual.slug, "manual-skill");
    assert_eq!(
        manual.description.as_deref(),
        Some("Manual workflow multiline summary")
    );
    assert_eq!(
        manual.invocation_mode,
        crate::catalog::SkillInvocationMode::ManualOnly
    );
    assert!(manual.metadata.exceeds_line_budget);
    assert!(manual.metadata.has_scripts);
    assert!(!manual.metadata.has_references);

    let model = assets
        .iter()
        .find(|asset| asset.name == "model-skill")
        .expect("model skill scanned");
    assert_eq!(
        model.invocation_mode,
        crate::catalog::SkillInvocationMode::ModelOnly
    );
    assert!(!model.metadata.exceeds_line_budget);
    assert!(!model.metadata.has_scripts);
    assert!(model.metadata.has_references);
}

fn test_source(root: &Path) -> Source {
    Source {
        id: "source-a".to_string(),
        name: "Source A".to_string(),
        kind: SourceKind::Local,
        root_path: root.to_string_lossy().to_string(),
        scanner_kind: SourceScannerKind::Skill,
        source_origin: SourceOrigin::GitRepo,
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

fn test_skill_asset(path: &Path) -> Asset {
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("skill")
        .to_string();
    Asset {
        id: format!("asset-{name}"),
        source_id: "source-a".to_string(),
        slug: name.clone(),
        name: name.clone(),
        kind: AssetKind::Skill,
        detector_id: "legacy.classifier".to_string(),
        detector_version: 1,
        format: AssetFormat::Directory,
        relative_path: name.clone(),
        stored_path: path.to_string_lossy().to_string(),
        entry_file: Some(format!("{name}/SKILL.md")),
        description: None,
        invocation_mode: Default::default(),
        content_hash: None,
        metadata: Default::default(),
        discovered_at: "2026-01-01T00:00:00Z".to_string(),
        updated_at: "2026-01-01T00:00:00Z".to_string(),
    }
}

fn unique_temp_dir(prefix: &str) -> PathBuf {
    std::env::temp_dir().join(format!("{prefix}-{}", uuid::Uuid::new_v4()))
}

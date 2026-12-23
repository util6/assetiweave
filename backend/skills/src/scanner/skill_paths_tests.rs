use crate::catalog::AssetKind;
use crate::mounting::{AppKind, DeploymentStrategy, TargetPathRule, TargetProfileDescriptor};
use crate::scanner::skill_paths::{git_repository_for_path, sanitize_git_remote};
use crate::target_catalog::{detect_target_provider, TargetCatalog};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

#[test]
fn runtime_catalog_drives_target_detection_for_new_provider() {
    let root = unique_temp_dir("assetiweave-target-provider-test");
    let target = root.join("skills");
    let nested = target.join("nested");
    fs::create_dir_all(&nested).expect("create target fixture");
    let catalog = TargetCatalog::from_descriptors(vec![TargetProfileDescriptor {
        id: "fixture-provider".to_string(),
        name: "Fixture Provider".to_string(),
        app_kind_compat: Some(AppKind::Custom),
        default_targets: vec![TargetPathRule {
            asset_kind: AssetKind::Skill,
            path: camino::Utf8Path::from_path(&target)
                .expect("valid utf8 target path")
                .to_string(),
        }],
        supported_kinds: vec![AssetKind::Skill],
        deployment_strategy: DeploymentStrategy::SymlinkToSource,
        supported_strategies: vec![],
        manifest_path: None,
        projection_path: None,
        legacy_paths: vec![],
        icon: None,
    }])
    .expect("fixture target catalog");

    assert_eq!(
        detect_target_provider(&nested, &catalog),
        Some(("fixture-provider".to_string(), Some(AppKind::Custom)))
    );
    fs::remove_dir_all(root).ok();
}

#[test]
fn target_detection_prefers_the_most_specific_matching_rule() {
    let root = unique_temp_dir("assetiweave-target-provider-specificity");
    let broad = root.join("skills");
    let specific = broad.join("nested");
    fs::create_dir_all(&specific).expect("create target fixture");
    let descriptor = |id: &str, path: &Path| TargetProfileDescriptor {
        id: id.to_string(),
        name: id.to_string(),
        app_kind_compat: Some(AppKind::Custom),
        default_targets: vec![TargetPathRule {
            asset_kind: AssetKind::Skill,
            path: camino::Utf8Path::from_path(path)
                .expect("valid utf8 path")
                .to_string(),
        }],
        supported_kinds: vec![AssetKind::Skill],
        deployment_strategy: DeploymentStrategy::SymlinkToSource,
        supported_strategies: vec![],
        manifest_path: None,
        projection_path: None,
        legacy_paths: vec![],
        icon: None,
    };
    let catalog = TargetCatalog::from_descriptors(vec![
        descriptor("broad", &broad),
        descriptor("specific", &specific),
    ])
    .expect("nested target rules are valid");

    assert_eq!(
        detect_target_provider(&specific.join("item"), &catalog),
        Some(("specific".to_string(), Some(AppKind::Custom)))
    );
    fs::remove_dir_all(root).ok();
}

#[test]
fn git_repository_for_path_prefers_the_nearest_nested_repository() {
    let root = unique_temp_dir("assetiweave-git-nested-test");
    let outer_repo = root.join("outer");
    let nested_repo = outer_repo.join("repos").join("nested");
    let nested_skill = nested_repo.join("skills").join("demo");
    fs::create_dir_all(&nested_skill).expect("create nested skill");
    init_git_repo(&outer_repo, "https://example.com/outer.git");
    init_git_repo(&nested_repo, "git@example.com:nested.git");

    let repository = git_repository_for_path(&nested_skill).expect("resolve nested repository");

    assert_eq!(PathBuf::from(repository.root_path), nested_repo);
    assert_eq!(
        repository.remote_url.as_deref(),
        Some("git@example.com:nested.git")
    );
    fs::remove_dir_all(root).ok();
}

#[test]
fn git_repository_for_path_reads_the_source_root_repository() {
    let root = unique_temp_dir("assetiweave-git-root-test");
    let skill = root.join("skills").join("demo");
    fs::create_dir_all(&skill).expect("create skill");
    init_git_repo(&root, "https://example.com/root.git");

    let repository = git_repository_for_path(&skill).expect("resolve source repository");

    assert_eq!(PathBuf::from(repository.root_path), root);
    assert_eq!(
        repository.remote_url.as_deref(),
        Some("https://example.com/root.git")
    );
    fs::remove_dir_all(root).ok();
}

#[test]
fn git_remote_display_removes_embedded_http_credentials() {
    assert_eq!(
        sanitize_git_remote("https://oauth2:secret@example.com/private/repo.git"),
        "https://example.com/private/repo.git"
    );
    assert_eq!(
        sanitize_git_remote("git@github.com:util6/util6-agents.git"),
        "git@github.com:util6/util6-agents.git"
    );
}

fn init_git_repo(path: &PathBuf, remote_url: &str) {
    fs::create_dir_all(path).expect("create repository directory");
    let init = Command::new("git")
        .args(["init", "--quiet"])
        .current_dir(path)
        .status()
        .expect("run git init");
    assert!(init.success());
    let remote = Command::new("git")
        .args(["remote", "add", "origin", remote_url])
        .current_dir(path)
        .status()
        .expect("add git remote");
    assert!(remote.success());
}

fn unique_temp_dir(prefix: &str) -> PathBuf {
    std::env::temp_dir().join(format!("{prefix}-{}", uuid::Uuid::new_v4()))
}

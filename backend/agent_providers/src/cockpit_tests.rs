use std::path::Path;

use agent_contracts::{DriverKind, ProviderInstanceConfig, ProviderInstanceId};
use chrono::Utc;
use serde_json::json;

use super::*;
use crate::{domain::ProviderInstanceRecord, test_support::sandbox_anchors};

fn write_json(path: &Path, value: serde_json::Value) {
    std::fs::create_dir_all(path.parent().expect("parent")).expect("dir");
    std::fs::write(path, serde_json::to_vec_pretty(&value).expect("json")).expect("write");
}

fn fixture(root: &Path) -> CockpitImportPaths {
    let anchors = sandbox_anchors(root);
    let state_dir = root.join("t3-userdata");
    write_json(
        &state_dir.join("settings.json"),
        json!({
            "providerInstances": {
                "codex": {
                    "driver": "codex",
                    "displayName": "Codex Work",
                    "enabled": true,
                    "config": {
                        "authMethod": "oauth",
                        "homePath": anchors.home.join(".codex").to_string_lossy(),
                        "model": "gpt-6-astra"
                    }
                },
                "claudeAgent": {
                    "driver": "claudeAgent",
                    "displayName": "Claude Work",
                    "config": {
                        "authMethod": "oauth",
                        "homePath": anchors.home.join(".claude").to_string_lossy(),
                        "shadowHomePath": anchors.home.join(".claude-shadow").to_string_lossy()
                    }
                },
                "antigravity": {
                    "driver": "antigravity",
                    "displayName": "AG Work",
                    "config": { "authMethod": "oauth-personal" }
                }
            }
        }),
    );

    let cockpit = root.join("cockpit");
    write_json(
        &cockpit.join("codex_accounts.json"),
        json!({"version":"1.0","accounts":[{"id":"acc_one","email":"one@example.com"}]}),
    );
    write_json(
        &cockpit.join("codex_accounts/acc_one.json"),
        json!({"id":"acc_one","email":"one@example.com","auth_mode":"chatgpt","token":"secret"}),
    );
    write_json(
        &cockpit.join("claude_accounts.json"),
        json!({"version":"1.0","accounts":[{"id":"claude_acc","email":"claude@example.com"}]}),
    );
    write_json(
        &cockpit.join("claude_accounts/claude_acc.json"),
        json!({"id":"claude_acc","email":"claude@example.com","auth_mode":"oauth"}),
    );

    CockpitImportPaths::new(Some(cockpit), Some(state_dir))
}

fn existing(id: &str, driver: DriverKind, account: Option<&str>) -> ProviderInstanceRecord {
    let mut config =
        ProviderInstanceConfig::new(ProviderInstanceId::parse(id).expect("id"), driver);
    config.account_identifier = account.map(str::to_string);
    ProviderInstanceRecord::new(config, Utc::now())
}

#[test]
fn discovers_t3_instances_and_cockpit_accounts_without_writing() {
    let dir = tempfile::tempdir().expect("temp dir");
    let paths = fixture(dir.path());
    let settings_path = paths
        .t3_state_dir
        .as_ref()
        .expect("state")
        .join("settings.json");
    let before = std::fs::read_to_string(&settings_path).expect("before");

    let importer = CockpitImporter::new(sandbox_anchors(dir.path()));
    let candidates = importer.discover(&paths).expect("discover");
    assert_eq!(candidates.len(), 5);

    let codex = candidates
        .iter()
        .find(|candidate| candidate.instance_id.as_str() == "codex")
        .expect("codex instance");
    assert_eq!(codex.driver, DriverKind::Codex);
    assert_eq!(
        codex.shared_home_dir.as_ref().map(|p| p.as_str()),
        Some("~/.codex")
    );
    assert_eq!(codex.default_model.as_deref(), Some("gpt-6-astra"));
    assert!(codex.credential.is_none());

    let claude = candidates
        .iter()
        .find(|candidate| candidate.instance_id.as_str() == "claudeAgent")
        .expect("claude instance");
    assert_eq!(claude.driver, DriverKind::Claude);
    assert_eq!(
        claude.isolated_dir.as_ref().map(|p| p.as_str()),
        Some("~/.claude-shadow")
    );

    let account = candidates
        .iter()
        .find(|candidate| candidate.instance_id.as_str() == "acc_one")
        .expect("cockpit account");
    assert_eq!(
        account.account_identifier.as_deref(),
        Some("one@example.com")
    );
    assert!(account.credential.is_some());
    assert!(!format!("{account:?}").contains("secret"));

    let after = std::fs::read_to_string(&settings_path).expect("after");
    assert_eq!(before, after);
}

#[test]
fn dedupes_same_driver_account_across_sources() {
    let dir = tempfile::tempdir().expect("temp dir");
    let paths = fixture(dir.path());
    let settings_path = paths
        .t3_state_dir
        .as_ref()
        .expect("state")
        .join("settings.json");
    let mut settings: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&settings_path).expect("read"))
            .expect("json");
    settings["providerInstances"]["codex"]["config"]["accountIdentifier"] =
        json!("one@example.com");
    std::fs::write(
        &settings_path,
        serde_json::to_vec_pretty(&settings).expect("json"),
    )
    .expect("write");

    let importer = CockpitImporter::new(sandbox_anchors(dir.path()));
    let candidates = importer.discover(&paths).expect("discover");
    let codex: Vec<_> = candidates
        .iter()
        .filter(|candidate| candidate.driver == DriverKind::Codex)
        .collect();
    assert_eq!(codex.len(), 1);
    assert_eq!(codex[0].instance_id.as_str(), "codex");
}

#[test]
fn preview_classifies_new_already_imported_and_conflicts() {
    let dir = tempfile::tempdir().expect("temp dir");
    let paths = fixture(dir.path());
    let importer = CockpitImporter::new(sandbox_anchors(dir.path()));
    let candidates = importer.discover(&paths).expect("discover");

    let existing_records = vec![
        existing("codex", DriverKind::Codex, None),
        existing("claudeAgent", DriverKind::Antigravity, None),
    ];
    let preview = importer.preview(candidates, &existing_records);
    assert_eq!(preview.new_count, 3);
    assert_eq!(preview.already_imported_count, 1);
    assert_eq!(preview.conflict_count, 1);

    let already = preview
        .items
        .iter()
        .find(|item| item.status == CockpitImportItemStatus::AlreadyImported)
        .expect("already");
    assert_eq!(already.instance_id.as_str(), "codex");
    assert!(already
        .message
        .as_deref()
        .unwrap_or_default()
        .contains("already imported"));

    let conflict = preview
        .items
        .iter()
        .find(|item| item.status == CockpitImportItemStatus::Conflict)
        .expect("conflict");
    assert_eq!(conflict.instance_id.as_str(), "claudeAgent");
}

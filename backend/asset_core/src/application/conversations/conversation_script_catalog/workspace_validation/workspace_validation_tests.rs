use super::*;
use crate::backend::application::prelude::*;
use semver::Version;
use uuid::Uuid;

struct Fixture {
    root: PathBuf,
    managed_root: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!("aiw-preflight-{}", Uuid::new_v4()));
        let managed_root = root.join("managed");
        let workspace = root.join("workspace").join("demo");
        fs::create_dir_all(&workspace).expect("create workspace");
        fs::create_dir_all(&managed_root).expect("create managed root");
        Self { root, managed_root }
    }

    fn workspace(&self) -> PathBuf {
        self.root.join("workspace").join("demo")
    }

    fn write(&self, relative: &str, bytes: &str) {
        let path = self.workspace().join(relative);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("create parent dir");
        }
        fs::write(path, bytes).expect("write fixture file");
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

const PACKAGE_MANIFEST: &str = r#"{
  "schema_version": 1,
  "package_id": "com.example.demo",
  "adapter_id": "demo",
  "name": "Demo Adapter",
  "version": "1.0.0",
  "min_core_version": "0.1.0",
  "record_kind": "session",
  "adapter_manifest": "conversation-adapter.json",
  "capabilities": ["probe", "read_session"],
  "runtime": { "protocol": "stdio-ndjson-v1" },
  "changelog": []
}"#;

fn adapter_manifest(extra: &str) -> String {
    format!(
        r#"{{
  "schema_version": 1,
  "id": "demo",
  "name": "Demo Adapter",
  "version": "1.0.0",
  "protocol_version": 1,
  "command": ["adapter.sh"],
  "capabilities": ["probe", "read_session"],
  "input_kinds": ["directory"]{extra}
}}"#
    )
}

fn ready_fixture() -> Fixture {
    let fixture = Fixture::new();
    fixture.write("conversation-adapter-package.json", PACKAGE_MANIFEST);
    fixture.write("conversation-adapter.json", &adapter_manifest(""));
    fixture.write("adapter.sh", "#!/bin/sh\n");
    fixture
}

fn request(fixture: &Fixture) -> WorkspaceValidationRequest<'_> {
    WorkspaceValidationRequest {
        managed_root: &fixture.managed_root,
        enforce_directory_name: true,
    }
}

fn active_package(package_id: &str) -> ConversationAdapterPackage {
    serde_json::from_value(json!({
        "package_id": package_id,
        "adapter_id": "demo",
        "name": "Demo Adapter",
        "version": "0.9.0",
        "record_kind": "session",
        "install_dir": "/tmp/demo",
        "manifest_path": "/tmp/demo/conversation-adapter-package.json",
        "adapter_manifest_path": "/tmp/demo/conversation-adapter.json",
        "runtime_protocol": "stdio-ndjson-v1",
        "runtime_ready": true,
        "origin": "local_directory",
        "source_url": null,
        "git_ref": null,
        "git_commit": null,
        "catalog_url": null,
        "update_policy": "pin_exact",
        "latest_version": null,
        "last_checked_at": null,
        "runtime_gate_status": "ready",
        "runtime_validated_at": null,
        "installed_content_hash": null,
        "trusted_package_hash": null,
        "error_message": null,
        "created_at": "2026-01-01T00:00:00Z",
        "updated_at": "2026-01-01T00:00:00Z"
    }))
    .expect("fixture package")
}

#[test]
fn a_ready_workspace_passes_both_gates_and_resolves_its_managed_dir() {
    let fixture = ready_fixture();

    let workspace = validate_adapter_workspace(&fixture.workspace(), &request(&fixture))
        .expect("workspace must pass");

    assert_eq!(workspace.adapter_id, "demo");
    assert_eq!(workspace.package_id, "com.example.demo");
    assert_eq!(workspace.version, Version::parse("1.0.0").unwrap());
    assert_eq!(workspace.managed_dir, fixture.managed_root.join("demo"));
    assert_eq!(workspace.files.len(), 3);
    assert_eq!(workspace.content_hash.len(), 64);
}

#[test]
fn a_single_adapter_manifest_is_rejected_with_guidance_for_a_complete_package() {
    let fixture = ready_fixture();
    fs::remove_file(
        fixture
            .workspace()
            .join("conversation-adapter-package.json"),
    )
    .expect("remove package manifest");

    let error = validate_adapter_workspace(&fixture.workspace(), &request(&fixture))
        .expect_err("a lone adapter manifest must not pass");

    assert_eq!(error.code(), PACKAGE_INVALID_CODE);
    let message = error.to_string();
    assert!(
        message.contains("conversation-adapter-package.json"),
        "{message}"
    );
    assert!(message.contains("complete package"), "{message}");
}

#[test]
fn a_missing_entry_script_is_rejected() {
    let fixture = ready_fixture();
    fs::remove_file(fixture.workspace().join("adapter.sh")).expect("remove entry script");

    let error = validate_adapter_workspace(&fixture.workspace(), &request(&fixture))
        .expect_err("a package without its entry script must not pass");

    assert_eq!(error.code(), PACKAGE_INVALID_CODE);
    assert!(
        error.to_string().contains("entry script"),
        "unexpected error: {error}"
    );
}

#[test]
fn a_missing_web_plugin_entry_is_rejected() {
    let fixture = ready_fixture();
    fixture.write(
        "conversation-adapter.json",
        &adapter_manifest(
            r#",
  "web_plugin_protocol": 2,
  "web_entry": "web/plugin.mjs""#,
        ),
    );

    let error = validate_adapter_workspace(&fixture.workspace(), &request(&fixture))
        .expect_err("a declared web entry that does not exist must not pass");

    assert_eq!(error.code(), PACKAGE_INVALID_CODE);
    assert!(
        error.to_string().contains("web plugin entry"),
        "unexpected error: {error}"
    );
}

#[test]
fn declaring_a_different_adapter_id_is_rejected() {
    let fixture = ready_fixture();
    fixture.write(
        "conversation-adapter-package.json",
        &PACKAGE_MANIFEST.replace("\"adapter_id\": \"demo\"", "\"adapter_id\": \"other\""),
    );

    let error = validate_adapter_workspace(&fixture.workspace(), &request(&fixture))
        .expect_err("a drifted package adapter_id must not pass");

    assert_eq!(error.code(), PACKAGE_INVALID_CODE);
    assert!(error.to_string().contains("does not match"), "{error}");
}

#[test]
fn mismatched_package_and_adapter_versions_are_rejected() {
    let fixture = ready_fixture();
    fixture.write(
        "conversation-adapter.json",
        &adapter_manifest("").replace("\"version\": \"1.0.0\"", "\"version\": \"1.0.1\""),
    );

    let error = validate_adapter_workspace(&fixture.workspace(), &request(&fixture))
        .expect_err("both manifests must declare the same version");

    assert_eq!(error.code(), PACKAGE_INVALID_CODE);
    assert!(error.to_string().contains("versions must match"), "{error}");
}

#[test]
fn a_non_semver_version_is_rejected() {
    let fixture = ready_fixture();
    fixture.write(
        "conversation-adapter-package.json",
        &PACKAGE_MANIFEST.replace("\"version\": \"1.0.0\"", "\"version\": \"1.0\""),
    );
    fixture.write(
        "conversation-adapter.json",
        &adapter_manifest("").replace("\"version\": \"1.0.0\"", "\"version\": \"1.0\""),
    );

    let error = validate_adapter_workspace(&fixture.workspace(), &request(&fixture))
        .expect_err("a non-SemVer version must not pass");

    assert_eq!(error.code(), PACKAGE_INVALID_CODE);
    assert!(error.to_string().contains("SemVer"), "{error}");
}

#[test]
fn a_package_id_drift_is_rejected_when_the_adapter_is_already_active() {
    let active = active_package("com.example.legacy");

    let error = ensure_package_id_stable("com.example.demo", Some(&active))
        .expect_err("package_id must not drift while upgrading");
    assert_eq!(error.code(), PACKAGE_INVALID_CODE);
    assert!(error.to_string().contains("must not drift"), "{error}");
    assert!(ensure_package_id_stable("com.example.legacy", Some(&active)).is_ok());
    assert!(ensure_package_id_stable("com.example.demo", None).is_ok());
}

#[test]
fn the_directory_name_gate_is_relaxed_for_user_supplied_paths() {
    let fixture = ready_fixture();
    let renamed = fixture.root.join("workspace").join("not-demo");
    fs::rename(fixture.workspace(), &renamed).expect("rename workspace");

    let strict = validate_adapter_workspace(&renamed, &request(&fixture))
        .expect_err("developer mode requires the directory to match the adapter id");
    assert_eq!(strict.code(), PACKAGE_INVALID_CODE);
    assert!(
        strict.to_string().contains("directory must match"),
        "{strict}"
    );

    let relaxed = validate_adapter_workspace(
        &renamed,
        &WorkspaceValidationRequest {
            managed_root: &fixture.managed_root,
            enforce_directory_name: false,
        },
    )
    .expect("user-supplied paths are re-homed by the manifest id");
    assert_eq!(relaxed.adapter_id, "demo");
    assert_eq!(relaxed.managed_dir, fixture.managed_root.join("demo"));
}

#[test]
fn a_managed_runtime_snapshot_is_never_accepted_as_a_workspace() {
    let fixture = ready_fixture();
    let snapshot = fixture
        .managed_root
        .join("packages")
        .join("com.example.demo")
        .join("versions")
        .join("1.0.0-abcdef123456");
    fs::create_dir_all(&snapshot).expect("create snapshot dir");
    for name in [
        "conversation-adapter-package.json",
        "conversation-adapter.json",
        "adapter.sh",
    ] {
        fs::copy(fixture.workspace().join(name), snapshot.join(name)).expect("copy snapshot file");
    }

    let error = validate_adapter_workspace(&snapshot, &request(&fixture))
        .expect_err("an internal snapshot must be rejected");

    assert_eq!(error.code(), PACKAGE_INVALID_CODE);
    assert!(error.to_string().contains("snapshot"), "{error}");
}

#[test]
fn the_version_matrix_covers_every_row() {
    let one = Version::parse("1.0.0").unwrap();
    let older = Version::parse("0.9.0").unwrap();
    let newer = Version::parse("1.0.1").unwrap();

    assert_eq!(
        decide_adapter_upgrade(&one, None, false),
        AdapterUpgradeDecision::Install
    );
    assert_eq!(
        decide_adapter_upgrade(&one, Some(&one), true),
        AdapterUpgradeDecision::Unchanged
    );
    assert_eq!(
        decide_adapter_upgrade(&one, Some(&one), false),
        AdapterUpgradeDecision::VersionNotIncremented
    );
    assert_eq!(
        decide_adapter_upgrade(&older, Some(&one), false),
        AdapterUpgradeDecision::Downgrade
    );
    assert_eq!(
        decide_adapter_upgrade(&newer, Some(&one), false),
        AdapterUpgradeDecision::Upgrade
    );
}

#[test]
fn only_install_and_upgrade_need_to_write() {
    assert!(AdapterUpgradeDecision::Install.writes());
    assert!(AdapterUpgradeDecision::Upgrade.writes());
    assert!(!AdapterUpgradeDecision::Unchanged.writes());
    assert!(!AdapterUpgradeDecision::VersionNotIncremented.writes());
    assert!(!AdapterUpgradeDecision::Downgrade.writes());
}

#[test]
fn new_adapters_need_confirmation_except_for_dry_runs() {
    let candidate = NewAdapterConfirmation {
        adapter_id: "demo",
        package_id: "com.example.demo",
        version: "1.0.0",
        source_dir: Path::new("/tmp/demo"),
    };
    assert!(require_new_adapter_confirmation(true, false, &candidate).is_ok());
    assert!(require_new_adapter_confirmation(false, true, &candidate).is_ok());
    let error = require_new_adapter_confirmation(false, false, &candidate)
        .expect_err("a silent install must be blocked");
    assert_eq!(error.code(), CONFIRMATION_REQUIRED_CODE);
    assert!(error.to_string().contains("com.example.demo"), "{error}");
    assert!(error.to_string().contains("--yes"), "{error}");
}

#[test]
fn version_errors_carry_their_own_codes_and_the_file_diff() {
    let one = Version::parse("1.0.0").unwrap();
    let diff = PackageFileDiff {
        added: vec![PackageFileChange {
            path: "new.mjs".to_string(),
            bytes: Some(4),
            previous_bytes: None,
            delta_bytes: 4,
            sha256: None,
            via_common: false,
        }],
        modified: Vec::new(),
        removed: Vec::new(),
        added_count: 1,
        modified_count: 0,
        removed_count: 0,
        identical: false,
        truncated: false,
        overflow_count: 0,
        summary_limit: PACKAGE_FILE_DIFF_SUMMARY_LIMIT,
    };

    let incremented = version_not_incremented_error("demo", "com.example.demo", &one, &diff);
    assert_eq!(incremented.code(), VERSION_NOT_INCREMENTED_CODE);
    assert!(incremented.to_string().contains("new.mjs"), "{incremented}");
    assert!(
        incremented.to_string().contains("increment `version`"),
        "{incremented}"
    );
    let details = serde_json::to_value(&incremented).expect("serialize error");
    assert_eq!(details["details"]["file_diff"]["added_count"], 1);

    let downgrade = version_downgrade_error(
        "demo",
        "com.example.demo",
        &Version::parse("0.9.0").unwrap(),
        &one,
        None,
    );
    assert_eq!(downgrade.code(), VERSION_DOWNGRADE_CODE);
    assert!(downgrade.to_string().contains("lower than"), "{downgrade}");
}

#[test]
fn missing_snapshot_directory_is_not_trusted_even_when_hash_matches() {
    let fixture = ready_fixture();
    let missing_dir = fixture.managed_root.join("packages").join("missing-rev");
    let mut package = active_package("com.example.demo");
    package.install_dir = missing_dir.to_string_lossy().to_string();
    package.trusted_package_hash = Some("pkg-hash".to_string());

    let adapter = ConversationAdapter {
        id: "demo".to_string(),
        name: "Demo Adapter".to_string(),
        kind: crate::backend::domain::ConversationAdapterKind::External,
        version: "1.0.0".to_string(),
        enabled: true,
        manifest_path: Some(
            missing_dir
                .join("conversation-adapter.json")
                .to_string_lossy()
                .to_string(),
        ),
        executable_path: None,
        content_hash: Some("adapter-hash".to_string()),
        trusted_hash: Some("adapter-hash".to_string()),
        trust_state: crate::backend::domain::ConversationAdapterTrustState::Trusted,
        protocol_version: Some(1),
        capabilities: vec!["probe".to_string(), "read_session".to_string()],
        input_kinds: vec![crate::backend::domain::ConversationSourceKind::Directory],
        card_contract_version: None,
        card_kinds: Vec::new(),
        projection_version: None,
        app_kind: None,
        created_at: "2026-01-01T00:00:00Z".to_string(),
        updated_at: "2026-01-01T00:00:00Z".to_string(),
    };

    assert!(
        !active_runtime_trusts_snapshot(
            Some(&package),
            Some(&adapter),
            "pkg-hash",
            "adapter-hash",
            &missing_dir,
        ),
        "missing snapshot directory must not match via None == None"
    );
}

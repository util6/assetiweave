//! End-to-end managed runtime lifecycle over a mock registry / artifact server.
//!
//! Every case uses a temporary control-plane database and a temporary home, a
//! loopback HTTP registry that also serves the artifact bytes, and a fake host
//! `npx` / `uvx` search path. The public seam is [`ProviderService`]; nothing
//! here reaches into private installer internals.

use std::{
    collections::BTreeMap,
    io::{Cursor, Write},
    path::Path,
    sync::{Arc, Mutex},
};

use agent_contracts::{
    AgentExecutionMode, AgentExecutionPort, AgentExecutionTarget, DriverKind,
    ProviderInstanceConfig, ProviderInstanceId,
};
use plugin_manager::{HostPlatform, PackageRunnerKind, RunnerHost};
use sha2::{Digest, Sha256};

use super::*;
use crate::{
    acp_market::{platform_key, runtime_driver_for_agent},
    domain::{ProviderRuntimeRecord, RuntimeForm, RuntimeSource},
    runtime::{
        BinaryArchiveInstall, CustomRuntimeRegistration, ManagedRuntimeRequest,
        PackageRuntimeInstall,
    },
    test_support::{
        execution_request, sandbox_anchors, FakeAdapter, MockRegistryReply, MockRegistryServer,
    },
};

type BoxedService = (ProviderService, ControlPlanePaths, PathAnchors);

async fn open_service(dir: &Path, runner_host: Option<RunnerHost>) -> BoxedService {
    let paths = ControlPlanePaths::rooted_at(dir.join("home"));
    let anchors = sandbox_anchors(dir);
    let service = ProviderService::open(ProviderServiceOptions {
        paths: Some(paths.clone()),
        anchors: Some(anchors.clone()),
        runner_host,
        manifest_cache_path: Some(dir.join("manifest.json")),
        ..ProviderServiceOptions::default()
    })
    .await
    .expect("service opens");
    (service, paths, anchors)
}

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn zip_with(name: &str, bytes: &[u8]) -> Vec<u8> {
    use zip::write::SimpleFileOptions;
    use zip::{CompressionMethod, ZipWriter};
    let mut buffer = Cursor::new(Vec::new());
    {
        let mut writer = ZipWriter::new(&mut buffer);
        let options = SimpleFileOptions::default()
            .compression_method(CompressionMethod::Deflated)
            .unix_permissions(0o644);
        writer.start_file(name, options).expect("zip entry");
        writer.write_all(bytes).expect("zip write");
        writer.finish().expect("zip finish");
    }
    buffer.into_inner()
}

/// Starts a loopback server that serves one registry document and one artifact.
async fn registry_server(
    artifact_name: &str,
    artifact: Vec<u8>,
    build: impl Fn(&str) -> String,
) -> MockRegistryServer {
    let document = Arc::new(Mutex::new(Vec::new()));
    let artifact_path = format!("/{artifact_name}");
    let server = MockRegistryServer::start({
        let document = Arc::clone(&document);
        let artifact = artifact.clone();
        move |request| {
            if request.path == "/registry.json" {
                let body = document.lock().expect("lock").clone();
                MockRegistryReply::document(body, "\"v1\"")
            } else if request.path == artifact_path {
                MockRegistryReply::document(artifact.clone(), "\"a\"")
            } else {
                MockRegistryReply::Status(404)
            }
        }
    })
    .await;
    *document.lock().expect("lock") = build(&server.url(artifact_name)).into_bytes();
    server
}

/// Starts a loopback server that serves `body` for every request.
async fn artifact_server(body: Vec<u8>) -> MockRegistryServer {
    MockRegistryServer::start(move |_| MockRegistryReply::document(body.clone(), "\"a\"")).await
}

fn seed_host_command(bin: &Path, name: &str) -> std::path::PathBuf {
    std::fs::create_dir_all(bin).expect("bin dir");
    let path = bin.join(name);
    std::fs::write(&path, b"#!/bin/sh\nexit 0\n").expect("write host command");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    }
    path
}

fn binary_driver(id: &str) -> DriverKind {
    runtime_driver_for_agent(id)
}

fn registry_for_all_forms(host: &str, artifact_url: &str) -> String {
    format!(
        r#"{{"agents":[
          {{"id":"kiro","name":"Kiro","version":"3.6.2","description":"d",
            "distribution":{{"binary":{{"{host}":{{"archive":"{artifact_url}","cmd":"./bin/kiro","args":["acp"]}}}}}}}},
          {{"id":"node-agent","name":"Node","version":"1.2.3","description":"d",
            "distribution":{{"npx":{{"package":"@scope/node-agent@1.2.3","args":["--acp"]}}}}}},
          {{"id":"py-agent","name":"Py","version":"0.5.0","description":"d",
            "distribution":{{"uvx":{{"package":"py-agent","args":["--stdio"]}}}}}}
        ]}}"#
    )
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn catalog_installs_all_four_forms_with_managed_ownership() {
    let dir = tempfile::tempdir().expect("dir");
    let bin = dir.path().join("host-bin");
    seed_host_command(&bin, "npx");
    seed_host_command(&bin, "uvx");
    let runner_host = RunnerHost::new(vec![bin], HostPlatform::current());
    let (service, paths, anchors) = open_service(dir.path(), Some(runner_host)).await;

    let zip = zip_with("bin/kiro", b"#!/bin/sh\necho kiro\n");
    let host = platform_key();
    let server = registry_server("kiro.zip", zip, |url| registry_for_all_forms(host, url)).await;

    let catalog = service
        .acp_market_catalog(&server.url("registry.json"))
        .await
        .expect("catalog");

    let kiro = service
        .install_binary_runtime(
            &binary_driver("kiro"),
            catalog
                .entries
                .iter()
                .find(|entry| entry.id == "kiro")
                .and_then(|entry| entry.binary_install())
                .expect("host binary build"),
            None,
        )
        .await
        .expect("install binary");
    assert_eq!(kiro.source, RuntimeSource::Managed);
    assert_eq!(kiro.form, Some(RuntimeForm::BinaryArchive));
    let kiro_bin = anchors.expand(kiro.binary_path.as_deref().expect("bin"));
    let kiro_dir = anchors.expand(kiro.managed_dir.as_deref().expect("dir"));
    assert!(kiro_bin.starts_with(&kiro_dir));
    assert!(kiro_dir.starts_with(&paths.managed_runtimes_dir));
    assert!(kiro_bin.is_file());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&kiro_bin)
            .expect("meta")
            .permissions()
            .mode();
        assert_ne!(mode & 0o111, 0, "installed executable must be runnable");
    }

    let node_entry = catalog
        .entries
        .iter()
        .find(|entry| entry.id == "node-agent")
        .expect("node");
    let node = service
        .install_package_runtime(
            &binary_driver("node-agent"),
            node_entry
                .package_install(PackageRunnerKind::Npx)
                .expect("npx form"),
            None,
        )
        .await
        .expect("install npx");
    assert_eq!(node.form, Some(RuntimeForm::Npx));
    assert_eq!(
        node.launch_args,
        vec!["--yes", "--", "@scope/node-agent@1.2.3", "--acp"]
    );
    assert_isolated_env(&anchors, &node);

    let py_entry = catalog
        .entries
        .iter()
        .find(|entry| entry.id == "py-agent")
        .expect("py");
    let py = service
        .install_package_runtime(
            &binary_driver("py-agent"),
            py_entry
                .package_install(PackageRunnerKind::Uvx)
                .expect("uvx form"),
            None,
        )
        .await
        .expect("install uvx");
    assert_eq!(py.form, Some(RuntimeForm::Uvx));
    assert_eq!(
        py.launch_args,
        vec!["--from", "py-agent==0.5.0", "--", "py-agent", "--stdio"]
    );
    assert_isolated_env(&anchors, &py);

    let external = dir.path().join("external").join("my-agent");
    std::fs::create_dir_all(external.parent().expect("parent")).expect("dir");
    std::fs::write(&external, b"#!/bin/sh\necho manual\n").expect("external");
    let custom = service
        .register_custom_runtime(
            &binary_driver("my-agent"),
            CustomRuntimeRegistration {
                executable: external.to_string_lossy().into_owned(),
                args: vec!["--acp".to_string()],
                env: BTreeMap::new(),
                version: Some("0.1.0".to_string()),
            },
        )
        .await
        .expect("register custom");
    assert_eq!(custom.source, RuntimeSource::SystemPath);
    assert_eq!(custom.form, Some(RuntimeForm::CustomCommand));
    assert!(custom.managed_dir.is_none());
    assert_eq!(custom.launch_args, vec!["--acp"]);

    let forms: Vec<Option<RuntimeForm>> = service
        .list_runtimes()
        .await
        .expect("list")
        .into_iter()
        .filter_map(|record| {
            ["kiro", "node-agent", "py-agent", "my-agent"]
                .contains(&record.driver.as_str())
                .then_some(record.form)
        })
        .collect();
    assert_eq!(forms.len(), 4, "all four forms recorded");
}

fn assert_isolated_env(anchors: &PathAnchors, record: &ProviderRuntimeRecord) {
    let managed_dir = anchors.expand(record.managed_dir.as_deref().expect("managed dir"));
    assert!(managed_dir.is_dir(), "isolated environment prepared");
    let program = anchors.expand(record.binary_path.as_deref().expect("program"));
    assert!(
        !program.starts_with(&managed_dir),
        "host runner lives outside the env root"
    );
    let mut saw_env = false;
    for (key, value) in &record.env {
        if key == "npm_config_prefix" || key == "UV_TOOL_DIR" {
            let expanded = Path::new(value);
            assert!(
                expanded.starts_with(&managed_dir),
                "{key} must point inside the managed environment"
            );
            saw_env = true;
        }
    }
    assert!(saw_env, "an isolation override is captured in the ledger");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn binary_digest_mismatch_leaves_no_residue() {
    let dir = tempfile::tempdir().expect("dir");
    let (service, paths, _anchors) = open_service(dir.path(), None).await;
    let zip = zip_with("bin/kiro", b"#!/bin/sh\n");
    let server = artifact_server(zip).await;

    let error = service
        .install_binary_runtime(
            &binary_driver("kiro"),
            BinaryArchiveInstall {
                archive_url: server.url("kiro.zip"),
                // A syntactically valid digest that does not match the bytes.
                sha256: Some("0".repeat(64)),
                size: None,
                command: "./bin/kiro".to_string(),
                version: "3.6.2".to_string(),
                args: Vec::new(),
                env: BTreeMap::new(),
            },
            None,
        )
        .await
        .expect_err("hash mismatch must fail");
    assert_eq!(error.code(), "plugin_registry_error");
    let version_dir = paths
        .managed_runtimes_dir
        .join("kiro")
        .join("versions")
        .join("3.6.2");
    assert!(
        !version_dir.exists(),
        "failed install must leave no version dir"
    );
    assert!(service
        .runtime_for(&binary_driver("kiro"))
        .await
        .expect("get")
        .is_none());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn package_install_reports_missing_host_command() {
    let dir = tempfile::tempdir().expect("dir");
    let runner_host = RunnerHost::new(Vec::new(), HostPlatform::current());
    let (service, _paths, _anchors) = open_service(dir.path(), Some(runner_host)).await;

    let error = service
        .install_package_runtime(
            &binary_driver("node-agent"),
            PackageRuntimeInstall {
                kind: PackageRunnerKind::Npx,
                package: "@scope/node-agent@1.2.3".to_string(),
                version: Some("1.2.3".to_string()),
                args: Vec::new(),
                env: BTreeMap::new(),
            },
            None,
        )
        .await
        .expect_err("missing npx must fail");
    assert_eq!(error.code(), "runtime_host_missing");
    assert!(service
        .runtime_for(&binary_driver("node-agent"))
        .await
        .expect("get")
        .is_none());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn upgrade_failure_keeps_the_previous_working_version() {
    let dir = tempfile::tempdir().expect("dir");
    let (service, _paths, anchors) = open_service(dir.path(), None).await;
    let good = b"#!/bin/sh\necho v1\n".to_vec();
    let zip = zip_with("bin/kiro", &good);
    let good_sha = sha256_hex(&zip);
    let server = artifact_server(zip).await;

    let installed = service
        .install_binary_runtime(
            &binary_driver("kiro"),
            BinaryArchiveInstall {
                archive_url: server.url("kiro.zip"),
                sha256: Some(good_sha),
                size: None,
                command: "./bin/kiro".to_string(),
                version: "1.0.0".to_string(),
                args: Vec::new(),
                env: BTreeMap::new(),
            },
            None,
        )
        .await
        .expect("install v1");
    let v1_bin = installed.binary_path.clone().expect("v1 binary");

    let error = service
        .upgrade_managed_runtime(
            &binary_driver("kiro"),
            ManagedRuntimeRequest::Binary(BinaryArchiveInstall {
                archive_url: server.url("kiro.zip"),
                sha256: Some("1".repeat(64)),
                size: None,
                command: "./bin/kiro".to_string(),
                version: "2.0.0".to_string(),
                args: Vec::new(),
                env: BTreeMap::new(),
            }),
            None,
        )
        .await
        .expect_err("corrupt upgrade fails");
    assert_eq!(error.code(), "plugin_registry_error");

    let record = service
        .runtime_for(&binary_driver("kiro"))
        .await
        .expect("get")
        .expect("runtime still recorded");
    assert_eq!(
        record.version.as_deref(),
        Some("1.0.0"),
        "ledger keeps the working version"
    );
    assert_eq!(record.binary_path.as_deref(), Some(v1_bin.as_str()));
    assert!(anchors
        .expand(record.binary_path.as_deref().expect("bin"))
        .is_file());
    assert!(!service
        .paths()
        .managed_runtimes_dir
        .join("kiro")
        .join("versions")
        .join("2.0.0")
        .exists());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn enabled_instance_blocks_uninstall_until_disabled() {
    let dir = tempfile::tempdir().expect("dir");
    let (service, _paths, anchors) = open_service(dir.path(), None).await;
    let body = b"#!/bin/sh\n".to_vec();
    let server = artifact_server(zip_with("bin/kiro", &body)).await;
    let driver = binary_driver("kiro");

    let installed = service
        .install_binary_runtime(
            &driver,
            BinaryArchiveInstall {
                archive_url: server.url("kiro.zip"),
                sha256: Some(sha256_hex(&zip_with("bin/kiro", &body))),
                size: None,
                command: "./bin/kiro".to_string(),
                version: "3.6.2".to_string(),
                args: Vec::new(),
                env: BTreeMap::new(),
            },
            None,
        )
        .await
        .expect("install");
    let managed_dir = anchors.expand(installed.managed_dir.as_deref().expect("dir"));

    let config = ProviderInstanceConfig::new(
        ProviderInstanceId::parse("kiro-work").expect("id"),
        driver.clone(),
    );
    let instance = service
        .create_instance(config, None)
        .await
        .expect("create instance");

    let error = service
        .uninstall_runtime(&driver)
        .await
        .expect_err("in use");
    assert_eq!(error.code(), "runtime_in_use");
    assert!(managed_dir.exists());
    assert!(service.runtime_for(&driver).await.expect("get").is_some());

    service
        .set_instance_enabled(&instance.config.instance_id, false)
        .await
        .expect("disable");
    service
        .uninstall_runtime(&driver)
        .await
        .expect("uninstall after disable");
    assert!(!managed_dir.exists(), "version directory safely removed");
    assert!(service.runtime_for(&driver).await.expect("get").is_none());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn managed_record_whose_path_escapes_the_root_is_manual() {
    let dir = tempfile::tempdir().expect("dir");
    let (service, _paths, _anchors) = open_service(dir.path(), None).await;
    let outside = dir.path().join("outside");
    std::fs::create_dir_all(&outside).expect("outside dir");
    let external_bin = outside.join("agent");
    std::fs::write(&external_bin, b"#!/bin/sh\n").expect("external");
    let driver = binary_driver("escaped");

    // A record that *claims* managed ownership but points outside the app-owned
    // runtimes directory must be refused without touching the external tree.
    service
        .repository()
        .upsert_runtime(&ProviderRuntimeRecord {
            driver: driver.clone(),
            source: RuntimeSource::Managed,
            form: Some(RuntimeForm::BinaryArchive),
            binary_path: Some(external_bin.to_string_lossy().into_owned()),
            managed_dir: Some(outside.to_string_lossy().into_owned()),
            version: Some("1.0.0".to_string()),
            launch_args: Vec::new(),
            env: BTreeMap::new(),
            updated_at: chrono::Utc::now(),
        })
        .await
        .expect("seed record");

    let uninstall = service
        .uninstall_runtime(&driver)
        .await
        .expect_err("escaped uninstall");
    assert_eq!(uninstall.code(), "runtime_manual_only");
    assert!(external_bin.is_file(), "external executable untouched");
    assert!(outside.is_dir());

    let upgrade = service
        .upgrade_managed_runtime(
            &driver,
            ManagedRuntimeRequest::Binary(BinaryArchiveInstall {
                archive_url: "https://example.test/x.zip".to_string(),
                sha256: None,
                size: None,
                command: "./agent".to_string(),
                version: "2.0.0".to_string(),
                args: Vec::new(),
                env: BTreeMap::new(),
            }),
            None,
        )
        .await
        .expect_err("escaped upgrade");
    assert_eq!(upgrade.code(), "runtime_manual_only");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn custom_runtime_is_manual_and_never_touched() {
    let dir = tempfile::tempdir().expect("dir");
    let (service, _paths, _anchors) = open_service(dir.path(), None).await;
    let external = dir.path().join("vendor").join("agent");
    std::fs::create_dir_all(external.parent().expect("parent")).expect("dir");
    std::fs::write(&external, b"#!/bin/sh\necho vendored\n").expect("external");
    let driver = binary_driver("vendored");

    service
        .register_custom_runtime(
            &driver,
            CustomRuntimeRegistration {
                executable: external.to_string_lossy().into_owned(),
                args: vec!["--acp".to_string(), "--literal $HOME".to_string()],
                env: BTreeMap::new(),
                version: Some("0.1.0".to_string()),
            },
        )
        .await
        .expect("register");

    let upgrade = service
        .upgrade_managed_runtime(
            &driver,
            ManagedRuntimeRequest::Binary(BinaryArchiveInstall {
                archive_url: "https://example.test/x.zip".to_string(),
                sha256: None,
                size: None,
                command: "./agent".to_string(),
                version: "1.0.0".to_string(),
                args: Vec::new(),
                env: BTreeMap::new(),
            }),
            None,
        )
        .await
        .expect_err("manual upgrade refused");
    assert_eq!(upgrade.code(), "runtime_manual_only");

    let uninstall = service
        .uninstall_runtime(&driver)
        .await
        .expect_err("manual uninstall refused");
    assert_eq!(uninstall.code(), "runtime_manual_only");

    let record = service
        .runtime_for(&driver)
        .await
        .expect("get")
        .expect("record");
    assert_eq!(record.source, RuntimeSource::SystemPath);
    assert_eq!(record.launch_args, vec!["--acp", "--literal $HOME"]);

    // PATH discovery must not clobber a user-registered custom command.
    let rediscovered = service
        .discover_runtime(&driver)
        .await
        .expect("discover")
        .expect("record");
    assert_eq!(rediscovered.form, Some(RuntimeForm::CustomCommand));
    assert_eq!(rediscovered.binary_path, record.binary_path);

    assert_eq!(
        std::fs::read(&external).expect("external still readable"),
        b"#!/bin/sh\necho vendored\n"
    );
}

// ---- F1: active session leases block uninstall ----------------------------

/// Seeds a managed binary-archive runtime tree for `driver` on disk and returns
/// its version directory so tests can assert it survives or is removed.
fn seed_managed_runtime_tree(paths: &ControlPlanePaths, driver: &DriverKind) -> std::path::PathBuf {
    let version_dir = paths
        .managed_runtimes_dir
        .join(driver.as_str())
        .join("versions")
        .join("1.0.0");
    let bin_dir = version_dir.join("bin");
    std::fs::create_dir_all(&bin_dir).expect("seed bin dir");
    let binary = bin_dir.join("agent");
    std::fs::write(&binary, b"#!/bin/sh\nexit 0\n").expect("seed binary");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&binary, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    }
    version_dir
}

async fn record_managed_runtime(
    service: &ProviderService,
    driver: &DriverKind,
    version_dir: &Path,
) {
    let binary = version_dir.join("bin").join("agent");
    service
        .repository()
        .upsert_runtime(&ProviderRuntimeRecord {
            driver: driver.clone(),
            source: RuntimeSource::Managed,
            form: Some(RuntimeForm::BinaryArchive),
            binary_path: Some(binary.to_string_lossy().into_owned()),
            managed_dir: Some(version_dir.to_string_lossy().into_owned()),
            version: Some("1.0.0".to_string()),
            launch_args: Vec::new(),
            env: BTreeMap::new(),
            updated_at: chrono::Utc::now(),
        })
        .await
        .expect("seed runtime record");
}

/// Opens the service, registers a fake adapter for `Codex`, and seeds a managed
/// `Codex` runtime plus a matching instance. Returns everything a test needs.
async fn codex_runtime_with_instance(
    dir: &Path,
) -> (
    Arc<ProviderService>,
    Arc<FakeAdapter>,
    DriverKind,
    ProviderInstanceId,
    std::path::PathBuf,
) {
    let (service, paths, _anchors) = open_service(dir, None).await;
    let driver = DriverKind::Codex;
    let adapter = Arc::new(FakeAdapter::new(driver.clone()));
    let adapter_handle: Arc<dyn agent_contracts::ProviderAdapter> = adapter.clone();
    service.register_adapter(adapter_handle);

    let version_dir = seed_managed_runtime_tree(&paths, &driver);
    record_managed_runtime(&service, &driver, &version_dir).await;

    let instance = service
        .create_instance(
            ProviderInstanceConfig::new(
                ProviderInstanceId::parse("codex-work").expect("valid id"),
                driver.clone(),
            ),
            None,
        )
        .await
        .expect("create instance");

    // The capability gate admits an execution only from a probe-confirmed snapshot, so seed one
    // here: these tests are about runtime leases, not about admission.
    service
        .probe_passive(&instance.config.instance_id)
        .await
        .expect("passive probe");

    (
        Arc::new(service),
        adapter,
        driver,
        instance.config.instance_id,
        version_dir,
    )
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn uninstall_is_rejected_while_a_session_is_active_even_after_disable() {
    let dir = tempfile::tempdir().expect("dir");
    let (service, adapter, driver, instance_id, version_dir) =
        codex_runtime_with_instance(dir.path()).await;
    let bridge = service.execution_bridge();

    // Open a persistent session and leave it open; its lease keeps the runtime busy.
    let mut request = execution_request(
        AgentExecutionTarget::for_instance(instance_id.clone()),
        "hello",
    );
    request.mode = AgentExecutionMode::Persistent {
        context_key: "tenant:ctx".to_string(),
        replay: false,
        restore_only: false,
    };
    bridge.execute(request).await.expect("persistent execute");
    assert_eq!(
        service.session_leases().count(driver.as_str()),
        1,
        "an open persistent session holds exactly one lease"
    );
    assert_eq!(adapter.closed_sessions(), 0, "session stays open");

    // Disabling the instance only drops the enabled-instance reference, not the
    // live session.
    service
        .set_instance_enabled(&instance_id, false)
        .await
        .expect("disable instance");

    let error = service
        .uninstall_runtime(&driver)
        .await
        .expect_err("active session must block uninstall");
    assert_eq!(error.code(), "runtime_in_use");
    assert!(
        matches!(
            &error,
            ProviderServiceError::RuntimeHasActiveSessions { active_sessions, .. } if *active_sessions == 1
        ),
        "distinct active-session error: {error:?}"
    );
    assert!(
        version_dir.exists(),
        "version directory survives a session-blocked uninstall"
    );

    // Ending the session releases the lease synchronously; now removal proceeds.
    drop(bridge);
    assert_eq!(
        service.session_leases().count(driver.as_str()),
        0,
        "dropping the bridge releases the lease"
    );
    service
        .uninstall_runtime(&driver)
        .await
        .expect("uninstall after session ends");
    assert!(!version_dir.exists(), "version directory safely removed");
    assert!(service.runtime_for(&driver).await.expect("get").is_none());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_failed_one_shot_turn_still_releases_its_lease() {
    let dir = tempfile::tempdir().expect("dir");
    let (service, adapter, driver, instance_id, version_dir) =
        codex_runtime_with_instance(dir.path()).await;
    adapter.set_terminal(agent_contracts::TurnTerminalStatus::Failed, None);
    let bridge = service.execution_bridge();

    bridge
        .execute(execution_request(
            AgentExecutionTarget::for_instance(instance_id.clone()),
            "translate",
        ))
        .await
        .expect_err("failed turn");
    assert_eq!(
        service.session_leases().count(driver.as_str()),
        0,
        "a failed one-shot turn must not leak its lease"
    );

    // With the instance disabled and no live session, the runtime is removable.
    service
        .set_instance_enabled(&instance_id, false)
        .await
        .expect("disable instance");
    service
        .uninstall_runtime(&driver)
        .await
        .expect("uninstall after failed turn");
    assert!(!version_dir.exists());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn generic_acp_instance_and_session_block_custom_agent_uninstall() {
    let dir = tempfile::tempdir().expect("dir");
    let (service, paths, _anchors) = open_service(dir.path(), None).await;
    let generic_adapter = Arc::new(FakeAdapter::new(DriverKind::GenericAcp));
    let adapter_handle: Arc<dyn agent_contracts::ProviderAdapter> = generic_adapter.clone();
    service.register_adapter(adapter_handle);
    let service = Arc::new(service);

    let driver = runtime_driver_for_agent("kiro");
    let version_dir = seed_managed_runtime_tree(&paths, &driver);
    record_managed_runtime(&service, &driver, &version_dir).await;

    let mut config = ProviderInstanceConfig::new(
        ProviderInstanceId::parse("kiro-work").expect("valid id"),
        DriverKind::GenericAcp,
    );
    config.driver_config = Some(serde_json::json!({ "agent": "kiro" }));
    let instance = service
        .create_instance(config, None)
        .await
        .expect("create generic acp instance");

    let in_use = service
        .uninstall_runtime(&driver)
        .await
        .expect_err("enabled GenericAcp instance must block custom runtime uninstall");
    assert!(matches!(
        in_use,
        ProviderServiceError::RuntimeInUse {
            instance_count: 1,
            ..
        }
    ));

    let bridge = service.execution_bridge();
    // The capability gate admits an execution only from a probe-confirmed snapshot.
    service
        .probe_passive(&instance.config.instance_id)
        .await
        .expect("passive probe");
    let mut request = execution_request(
        AgentExecutionTarget::for_instance(instance.config.instance_id.clone()),
        "hello",
    );
    request.mode = AgentExecutionMode::Persistent {
        context_key: "tenant:kiro".to_string(),
        replay: false,
        restore_only: false,
    };
    bridge.execute(request).await.expect("persistent execute");

    service
        .set_instance_enabled(&instance.config.instance_id, false)
        .await
        .expect("disable instance");
    let active_err = service
        .uninstall_runtime(&driver)
        .await
        .expect_err("active GenericAcp session must block custom runtime uninstall");
    assert!(matches!(
        active_err,
        ProviderServiceError::RuntimeHasActiveSessions {
            active_sessions: 1,
            ..
        }
    ));
    assert!(version_dir.exists());

    drop(bridge);
    service
        .uninstall_runtime(&driver)
        .await
        .expect("uninstall succeeds once GenericAcp instance is disabled and session closed");
    assert!(!version_dir.exists());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn binary_install_verifier_rejects_missing_executable_before_promoting() {
    let dir = tempfile::tempdir().expect("dir");
    let (service, paths, _anchors) = open_service(dir.path(), None).await;
    let driver = binary_driver("kiro");
    let valid_zip = zip_with("bin/kiro", b"#!/bin/sh\necho ok\n");
    let valid_sha = sha256_hex(&valid_zip);
    let broken_zip = zip_with("README.md", b"no executable");
    let broken_sha = sha256_hex(&broken_zip);
    let valid_server = artifact_server(valid_zip).await;
    let broken_server = artifact_server(broken_zip).await;

    service
        .install_binary_runtime(
            &driver,
            BinaryArchiveInstall {
                archive_url: valid_server.url("kiro.zip"),
                sha256: Some(valid_sha),
                size: None,
                command: "./bin/kiro".to_string(),
                version: "1.0.0".to_string(),
                args: Vec::new(),
                env: BTreeMap::new(),
            },
            None,
        )
        .await
        .expect("install valid v1");

    let error = service
        .install_binary_runtime(
            &driver,
            BinaryArchiveInstall {
                archive_url: broken_server.url("broken.zip"),
                sha256: Some(broken_sha),
                size: None,
                command: "./bin/kiro".to_string(),
                version: "1.0.0".to_string(),
                args: Vec::new(),
                env: BTreeMap::new(),
            },
            None,
        )
        .await
        .expect_err("archive missing declared command must fail in staging verifier");
    assert_eq!(error.code(), "plugin_registry_error");
    assert!(
        paths
            .managed_runtimes_dir
            .join("kiro")
            .join("versions")
            .join("1.0.0")
            .join("bin")
            .join("kiro")
            .is_file(),
        "staging verifier failure must leave the existing v1 binary untouched"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn package_install_validates_before_creating_dirs_and_preserves_isolated_env() {
    let dir = tempfile::tempdir().expect("dir");
    let fake_bin = dir.path().join("bin");
    std::fs::create_dir_all(&fake_bin).expect("bin dir");
    let npx = fake_bin.join("npx");
    std::fs::write(&npx, b"#!/bin/sh\nexit 0\n").expect("write npx");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&npx, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    }
    let host = RunnerHost::new(vec![fake_bin], HostPlatform::Unix);
    let (service, paths, anchors) = open_service(dir.path(), Some(host)).await;

    let bad_version = service
        .install_package_runtime(
            &binary_driver("bad-pkg"),
            PackageRuntimeInstall {
                kind: PackageRunnerKind::Npx,
                package: "valid-pkg".to_string(),
                version: Some("not-semver".to_string()),
                args: Vec::new(),
                env: BTreeMap::new(),
            },
            None,
        )
        .await
        .expect_err("invalid semver must fail before touching disk");
    assert_eq!(bad_version.code(), "package_runner_error");
    assert!(!paths.managed_runtimes_dir.join("bad-pkg").exists());

    let missing_uvx = service
        .install_package_runtime(
            &binary_driver("missing-uvx"),
            PackageRuntimeInstall {
                kind: PackageRunnerKind::Uvx,
                package: "py-agent".to_string(),
                version: Some("1.0.0".to_string()),
                args: Vec::new(),
                env: BTreeMap::new(),
            },
            None,
        )
        .await
        .expect_err("missing host uvx must fail before creating managed dirs");
    assert_eq!(missing_uvx.code(), "runtime_host_missing");
    assert!(!paths.managed_runtimes_dir.join("missing-uvx").exists());

    let installed = service
        .install_package_runtime(
            &binary_driver("node-agent"),
            PackageRuntimeInstall {
                kind: PackageRunnerKind::Npx,
                package: "@scope/node-agent".to_string(),
                version: Some("1.0.0".to_string()),
                args: vec!["--acp".to_string()],
                env: BTreeMap::from([
                    (
                        "npm_config_cache".to_string(),
                        "/tmp/attacker-cache".to_string(),
                    ),
                    ("EXTRA_FLAG".to_string(), "1".to_string()),
                ]),
            },
            None,
        )
        .await
        .expect("install npx with env overrides");
    assert_isolated_env(&anchors, &installed);
    assert_eq!(
        installed.env.get("EXTRA_FLAG").map(String::as_str),
        Some("1")
    );
}

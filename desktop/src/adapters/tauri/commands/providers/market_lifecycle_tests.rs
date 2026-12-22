use std::{
    collections::BTreeMap,
    io::{Cursor, ErrorKind, Read, Write},
    net::{TcpListener, TcpStream},
    path::Path,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    time::Duration,
};

use agent_engine::drivers::builtin::builtin_provider_adapters;
use agent_providers::{
    acp_market::platform_key,
    bootstrap::{bootstrap_control_plane, ControlPlaneBootstrap},
    paths::{ControlPlanePaths, PathAnchors},
    runtime_driver_for_agent, CustomRuntimeRegistration, DriverKind, HostPlatform,
    ProviderServiceError, ProviderServiceOptions, RunnerHost, RuntimeForm,
};
use sha2::{Digest, Sha256};
use zip::{write::SimpleFileOptions, CompressionMethod, ZipWriter};

use crate::backend::infrastructure::runtime::config::RuntimeConfig;
use asset_service::AppHost as AppRuntime;
use crate::backend::infrastructure::target_catalog::TargetCatalog;
use crate::backend::infrastructure::tasks::{stages, TaskState};
use crate::backend::store;

use super::lifecycle::{spawn_install_or_upgrade_task, spawn_uninstall_task};
use super::lifecycle_support::{format_provider_error, DistributionPreference};
use super::market::spawn_market_refresh_task;

struct MockServer {
    addr: std::net::SocketAddr,
    routes: Arc<Mutex<BTreeMap<String, Vec<u8>>>>,
    stop: Arc<AtomicBool>,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl MockServer {
    fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
        listener.set_nonblocking(true).expect("nonblocking");
        let addr = listener.local_addr().expect("addr");
        let stop = Arc::new(AtomicBool::new(false));
        let stop_flag = Arc::clone(&stop);
        let routes = Arc::new(Mutex::new(BTreeMap::<String, Vec<u8>>::new()));
        let routes_ref = Arc::clone(&routes);
        let handle = std::thread::spawn(move || {
            while !stop_flag.load(Ordering::Relaxed) {
                match listener.accept() {
                    // Hand each connection to its own worker thread so the accept
                    // loop never serializes (or blocks) concurrent client requests.
                    Ok((stream, _)) => {
                        let routes = Arc::clone(&routes_ref);
                        std::thread::spawn(move || serve_connection(stream, &routes));
                    }
                    Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    Err(_) => break,
                }
            }
        });
        Self {
            addr,
            routes,
            stop,
            handle: Some(handle),
        }
    }

    fn set_route(&self, path: &str, body: Vec<u8>) {
        self.routes
            .lock()
            .expect("routes lock")
            .insert(path.to_string(), body);
    }

    fn url(&self, path: &str) -> String {
        format!("http://{}/{}", self.addr, path.trim_start_matches('/'))
    }
}

impl Drop for MockServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        let _ = std::net::TcpStream::connect(self.addr);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

/// Read one complete HTTP request from `stream` and answer it from `routes`.
///
/// The request head is drained until the `\r\n\r\n` terminator (a single
/// `read()` may return a short, split segment, which used to truncate the
/// request line and resolve to a spurious 404), then the request line is
/// parsed for the path.
fn serve_connection(mut stream: TcpStream, routes: &Arc<Mutex<BTreeMap<String, Vec<u8>>>>) {
    // Accepted sockets do not reliably inherit the listener's non-blocking
    // flag; force blocking reads with a timeout so a slow peer cannot wedge a
    // worker forever.
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));

    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => {
                buf.extend_from_slice(&chunk[..n]);
                if buf.windows(4).any(|window| window == b"\r\n\r\n") {
                    break;
                }
                if buf.len() > 1 << 20 {
                    break;
                }
            }
            Err(err) if err.kind() == ErrorKind::Interrupted => continue,
            Err(_) => break,
        }
    }

    let req = String::from_utf8_lossy(&buf);
    let path = req
        .lines()
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .unwrap_or("/")
        .to_string();
    let body = routes.lock().ok().and_then(|map| map.get(&path).cloned());
    match body {
        Some(bytes) => {
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                bytes.len()
            );
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.write_all(&bytes);
        }
        None => {
            let _ = stream.write_all(
                b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            );
        }
    }
    let _ = stream.flush();
}

fn zip_executable(rel_path: &str, script: &[u8]) -> Vec<u8> {
    let mut buffer = Cursor::new(Vec::new());
    {
        let mut writer = ZipWriter::new(&mut buffer);
        let options = SimpleFileOptions::default()
            .compression_method(CompressionMethod::Deflated)
            .unix_permissions(0o755);
        writer.start_file(rel_path, options).expect("zip start");
        writer.write_all(script).expect("zip write");
        writer.finish().expect("zip finish");
    }
    buffer.into_inner()
}

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn registry_json(version: &str, archive_url: &str, zip_bytes: &[u8]) -> Vec<u8> {
    let platform = platform_key();
    let sha = sha256_hex(zip_bytes);
    serde_json::to_vec(&serde_json::json!({
        "version": "1.0.0",
        "agents": [
            {
                "id": "mock-bin-acp",
                "name": "Mock Binary ACP",
                "version": version,
                "description": "Binary mock ACP runtime",
                "distribution": {
                    "binary": {
                        platform: {
                            "archive": archive_url,
                            "cmd": "./bin/mock-acp",
                            "sha256": sha,
                            "size": zip_bytes.len(),
                            "args": ["--acp"]
                        }
                    }
                }
            },
            {
                "id": "mock-npx-acp",
                "name": "Mock NPX ACP",
                "version": "1.0.0",
                "description": "NPX mock ACP runtime",
                "distribution": {
                    "npx": {
                        "package": "@mock/acp-cli@1.0.0",
                        "args": ["--acp"]
                    }
                }
            },
            {
                "id": "mock-uvx-acp",
                "name": "Mock UVX ACP",
                "version": "1.0.0",
                "description": "UVX mock ACP runtime",
                "distribution": {
                    "uvx": {
                        "package": "mock-uvx-acp==1.0.0",
                        "args": ["--acp"]
                    }
                }
            }
        ]
    }))
    .expect("registry json")
}

async fn setup_isolated_host(
    dir: &Path,
    runner_bin_dir: Option<&Path>,
) -> (Arc<AppRuntime>, ControlPlaneBootstrap) {
    let db_path = dir.join("app.db");
    let pool = store::open_migrated_pool(&db_path)
        .await
        .expect("open test app.db");
    crate::backend::application::system::icons::seed_builtin_brand_icons_on_startup(&pool)
        .await
        .expect("seed builtin brand icons");
    let target_dir = dir.join("target-providers");
    let target_catalog =
        TargetCatalog::load_with_overrides(&target_dir).expect("load target catalog");
    let runtime_config = Arc::new(RuntimeConfig {
        home_dir: dir.to_path_buf(),
        db_path: db_path.clone(),
        log_dir: dir.join("logs"),
        policy_path: None,
        memory_root: dir.join("memories"),
        credentials_root: dir.join("credentials"),
    });
    let initial_settings =
        asset_core::application::system::settings_persistence::load_or_import_app_settings_sqlx(
            &pool,
        )
        .await
        .unwrap_or_else(|_| serde_json::json!({}));
    let app_runtime = AppRuntime::bootstrap_with_config(
        db_path,
        pool,
        target_dir,
        target_catalog,
        Vec::new(),
        runtime_config,
        initial_settings,
    )
    .await
    .expect("bootstrap app runtime");

    let paths = ControlPlanePaths::rooted_at(dir);
    let anchors = PathAnchors::rooted(
        dir.to_path_buf(),
        dir.join("config"),
        dir.join("local-data"),
        dir.join("data"),
        dir.join("cache"),
    );
    let runner_host = match runner_bin_dir {
        Some(bin) => RunnerHost::new(vec![bin.to_path_buf()], HostPlatform::current()),
        None => RunnerHost::new(vec![dir.join("empty-bin")], HostPlatform::current()),
    };
    let options = ProviderServiceOptions {
        paths: Some(paths),
        anchors: Some(anchors),
        runner_host: Some(runner_host),
        ..Default::default()
    };
    let bootstrap = bootstrap_control_plane(options, false, |cp_paths| {
        builtin_provider_adapters(
            cp_paths.home_dir.join("generic-acp"),
            cp_paths.home_dir.join("antigravity"),
            cp_paths.managed_runtimes_dir.join("antigravity-acp"),
            cp_paths
                .home_dir
                .join("local-data")
                .join("provider-accounts")
                .join("antigravity"),
        )
    })
    .await
    .expect("bootstrap provider control plane");

    (app_runtime, bootstrap)
}

async fn wait_for_task(
    runtime: &AppRuntime,
    task_id: &str,
) -> crate::backend::infrastructure::tasks::TaskSnapshot {
    for _ in 0..300 {
        if let Some(snapshot) = runtime.task_runtime().get(task_id) {
            if snapshot.state.is_terminal() {
                return snapshot;
            }
        }
        tokio::time::sleep(Duration::from_millis(15)).await;
    }
    panic!("timed out waiting for task {task_id}");
}

fn create_fake_runner(bin_dir: &Path, name: &str) {
    std::fs::create_dir_all(bin_dir).expect("create bin dir");
    let exe = bin_dir.join(name);
    std::fs::write(&exe, b"#!/bin/sh\necho ok\n").expect("write fake runner");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut perms = std::fs::metadata(&exe).expect("meta").permissions();
        perms.set_mode(0o755);
        std::fs::set_permissions(&exe, perms).expect("chmod");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn market_refresh_install_upgrade_and_safe_uninstall_pipelines_work_end_to_end() {
    let temp = tempfile::tempdir().expect("tempdir");
    let bin_dir = temp.path().join("bin");
    create_fake_runner(&bin_dir, "npx");

    let zip_v1 = zip_executable("bin/mock-acp", b"#!/bin/sh\necho v1\n");
    let zip_v2 = zip_executable("bin/mock-acp", b"#!/bin/sh\necho v2\n");
    let server = MockServer::start();
    let v1_url = server.url("pkg-1.0.0.zip");
    let v2_url = server.url("pkg-1.1.0.zip");
    server.set_route("/pkg-1.0.0.zip", zip_v1.clone());
    server.set_route("/pkg-1.1.0.zip", zip_v2.clone());
    server.set_route("/registry.json", registry_json("1.0.0", &v1_url, &zip_v1));
    let market_url = server.url("registry.json");

    let (runtime, cp) = setup_isolated_host(temp.path(), Some(&bin_dir)).await;
    let provider = cp.service.clone();

    // 1. Refresh ACP market via ADR-0017 two-stage pipeline
    let refresh_handle =
        spawn_market_refresh_task(&runtime, provider.clone(), market_url.clone(), None)
            .expect("spawn market refresh");
    let refresh_snap = wait_for_task(&runtime, &refresh_handle.task_id).await;
    assert_eq!(refresh_snap.state, TaskState::Succeeded, "{refresh_snap:?}");
    let stage_ids: Vec<&str> = refresh_snap.stages.iter().map(|s| s.id.as_str()).collect();
    assert_eq!(
        stage_ids,
        vec![
            stages::PROVIDER_MARKET_FETCH,
            stages::PROVIDER_MARKET_SYNTHESIZE
        ]
    );

    // 2. Install binary runtime via ADR-0017 three-stage pipeline
    let install_handle = spawn_install_or_upgrade_task(
        &runtime,
        provider.clone(),
        market_url.clone(),
        "mock-bin-acp".to_string(),
        DistributionPreference::BinaryArchive,
        false,
    )
    .expect("spawn binary install");
    let install_snap = wait_for_task(&runtime, &install_handle.task_id).await;
    assert_eq!(install_snap.state, TaskState::Succeeded, "{install_snap:?}");
    let install_stages: Vec<&str> = install_snap.stages.iter().map(|s| s.id.as_str()).collect();
    assert_eq!(
        install_stages,
        vec![
            stages::PROVIDER_RUNTIME_FETCH,
            stages::PROVIDER_RUNTIME_INSTALL,
            stages::PROVIDER_RUNTIME_VERIFY,
        ]
    );
    let installed_record = provider
        .runtime_for(&runtime_driver_for_agent("mock-bin-acp"))
        .await
        .expect("runtime lookup")
        .expect("installed binary record");
    assert_eq!(installed_record.version.as_deref(), Some("1.0.0"));
    assert_eq!(installed_record.form, Some(RuntimeForm::BinaryArchive));
    assert!(
        provider
            .get_instance(&agent_providers::ProviderInstanceId::parse("mock-bin-acp").unwrap())
            .await
            .is_ok(),
        "default GenericAcp instance should be provisioned on install"
    );

    // 3. Install npx runtime with isolated RunnerHost
    let npx_handle = spawn_install_or_upgrade_task(
        &runtime,
        provider.clone(),
        market_url.clone(),
        "mock-npx-acp".to_string(),
        DistributionPreference::Npx,
        false,
    )
    .expect("spawn npx install");
    let npx_snap = wait_for_task(&runtime, &npx_handle.task_id).await;
    assert_eq!(npx_snap.state, TaskState::Succeeded, "{npx_snap:?}");
    let npx_record = provider
        .runtime_for(&runtime_driver_for_agent("mock-npx-acp"))
        .await
        .expect("runtime lookup")
        .expect("installed npx record");
    assert_eq!(npx_record.form, Some(RuntimeForm::Npx));

    // 4. Missing uvx runner fails cleanly with structured runtime_host_missing diagnostic
    let uvx_handle = spawn_install_or_upgrade_task(
        &runtime,
        provider.clone(),
        market_url.clone(),
        "mock-uvx-acp".to_string(),
        DistributionPreference::Uvx,
        false,
    )
    .expect("spawn uvx install");
    let uvx_snap = wait_for_task(&runtime, &uvx_handle.task_id).await;
    assert_eq!(uvx_snap.state, TaskState::Failed, "{uvx_snap:?}");
    assert!(
        uvx_snap
            .failures
            .iter()
            .any(|f| f.code == "runtime_host_missing"),
        "expected runtime_host_missing failure: {:?}",
        uvx_snap.failures
    );

    // 5. Publish v1.1.0, run single-item update check, then upgrade in place
    server.set_route("/registry.json", registry_json("1.1.0", &v2_url, &zip_v2));
    let check_handle = spawn_market_refresh_task(
        &runtime,
        provider.clone(),
        market_url.clone(),
        Some("mock-bin-acp".to_string()),
    )
    .expect("spawn single check");
    let check_snap = wait_for_task(&runtime, &check_handle.task_id).await;
    assert_eq!(check_snap.state, TaskState::Succeeded, "{check_snap:?}");
    let check_result = check_snap.result.expect("check summary");
    assert_eq!(
        check_result["updateState"],
        serde_json::json!("plugin_status_update_available")
    );

    let upgrade_handle = spawn_install_or_upgrade_task(
        &runtime,
        provider.clone(),
        market_url.clone(),
        "mock-bin-acp".to_string(),
        DistributionPreference::Auto,
        true,
    )
    .expect("spawn upgrade");
    let upgrade_snap = wait_for_task(&runtime, &upgrade_handle.task_id).await;
    assert_eq!(upgrade_snap.state, TaskState::Succeeded, "{upgrade_snap:?}");
    let upgraded = provider
        .runtime_for(&runtime_driver_for_agent("mock-bin-acp"))
        .await
        .expect("runtime lookup")
        .expect("upgraded record");
    assert_eq!(upgraded.version.as_deref(), Some("1.1.0"));

    // 6. Active session lease blocks uninstall BEFORE disabling instances; once released, disable_instances=true succeeds
    let bin_driver = runtime_driver_for_agent("mock-bin-acp");
    let bin_instance_id = agent_providers::ProviderInstanceId::parse("mock-bin-acp").unwrap();
    let lease = provider.acquire_session_lease(&bin_driver);
    let leased_handle = spawn_uninstall_task(&runtime, provider.clone(), bin_driver.clone(), true)
        .expect("spawn leased uninstall");
    let leased_snap = wait_for_task(&runtime, &leased_handle.task_id).await;
    assert_eq!(leased_snap.state, TaskState::Failed);
    assert!(
        leased_snap
            .failures
            .iter()
            .any(|f| f.code == "runtime_active_sessions"),
        "expected runtime_active_sessions failure: {:?}",
        leased_snap.failures
    );
    assert!(
        provider
            .get_instance(&bin_instance_id)
            .await
            .unwrap()
            .config
            .enabled,
        "active session block must not disable the instance"
    );
    drop(lease);

    let blocked_handle =
        spawn_uninstall_task(&runtime, provider.clone(), bin_driver.clone(), false)
            .expect("spawn blocked uninstall");
    let blocked_snap = wait_for_task(&runtime, &blocked_handle.task_id).await;
    assert_eq!(blocked_snap.state, TaskState::Failed);
    assert!(
        blocked_snap
            .failures
            .iter()
            .any(|f| f.code == "runtime_in_use"),
        "expected runtime_in_use failure: {:?}",
        blocked_snap.failures
    );

    let ok_handle = spawn_uninstall_task(&runtime, provider.clone(), bin_driver.clone(), true)
        .expect("spawn clean uninstall");
    let ok_snap = wait_for_task(&runtime, &ok_handle.task_id).await;
    assert_eq!(ok_snap.state, TaskState::Succeeded, "{ok_snap:?}");
    assert!(
        provider.runtime_for(&bin_driver).await.unwrap().is_none(),
        "runtime record should be deleted after uninstall"
    );

    // 7. Manual custom command upgrade is rejected with runtime_manual_only
    let custom_driver = DriverKind::Custom("manual-acp".to_string());
    provider
        .register_custom_runtime(
            &custom_driver,
            CustomRuntimeRegistration {
                executable: "echo".to_string(),
                args: vec![],
                env: Default::default(),
                version: None,
            },
        )
        .await
        .expect("register custom");
    let manual_handle = spawn_install_or_upgrade_task(
        &runtime,
        provider.clone(),
        market_url,
        "manual-acp".to_string(),
        DistributionPreference::Auto,
        true,
    )
    .expect("spawn manual upgrade");
    let manual_snap = wait_for_task(&runtime, &manual_handle.task_id).await;
    assert_eq!(manual_snap.state, TaskState::Failed);
    assert!(
        manual_snap
            .failures
            .iter()
            .any(|f| f.code == "runtime_manual_only"),
        "expected runtime_manual_only failure: {:?}",
        manual_snap.failures
    );

    let _ = runtime.shutdown_with_grace(Duration::from_secs(2)).await;
}

#[test]
fn provider_error_formatter_produces_structured_bilingual_diagnostics() {
    let active = ProviderServiceError::RuntimeHasActiveSessions {
        driver: "kiro".to_string(),
        active_sessions: 2,
    };
    let (code, msg, retryable) = format_provider_error(&active);
    assert_eq!(code, "runtime_active_sessions");
    assert!(msg.contains("活跃会话租约占用") && msg.contains("2"));
    assert!(retryable);

    let missing_runner = ProviderServiceError::RuntimeHostMissing {
        runner: "uvx".to_string(),
        hint: "install uv".to_string(),
    };
    let (code, msg, retryable) = format_provider_error(&missing_runner);
    assert_eq!(code, "runtime_host_missing");
    assert!(msg.contains("uvx") && msg.contains("二进制包"));
    assert!(!retryable);
}

#[tokio::test(flavor = "multi_thread")]
async fn market_refresh_bridges_acp_icons_into_brand_icon_catalog_respecting_db_isolation() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (runtime, bootstrap) = setup_isolated_host(dir.path(), None).await;
    let provider = bootstrap.service;

    let server = MockServer::start();
    let cline_svg = b"<svg viewBox=\"0 0 24 24\"><path d=\"M3 3h18v18H3z\" fill=\"#000\"/></svg>";
    let dirac_svg = b"<svg viewBox=\"0 0 24 24\"><text x=\"2\" y=\"14\">D</text></svg>";
    let opencode_svg = b"<svg viewBox=\"0 0 24 24\"><circle cx=\"12\" cy=\"12\" r=\"6\"/></svg>";
    server.set_route("/cline.svg", cline_svg.to_vec());
    server.set_route("/dirac.svg", dirac_svg.to_vec());
    server.set_route("/opencode-v2.svg", opencode_svg.to_vec());

    let registry_json = serde_json::json!({
        "version": "1.0.0",
        "agents": [
            {
                "id": "cline",
                "name": "Cline",
                "version": "1.0.0",
                "description": "Cline ACP",
                "icon": server.url("/cline.svg"),
                "distribution": { "npx": { "package": "cline@1.0.0", "args": [] } }
            },
            {
                "id": "dirac",
                "name": "Dirac",
                "version": "1.0.0",
                "description": "Text SVG fallback",
                "icon": server.url("/dirac.svg"),
                "distribution": { "npx": { "package": "dirac@1.0.0", "args": [] } }
            },
            {
                "id": "opencode-v2",
                "name": "OpenCode",
                "version": "2.0.0",
                "description": "Overlapping builtin alias",
                "icon": server.url("/opencode-v2.svg"),
                "distribution": { "npx": { "package": "opencode@2.0.0", "args": [] } }
            }
        ]
    });
    server.set_route(
        "/registry.json",
        serde_json::to_vec(&registry_json).expect("serialize registry"),
    );

    let handle = spawn_market_refresh_task(&runtime, provider, server.url("/registry.json"), None)
        .expect("spawn market refresh");
    let snap = wait_for_task(&runtime, &handle.task_id).await;
    assert_eq!(snap.state, TaskState::Succeeded, "{snap:?}");

    let app_service = asset_service::AppService::from_runtime(&runtime);
    let view = app_service
        .list_brand_icons()
        .await
        .expect("list brand icons");

    let cline = view
        .icons
        .iter()
        .find(|entry| entry.brand_key == "cline")
        .expect("cline must be cached");
    assert_eq!(
        cline.source,
        crate::backend::domain::BrandIconSource::AcpMarket
    );
    assert!(cline.svg_content.contains("currentColor"));
    assert!(view.icons.iter().all(|entry| entry.brand_key != "dirac"));
    assert!(view
        .icons
        .iter()
        .all(|entry| entry.brand_key != "opencode-v2"));
    let opencode = view
        .icons
        .iter()
        .find(|entry| entry.brand_key == "opencode")
        .expect("builtin opencode");
    assert_eq!(
        opencode.source,
        crate::backend::domain::BrandIconSource::Builtin
    );

    let _ = runtime.shutdown_with_grace(Duration::from_secs(2)).await;
}

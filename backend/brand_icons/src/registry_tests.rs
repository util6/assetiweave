use super::*;
use crate::domain::BrandIconSource;
use crate::service::SetBrandIconOverrideParams;
use crate::test_support::AppService;
use asset_core::contracts::StateDomain;
use asset_core::tasks::TaskState;
use std::collections::BTreeMap;
use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use uuid::Uuid;

#[derive(Clone)]
struct StubResponse {
    status: &'static str,
    etag: Option<String>,
    body: String,
}

struct RegistryStubServer {
    addr: std::net::SocketAddr,
    stop: Arc<AtomicBool>,
    routes: Arc<Mutex<BTreeMap<String, StubResponse>>>,
    if_none_match_seen: Arc<Mutex<Vec<String>>>,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl RegistryStubServer {
    fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
        listener.set_nonblocking(true).expect("nonblocking");
        let addr = listener.local_addr().expect("addr");
        let stop = Arc::new(AtomicBool::new(false));
        let stop_flag = Arc::clone(&stop);
        let routes = Arc::new(Mutex::new(BTreeMap::<String, StubResponse>::new()));
        let routes_ref = Arc::clone(&routes);
        let if_none_match_seen = Arc::new(Mutex::new(Vec::<String>::new()));
        let etags_ref = Arc::clone(&if_none_match_seen);

        let handle = std::thread::spawn(move || {
            while !stop_flag.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let _ = stream.set_nonblocking(false);
                        let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                        let mut buf = Vec::with_capacity(4096);
                        let mut chunk = [0u8; 1024];
                        loop {
                            match stream.read(&mut chunk) {
                                Ok(0) => break,
                                Ok(n) => {
                                    buf.extend_from_slice(&chunk[..n]);
                                    if buf.windows(4).any(|w| w == b"\r\n\r\n")
                                        || buf.len() >= 16 * 1024
                                    {
                                        break;
                                    }
                                }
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
                        let inm = req.lines().find_map(|line| {
                            let (k, v) = line.split_once(':')?;
                            k.eq_ignore_ascii_case("if-none-match")
                                .then(|| v.trim().to_string())
                        });
                        if let Some(ref tag) = inm {
                            etags_ref.lock().expect("inm").push(tag.clone());
                        }

                        let route = routes_ref.lock().expect("routes").get(&path).cloned();
                        let reply = match route {
                            Some(resp) => {
                                if resp.status.starts_with("200")
                                    && resp.etag.as_deref().is_some()
                                    && resp.etag.as_deref() == inm.as_deref()
                                {
                                    format!(
                                        "HTTP/1.1 304 Not Modified\r\nETag: {}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                                        resp.etag.as_deref().unwrap_or_default()
                                    )
                                } else {
                                    let etag_line = resp
                                        .etag
                                        .as_deref()
                                        .map(|e| format!("ETag: {e}\r\n"))
                                        .unwrap_or_default();
                                    format!(
                                        "HTTP/1.1 {}\r\nContent-Type: application/json\r\n{}Content-Length: {}\r\nConnection: close\r\n\r\n{}",
                                        resp.status,
                                        etag_line,
                                        resp.body.len(),
                                        resp.body
                                    )
                                }
                            }
                            None => "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                                .to_string(),
                        };
                        let _ = stream.write_all(reply.as_bytes());
                        let _ = stream.flush();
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
            stop,
            routes,
            if_none_match_seen,
            handle: Some(handle),
        }
    }

    fn set_route(
        &self,
        path: &str,
        status: &'static str,
        etag: Option<&str>,
        body: impl Into<String>,
    ) {
        self.routes.lock().expect("routes").insert(
            path.to_string(),
            StubResponse {
                status,
                etag: etag.map(str::to_string),
                body: body.into(),
            },
        );
    }

    fn url(&self, path: &str) -> String {
        format!("http://{}/{}", self.addr, path.trim_start_matches('/'))
    }
}

impl Drop for RegistryStubServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        let _ = std::net::TcpStream::connect(self.addr);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

async fn open_service(label: &str) -> (AppService, PathBuf) {
    let root = std::env::temp_dir().join(format!(
        "assetiweave-icon-registry-{label}-{}",
        Uuid::new_v4()
    ));
    fs::create_dir_all(&root).expect("create temp dir");
    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open service");
    (service, root)
}

async fn wait_task_terminal(
    service: &AppService,
    task_id: &str,
) -> asset_core::tasks::TaskSnapshot {
    // 高并发 nextest 调度下任务启动可能抖动；放宽等待窗口但仍在 slow-timeout 内严格校验终态。
    for _ in 0..1000 {
        if let Some(snap) = service.runtime.task_runtime().get(task_id) {
            if snap.state.is_terminal() {
                return snap;
            }
        }
        tokio::time::sleep(Duration::from_millis(15)).await;
    }
    panic!("timed out waiting for icon registry sync task {task_id}");
}

#[tokio::test(flavor = "multi_thread")]
async fn source_resolution_protocol_validation_save_reset_and_empty_silent_sync() {
    assert!(validate_icon_registry_url("https://cdn.example.com/icons.json").is_ok());
    assert!(validate_icon_registry_url("http://localhost:8080/icons.json").is_ok());
    assert!(validate_icon_registry_url("http://127.0.0.1:9000/icons.json").is_ok());
    assert!(validate_icon_registry_url("file:///tmp/icons.json").is_ok());
    assert!(validate_icon_registry_url("http://example.com/icons.json").is_err());
    assert!(validate_icon_registry_url("ftp://example.com/icons.json").is_err());
    assert!(validate_icon_registry_url("not-a-url").is_err());
    assert!(validate_icon_registry_url("   ").is_err());

    let (service, root) = open_service("settings").await;
    let initial = service
        .get_icon_registry_settings_with_env(None)
        .await
        .expect("initial settings");
    assert_eq!(initial.origin, "default");
    assert_eq!(initial.source, "");
    assert_eq!(initial.stored_source, None);

    // Silent sync when default URL is empty does not fail or bump Settings.
    let rev0 = service.state_revisions().await.expect("rev0");
    let handle = service
        .spawn_sync_icon_registry_task(None)
        .expect("spawn empty sync");
    let snap = wait_task_terminal(&service, handle.task_id()).await;
    assert_eq!(snap.state, TaskState::Succeeded, "{snap:?}");
    assert_eq!(
        snap.stages
            .iter()
            .map(|s| s.id.as_str())
            .collect::<Vec<_>>(),
        vec![stages::ICON_REGISTRY_FETCH, stages::ICON_REGISTRY_PERSIST]
    );
    let rev1 = service.state_revisions().await.expect("rev1");
    assert_eq!(
        rev1.revision(StateDomain::Settings),
        rev0.revision(StateDomain::Settings)
    );

    // Save database URL, verify origin = "database" and env precedence.
    let saved = service
        .set_icon_registry_source_with_env("https://icons.example.com/registry.json", None)
        .await
        .expect("save valid source");
    assert_eq!(saved.origin, "database");
    assert_eq!(saved.source, "https://icons.example.com/registry.json");
    assert_eq!(
        saved.stored_source.as_deref(),
        Some("https://icons.example.com/registry.json")
    );

    let env_overridden = service
        .get_icon_registry_settings_with_env(Some("http://127.0.0.1:4321/override.json"))
        .await
        .expect("env override");
    assert_eq!(env_overridden.origin, "env");
    assert_eq!(env_overridden.source, "http://127.0.0.1:4321/override.json");
    assert_eq!(
        env_overridden.stored_source.as_deref(),
        Some("https://icons.example.com/registry.json")
    );

    let reset = service
        .reset_icon_registry_source_with_env(None)
        .await
        .expect("reset source");
    assert_eq!(reset.origin, "default");
    assert_eq!(reset.source, "");
    assert_eq!(reset.stored_source, None);

    drop(service);
    fs::remove_dir_all(root).ok();
}

#[tokio::test(flavor = "multi_thread")]
async fn two_stage_sync_supports_inline_and_relative_svgs_etag_304_hash_diff_and_preserves_overrides(
) {
    let server = RegistryStubServer::start();
    server.set_route(
        "/assets/remote-rel.svg",
        "200 OK",
        None,
        "<svg viewBox=\"0 0 24 24\"><rect x=\"3\" y=\"3\" width=\"18\" height=\"18\" stroke=\"#222\"/></svg>",
    );
    let manifest_v1 = serde_json::json!({
        "schema_version": 1,
        "base_url": "/assets/",
        "icons": [
            {
                "id": "remote-inline",
                "display_name": "Remote Inline",
                "aliases": ["remote_inline_alias"],
                "accent_color": "#0EA5E9",
                "legacy_icon": "RI",
                "svg": "<svg viewBox=\"0 0 24 24\"><path d=\"M2 2h20v20H2z\" fill=\"#ff0000\"/></svg>"
            },
            {
                "id": "remote-rel",
                "display_name": "Remote Rel",
                "svg_url": "remote-rel.svg"
            },
            {
                "id": "claude",
                "display_name": "Claude Remote",
                "svg": "<svg viewBox=\"0 0 24 24\"><circle cx=\"12\" cy=\"12\" r=\"9\"/></svg>"
            },
            {
                "id": "bad-script",
                "display_name": "Bad Script",
                "svg": "<svg viewBox=\"0 0 24 24\"><script>alert(1)</script></svg>"
            },
            {
                "id": "cross-origin",
                "display_name": "Cross Origin",
                "svg_url": "https://other.example.com/icon.svg"
            }
        ]
    });
    server.set_route(
        "/icon-registry.json",
        "200 OK",
        Some("\"etag-v1\""),
        serde_json::to_string(&manifest_v1).expect("json"),
    );

    let (service, root) = open_service("pipeline").await;

    // User override on `claude` must never be overwritten by `remote` catalog writes.
    let user_svg = "<svg viewBox=\"0 0 24 24\"><polygon points=\"12,2 22,20 2,20\"/></svg>";
    service
        .set_brand_icon_override(SetBrandIconOverrideParams {
            brand_key: "claude".to_string(),
            svg_content: Some(user_svg.to_string()),
            display_icon: None,
            accent_color: Some("#654321".to_string()),
        })
        .await
        .expect("set user override");

    service
        .set_icon_registry_source_with_env(&server.url("/icon-registry.json"), None)
        .await
        .expect("set registry url");
    let rev_before_sync1 = service.state_revisions().await.expect("rev before sync1");

    // 1. First sync: persists 3 valid remote icons, skips script & cross-origin, bumps Settings once.
    let h1 = service
        .spawn_sync_icon_registry_task(None)
        .expect("spawn sync 1");
    let snap1 = wait_task_terminal(&service, h1.task_id()).await;
    assert_eq!(snap1.state, TaskState::Succeeded, "{snap1:?}");
    let rev_after_sync1 = service.state_revisions().await.expect("rev after sync1");
    assert_eq!(
        rev_after_sync1.revision(StateDomain::Settings),
        rev_before_sync1.revision(StateDomain::Settings) + 1
    );

    let view1 = service.list_brand_icons().await.expect("list icons");
    let inline = view1
        .icons
        .iter()
        .find(|i| i.brand_key == "remote-inline")
        .expect("remote-inline present");
    assert_eq!(inline.source, BrandIconSource::Remote);
    assert_eq!(inline.accent_color.as_deref(), Some("#0EA5E9"));
    assert_eq!(inline.legacy_icon, "RI");
    assert!(inline.svg_content.contains("currentColor"));
    assert!(inline.aliases.contains(&"remote-inline-alias".to_string()));

    let rel = view1
        .icons
        .iter()
        .find(|i| i.brand_key == "remote-rel")
        .expect("remote-rel present");
    assert_eq!(rel.source, BrandIconSource::Remote);
    assert!(rel.svg_content.contains("rect"));

    let claude = view1
        .icons
        .iter()
        .find(|i| i.brand_key == "claude")
        .expect("claude present");
    assert_eq!(claude.source, BrandIconSource::User);
    assert!(claude.customized);
    assert_eq!(claude.accent_color.as_deref(), Some("#654321"));

    assert!(view1.icons.iter().all(|i| i.brand_key != "bad-script"));
    assert!(view1.icons.iter().all(|i| i.brand_key != "cross-origin"));

    let settings1 = service
        .get_icon_registry_settings_with_env(None)
        .await
        .expect("settings1");
    assert_eq!(settings1.etag.as_deref(), Some("\"etag-v1\""));
    assert_eq!(settings1.last_synced_count, Some(3));
    assert!(settings1.last_synced_at.is_some());
    assert_eq!(settings1.last_error, None);

    // 2. Second sync with same ETag -> HTTP 304, zero Settings revision bump!
    let h2 = service
        .spawn_sync_icon_registry_task(None)
        .expect("spawn sync 2");
    let snap2 = wait_task_terminal(&service, h2.task_id()).await;
    assert_eq!(snap2.state, TaskState::Succeeded, "{snap2:?}");
    let rev_after_304 = service.state_revisions().await.expect("rev after 304");
    assert_eq!(
        rev_after_304.revision(StateDomain::Settings),
        rev_after_sync1.revision(StateDomain::Settings),
        "ETag 304 must never inflate settings revision"
    );
    assert!(server
        .if_none_match_seen
        .lock()
        .expect("inm")
        .iter()
        .any(|tag| tag == "\"etag-v1\""));

    // 3. Third sync: server bumps ETag to v2 with IDENTICAL manifest payload -> content_hash unchanged -> zero Settings bump!
    server.set_route(
        "/icon-registry.json",
        "200 OK",
        Some("\"etag-v2-same-body\""),
        serde_json::to_string(&manifest_v1).expect("json"),
    );
    let h3 = service
        .spawn_sync_icon_registry_task(None)
        .expect("spawn sync 3");
    let snap3 = wait_task_terminal(&service, h3.task_id()).await;
    assert_eq!(snap3.state, TaskState::Succeeded, "{snap3:?}");
    let rev_after_same_hash = service
        .state_revisions()
        .await
        .expect("rev after same hash");
    assert_eq!(
        rev_after_same_hash.revision(StateDomain::Settings),
        rev_after_304.revision(StateDomain::Settings),
        "identical content_hash rerun must not bump settings revision"
    );

    // 4. Fourth sync: SVG actually changes -> writes diff and advances Settings once!
    let mut manifest_v3 = manifest_v1.clone();
    manifest_v3["icons"][0]["svg"] = serde_json::Value::String(
        "<svg viewBox=\"0 0 24 24\"><circle cx=\"12\" cy=\"12\" r=\"10\"/></svg>".to_string(),
    );
    server.set_route(
        "/icon-registry.json",
        "200 OK",
        Some("\"etag-v3-changed\""),
        serde_json::to_string(&manifest_v3).expect("json"),
    );
    let h4 = service
        .spawn_sync_icon_registry_task(None)
        .expect("spawn sync 4");
    let snap4 = wait_task_terminal(&service, h4.task_id()).await;
    assert_eq!(snap4.state, TaskState::Succeeded, "{snap4:?}");
    let rev_after_change = service.state_revisions().await.expect("rev after change");
    assert_eq!(
        rev_after_change.revision(StateDomain::Settings),
        rev_after_same_hash.revision(StateDomain::Settings) + 1
    );

    drop(service);
    fs::remove_dir_all(root).ok();
}

#[tokio::test(flavor = "multi_thread")]
async fn file_url_manifest_loads_contained_relative_svg_and_blocks_path_traversal() {
    let (service, root) = open_service("file-url").await;
    let reg_dir = root.join("local-reg");
    fs::create_dir_all(reg_dir.join("svgs")).expect("mkdir");
    fs::write(
        reg_dir.join("svgs/local-agent.svg"),
        "<svg viewBox=\"0 0 24 24\"><rect x=\"2\" y=\"2\" width=\"20\" height=\"20\"/></svg>",
    )
    .expect("write svg");
    fs::write(
        root.join("outside.svg"),
        "<svg viewBox=\"0 0 24 24\"><circle cx=\"12\" cy=\"12\" r=\"5\"/></svg>",
    )
    .expect("write outside svg");

    let manifest_path = reg_dir.join("icon-registry.json");
    let manifest = serde_json::json!({
        "schema_version": 1,
        "icons": [
            {
                "id": "local-agent",
                "display_name": "Local Agent",
                "svg_url": "svgs/local-agent.svg"
            },
            {
                "id": "escaped-agent",
                "display_name": "Escaped",
                "svg_url": "../outside.svg"
            }
        ]
    });
    fs::write(&manifest_path, serde_json::to_vec(&manifest).expect("json"))
        .expect("write manifest");

    let file_url = reqwest::Url::from_file_path(&manifest_path)
        .expect("file url")
        .to_string();
    service
        .set_icon_registry_source_with_env(&file_url, None)
        .await
        .expect("set file url");

    let handle = service
        .spawn_sync_icon_registry_task(None)
        .expect("spawn file sync");
    let snap = wait_task_terminal(&service, handle.task_id()).await;
    assert_eq!(snap.state, TaskState::Succeeded, "{snap:?}");

    let view = service.list_brand_icons().await.expect("list icons");
    assert!(view.icons.iter().any(|i| i.brand_key == "local-agent"));
    assert!(view.icons.iter().all(|i| i.brand_key != "escaped-agent"));

    drop(service);
    fs::remove_dir_all(root).ok();
}

use super::*;
use crate::domain::BrandIconSource;
use crate::service::SetBrandIconOverrideParams;
use crate::test_support::AppService;
use asset_core::contracts::StateDomain;
use std::collections::BTreeMap;
use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Mutex;
use uuid::Uuid;

struct LocalIconServer {
    addr: std::net::SocketAddr,
    stop: Arc<AtomicBool>,
    hits: Arc<AtomicUsize>,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl LocalIconServer {
    fn start(routes: BTreeMap<String, &'static str>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
        listener.set_nonblocking(true).expect("nonblocking");
        let addr = listener.local_addr().expect("addr");
        let stop = Arc::new(AtomicBool::new(false));
        let stop_flag = Arc::clone(&stop);
        let hits = Arc::new(AtomicUsize::new(0));
        let hits_ref = Arc::clone(&hits);
        let routes = Arc::new(Mutex::new(routes));

        let handle = std::thread::spawn(move || {
            while !stop_flag.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                        let mut buf = [0u8; 2048];
                        let n = stream.read(&mut buf).unwrap_or(0);
                        let req = String::from_utf8_lossy(&buf[..n]);
                        let path = req
                            .lines()
                            .next()
                            .and_then(|line| line.split_whitespace().nth(1))
                            .unwrap_or("/");
                        hits_ref.fetch_add(1, Ordering::Relaxed);
                        let body = routes.lock().expect("routes").get(path).copied();
                        let reply = match body {
                            Some(svg) => format!(
                                "HTTP/1.1 200 OK\r\nContent-Type: image/svg+xml\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                                svg.len(),
                                svg
                            ),
                            None => "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                                .to_string(),
                        };
                        let _ = stream.write_all(reply.as_bytes());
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
            hits,
            handle: Some(handle),
        }
    }

    fn base_prefix(&self) -> String {
        format!("http://{}/", self.addr)
    }

    fn url(&self, path: &str) -> String {
        format!("http://{}/{}", self.addr, path.trim_start_matches('/'))
    }
}

impl Drop for LocalIconServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        let _ = std::net::TcpStream::connect(self.addr);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

async fn open_service(label: &str) -> (AppService, std::path::PathBuf) {
    let root = std::env::temp_dir().join(format!(
        "assetiweave-acp-icon-cache-{label}-{}",
        Uuid::new_v4()
    ));
    fs::create_dir_all(&root).expect("create temp dir");
    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open service");
    (service, root)
}

#[tokio::test(flavor = "multi_thread")]
async fn caches_valid_longtail_acp_svgs_skips_builtin_aliases_text_and_untrusted_urls() {
    let mut routes = BTreeMap::new();
    routes.insert(
        "/cline.svg".to_string(),
        "<svg viewBox=\"0 0 24 24\"><path d=\"M2 2h20v20H2z\" fill=\"#000\"/></svg>",
    );
    routes.insert(
        "/dirac.svg".to_string(),
        "<svg viewBox=\"0 0 24 24\"><text x=\"2\" y=\"14\">D</text></svg>",
    );
    routes.insert(
        "/opencode-v2.svg".to_string(),
        "<svg viewBox=\"0 0 24 24\"><circle cx=\"12\" cy=\"12\" r=\"9\"/></svg>",
    );
    let server = LocalIconServer::start(routes);
    let (service, root) = open_service("acp-cache").await;

    // Seed a user override for `goose` beforehand to verify it stays customized.
    service
        .set_brand_icon_override(SetBrandIconOverrideParams {
            brand_key: "goose".to_string(),
            svg_content: Some("<svg viewBox=\"0 0 24 24\"><rect x=\"4\" y=\"4\" width=\"16\" height=\"16\"/></svg>".to_string()),
            display_icon: None,
            accent_color: Some("#abcdef".to_string()),
        })
        .await
        .expect("set goose override");
    let baseline = service.state_revisions().await.expect("baseline rev");

    let candidates = vec![
        // Long-tail valid entry -> cached as AcpMarket.
        AcpMarketIconCandidate {
            id: "cline".to_string(),
            display_name: "Cline".to_string(),
            icon_url: Some(server.url("/cline.svg")),
        },
        // Builtin alias -> skipped BEFORE network request.
        AcpMarketIconCandidate {
            id: "opencode-v2".to_string(),
            display_name: "OpenCode".to_string(),
            icon_url: Some(server.url("/opencode-v2.svg")),
        },
        // Contains <text> -> fetched & rejected by svg_sanitizer, not written.
        AcpMarketIconCandidate {
            id: "dirac".to_string(),
            display_name: "Dirac".to_string(),
            icon_url: Some(server.url("/dirac.svg")),
        },
        // Untrusted third-party URL -> skipped without HTTP request.
        AcpMarketIconCandidate {
            id: "evil-agent".to_string(),
            display_name: "Evil".to_string(),
            icon_url: Some("https://untrusted.example.com/icon.svg".to_string()),
        },
        // Goose already has a user override + custom URL -> cache stores underlying acp_market if trusted, without losing user override.
        AcpMarketIconCandidate {
            id: "goose".to_string(),
            display_name: "Goose".to_string(),
            icon_url: Some(server.url("/cline.svg")),
        },
    ];

    let allowed = vec![server.base_prefix()];
    let written = service
        .cache_acp_market_icons(&candidates, &allowed)
        .await
        .expect("cache acp icons");
    assert_eq!(written, 2); // cline + goose underlying catalog
                            // `opencode-v2` and `evil-agent` never hit HTTP; only cline, dirac, goose fetched.
    assert_eq!(server.hits.load(Ordering::Relaxed), 3);

    let after = service.state_revisions().await.expect("after rev");
    assert_eq!(
        after.revision(StateDomain::Settings),
        baseline.revision(StateDomain::Settings) + 1
    );

    let view = service.list_brand_icons().await.expect("list icons");
    let cline = view
        .icons
        .iter()
        .find(|entry| entry.brand_key == "cline")
        .expect("cline cached");
    assert_eq!(cline.source, BrandIconSource::AcpMarket);
    assert!(cline.svg_content.contains("currentColor"));
    assert!(view
        .icons
        .iter()
        .all(|entry| entry.brand_key != "opencode-v2"));
    assert!(view.icons.iter().all(|entry| entry.brand_key != "dirac"));
    assert!(view
        .icons
        .iter()
        .all(|entry| entry.brand_key != "evil-agent"));

    let goose = view
        .icons
        .iter()
        .find(|entry| entry.brand_key == "goose")
        .expect("goose");
    assert_eq!(goose.source, BrandIconSource::User);
    assert!(goose.customized);
    assert_eq!(goose.accent_color.as_deref(), Some("#abcdef"));

    // Resetting goose override falls back to cached acp_market icon cleanly.
    let after_reset = service
        .reset_brand_icon_override("goose")
        .await
        .expect("reset goose");
    let goose_fallback = after_reset
        .icons
        .iter()
        .find(|entry| entry.brand_key == "goose")
        .expect("goose fallback");
    assert_eq!(goose_fallback.source, BrandIconSource::AcpMarket);
    assert!(!goose_fallback.customized);

    // Second run with already-cached entries makes zero HTTP hits for cline/goose and does not bump Settings.
    let rev_before_second = service.state_revisions().await.expect("rev before second");
    let hits_before = server.hits.load(Ordering::Relaxed);
    let written_second = service
        .cache_acp_market_icons(&candidates, &allowed)
        .await
        .expect("second cache pass");
    assert_eq!(written_second, 0);
    // Only uncached `dirac` (because its previous SVG was rejected) attempts HTTP; cline & goose are skipped.
    assert_eq!(server.hits.load(Ordering::Relaxed), hits_before + 1);
    let rev_after_second = service.state_revisions().await.expect("rev after second");
    assert_eq!(
        rev_after_second.revision(StateDomain::Settings),
        rev_before_second.revision(StateDomain::Settings)
    );

    drop(service);
    fs::remove_dir_all(root).ok();
}

#[tokio::test(flavor = "multi_thread")]
async fn spawn_acp_market_icon_cache_if_needed_runs_shadow_pipeline_and_skips_when_warm() {
    let mut routes = BTreeMap::new();
    routes.insert(
        "/amp.svg".to_string(),
        "<svg viewBox=\"0 0 24 24\"><circle cx=\"12\" cy=\"12\" r=\"8\"/></svg>",
    );
    let server = LocalIconServer::start(routes);
    let (service, root) = open_service("shadow-spawn").await;

    let candidates = vec![AcpMarketIconCandidate {
        id: "amp".to_string(),
        display_name: "Amp".to_string(),
        icon_url: Some(server.url("/amp.svg")),
    }];
    let allowed = vec![server.base_prefix()];

    let spawned = service
        .spawn_acp_market_icon_cache_if_needed(candidates.clone(), allowed.clone())
        .await
        .expect("spawn cache");
    assert!(spawned);

    // Wait for the background shadow task to finish (allow scheduling jitter under concurrent nextest load).
    let mut cached = false;
    for _ in 0..600 {
        let view = service.list_brand_icons().await.expect("list");
        if view.icons.iter().any(|entry| entry.brand_key == "amp") {
            cached = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    assert!(cached, "background shadow task must populate amp icon");

    // Now that amp is cached, passive check returns false immediately without spawning.
    let spawned_again = service
        .spawn_acp_market_icon_cache_if_needed(candidates, allowed)
        .await
        .expect("warm check");
    assert!(!spawned_again);

    drop(service);
    fs::remove_dir_all(root).ok();
}

use assert_cmd::Command;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use std::thread;
use std::time::Duration;

fn current_target_triple() -> &'static str {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("linux", "x86_64") => "x86_64-unknown-linux-gnu",
        ("linux", "aarch64") => "aarch64-unknown-linux-gnu",
        ("macos", "aarch64") => "aarch64-apple-darwin",
        ("macos", "x86_64") => "x86_64-apple-darwin",
        ("windows", "x86_64") => "x86_64-pc-windows-msvc",
        other => panic!("unsupported test target: {other:?}"),
    }
}

fn sha256_hex(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn build_archive(payload: &[u8]) -> (Vec<u8>, &'static str, &'static str) {
    #[cfg(not(windows))]
    {
        use flate2::write::GzEncoder;
        use flate2::Compression;

        let mut enc = GzEncoder::new(Vec::new(), Compression::fast());
        {
            let mut builder = tar::Builder::new(&mut enc);
            let mut header = tar::Header::new_gnu();
            header.set_size(payload.len() as u64);
            header.set_mode(0o755);
            header.set_cksum();
            builder.append_data(&mut header, "aiwc", payload).unwrap();
            builder.finish().unwrap();
        }
        (enc.finish().unwrap(), "tar.gz", "aiwc")
    }
    #[cfg(windows)]
    {
        let mut buf = std::io::Cursor::new(Vec::new());
        {
            let mut writer = zip::ZipWriter::new(&mut buf);
            let opts = zip::write::SimpleFileOptions::default();
            writer.start_file("aiwc.exe", opts).unwrap();
            writer.write_all(payload).unwrap();
            writer.finish().unwrap();
        }
        (buf.into_inner(), "zip", "aiwc.exe")
    }
}

struct MockServer {
    base_url: String,
    stop: Arc<AtomicBool>,
    handle: Option<thread::JoinHandle<()>>,
}

impl MockServer {
    fn start(routes: HashMap<String, (&'static str, Vec<u8>)>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind mock server");
        listener.set_nonblocking(true).unwrap();
        let addr = listener.local_addr().unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let stop_flag = stop.clone();
        let handle = thread::spawn(move || {
            while !stop_flag.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let _ = stream.set_nonblocking(false);
                        let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                        let mut req_buf = [0u8; 4096];
                        let n = stream.read(&mut req_buf).unwrap_or(0);
                        let req = String::from_utf8_lossy(&req_buf[..n]);
                        let path = req
                            .lines()
                            .next()
                            .and_then(|line| line.split_whitespace().nth(1))
                            .unwrap_or("/");
                        if let Some((ctype, body)) = routes.get(path) {
                            let resp = format!(
                                "HTTP/1.1 200 OK\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                                body.len()
                            );
                            let _ = stream.write_all(resp.as_bytes());
                            let _ = stream.write_all(body);
                        } else {
                            let _ = stream.write_all(
                                b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                            );
                        }
                        let _ = stream.flush();
                    }
                    Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(10));
                    }
                    Err(_) => break,
                }
            }
        });
        Self {
            base_url: format!("http://{addr}"),
            stop,
            handle: Some(handle),
        }
    }
}

impl Drop for MockServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

fn isolated_cmd(
    bin: &std::path::Path,
    home: &std::path::Path,
    db_path: &std::path::Path,
) -> Command {
    let mut cmd = Command::new(bin);
    cmd.env("HOME", home)
        .env("ASSETIWEAVE_HOME", home)
        .env("ASSETIWEAVE_DB_PATH", db_path)
        .env("NO_PROXY", "127.0.0.1,localhost")
        .env_remove("HTTP_PROXY")
        .env_remove("HTTPS_PROXY")
        .env_remove("ALL_PROXY")
        .env_remove("http_proxy")
        .env_remove("https_proxy")
        .env_remove("all_proxy");
    cmd
}

#[test]
fn update_check_and_version_check_are_static_without_db() {
    let payload = b"#!/bin/sh\necho mock-v99\n";
    let (archive, format, _) = build_archive(payload);
    let sha = sha256_hex(&archive);
    let target = current_target_triple();

    let server_archive = archive.clone();
    let mut routes = HashMap::new();
    routes.insert(
        "/archive".to_string(),
        ("application/octet-stream", server_archive),
    );
    let server = MockServer::start(routes);
    // Spin up a second server carrying the real URL pointing to the first server.
    let manifest_body = serde_json::to_vec(&serde_json::json!({
        "schema_version": 1,
        "version": "99.0.0",
        "tag": "v99.0.0",
        "targets": {
            target: {
                "url": format!("{}/archive", server.base_url),
                "sha256": sha,
                "format": format
            }
        }
    }))
    .unwrap();
    let mut m_routes = HashMap::new();
    m_routes.insert(
        "/cli-manifest.json".to_string(),
        ("application/json", manifest_body),
    );
    let manifest_server = MockServer::start(m_routes);

    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("must-not-exist.db");
    let bin = assert_cmd::cargo::cargo_bin("aiwc");
    let url = format!("{}/cli-manifest.json", manifest_server.base_url);

    let out = isolated_cmd(&bin, dir.path(), &db_path)
        .args([
            "update",
            "--check",
            "--manifest-url",
            &url,
            "--format",
            "json",
        ])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let json: Value = serde_json::from_slice(&out).unwrap();
    assert_eq!(json["ok"], true);
    assert_eq!(json["data"]["update_available"], true);
    assert_eq!(json["data"]["latest"], "99.0.0");
    assert_eq!(json["data"]["action"], "update_available");
    assert!(!db_path.exists(), "update --check must not create app.db");

    let ver_out = isolated_cmd(&bin, dir.path(), &db_path)
        .args([
            "version",
            "--check-updates",
            "--manifest-url",
            &url,
            "--format",
            "json",
        ])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let ver_json: Value = serde_json::from_slice(&ver_out).unwrap();
    assert_eq!(ver_json["ok"], true);
    assert_eq!(ver_json["data"]["update_available"], true);
    assert!(
        !db_path.exists(),
        "version --check-updates must not create app.db"
    );
}

#[test]
fn update_reports_up_to_date_when_manifest_matches_current() {
    let target = current_target_triple();
    let manifest_body = serde_json::to_vec(&serde_json::json!({
        "schema_version": 1,
        "version": env!("CARGO_PKG_VERSION"),
        "tag": format!("v{}", env!("CARGO_PKG_VERSION")),
        "targets": {
            target: {
                "url": "http://127.0.0.1:9/unused",
                "sha256": "0".repeat(64),
                "format": if cfg!(windows) { "zip" } else { "tar.gz" }
            }
        }
    }))
    .unwrap();
    let mut routes = HashMap::new();
    routes.insert(
        "/cli-manifest.json".to_string(),
        ("application/json", manifest_body),
    );
    let server = MockServer::start(routes);

    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("no.db");
    let bin = assert_cmd::cargo::cargo_bin("aiwc");
    let url = format!("{}/cli-manifest.json", server.base_url);

    let out = isolated_cmd(&bin, dir.path(), &db_path)
        .args([
            "update",
            "--check",
            "--manifest-url",
            &url,
            "--format",
            "json",
        ])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let json: Value = serde_json::from_slice(&out).unwrap();
    assert_eq!(json["ok"], true);
    assert_eq!(json["data"]["update_available"], false);
    assert_eq!(json["data"]["action"], "up_to_date");
}

#[test]
fn update_rejects_sha256_mismatch_and_desktop_managed_without_force() {
    let payload = b"#!/bin/sh\necho replaced-v99\n";
    let (archive, format, bin_name) = build_archive(payload);
    let real_sha = sha256_hex(&archive);
    let target = current_target_triple();

    let mut a_routes = HashMap::new();
    a_routes.insert(
        "/archive".to_string(),
        ("application/octet-stream", archive),
    );
    let archive_server = MockServer::start(a_routes);

    let bad_manifest = serde_json::to_vec(&serde_json::json!({
        "schema_version": 1,
        "version": "99.0.0",
        "tag": "v99.0.0",
        "targets": {
            target: {
                "url": format!("{}/archive", archive_server.base_url),
                "sha256": "f".repeat(64),
                "format": format
            }
        }
    }))
    .unwrap();
    let good_manifest = serde_json::to_vec(&serde_json::json!({
        "schema_version": 1,
        "version": "99.0.0",
        "tag": "v99.0.0",
        "targets": {
            target: {
                "url": format!("{}/archive", archive_server.base_url),
                "sha256": real_sha,
                "format": format
            }
        }
    }))
    .unwrap();
    let mut m_routes = HashMap::new();
    m_routes.insert("/bad.json".to_string(), ("application/json", bad_manifest));
    m_routes.insert(
        "/good.json".to_string(),
        ("application/json", good_manifest),
    );
    let manifest_server = MockServer::start(m_routes);

    let dir = tempfile::tempdir().unwrap();
    let bin_dir = dir.path().join("bin");
    std::fs::create_dir_all(&bin_dir).unwrap();
    let copied_bin = bin_dir.join(bin_name);
    std::fs::copy(assert_cmd::cargo::cargo_bin("aiwc"), &copied_bin).unwrap();
    let original_bytes = std::fs::read(&copied_bin).unwrap();
    let db_path = dir.path().join("no.db");

    // 1. SHA256 mismatch leaves copied binary intact.
    let bad_url = format!("{}/bad.json", manifest_server.base_url);
    let err = isolated_cmd(&copied_bin, dir.path(), &db_path)
        .args([
            "update",
            "--yes",
            "--manifest-url",
            &bad_url,
            "--format",
            "json",
        ])
        .assert()
        .failure();
    let err_json: Value = serde_json::from_slice(&err.get_output().stdout).unwrap_or_else(|e| {
        panic!(
            "expected JSON error envelope on stdout ({e}); stdout={:?}, stderr={:?}",
            String::from_utf8_lossy(&err.get_output().stdout),
            String::from_utf8_lossy(&err.get_output().stderr)
        )
    });
    assert_eq!(err_json["ok"], false);
    assert!(
        err_json["error"]["message"]
            .as_str()
            .unwrap_or_default()
            .contains("SHA256 mismatch"),
        "unexpected error envelope: {err_json}"
    );
    assert_eq!(std::fs::read(&copied_bin).unwrap(), original_bytes);

    // 2. Desktop-managed metadata blocks update without --force.
    let desktop_app = dir.path().join("AssetIWeave.app");
    std::fs::write(&desktop_app, b"app").unwrap();
    let meta = serde_json::json!({
        "schema_version": 1,
        "managed_by": "desktop",
        "installed_version": "0.7.0",
        "installed_sha256": "a".repeat(64),
        "install_path": copied_bin.to_string_lossy(),
        "desktop_app_path": desktop_app.to_string_lossy(),
        "path_auto_configured_once": true,
        "updated_at": "2026-12-29T00:00:00Z"
    });
    std::fs::write(
        dir.path().join("cli-install-meta.json"),
        serde_json::to_vec(&meta).unwrap(),
    )
    .unwrap();

    let good_url = format!("{}/good.json", manifest_server.base_url);
    let guard_err = isolated_cmd(&copied_bin, dir.path(), &db_path)
        .args([
            "update",
            "--yes",
            "--manifest-url",
            &good_url,
            "--format",
            "json",
        ])
        .assert()
        .failure();
    let guard_json: Value =
        serde_json::from_slice(&guard_err.get_output().stdout).unwrap_or_else(|e| {
            panic!(
                "expected JSON error envelope on stdout ({e}); stdout={:?}, stderr={:?}",
                String::from_utf8_lossy(&guard_err.get_output().stdout),
                String::from_utf8_lossy(&guard_err.get_output().stderr)
            )
        });
    assert_eq!(guard_json["ok"], false);
    assert!(
        guard_json["error"]["message"]
            .as_str()
            .unwrap_or_default()
            .contains("managed by AssetIWeave Desktop"),
        "unexpected error envelope: {guard_json}"
    );
    assert_eq!(std::fs::read(&copied_bin).unwrap(), original_bytes);

    // 3. --yes --force performs atomic self-replace on the copied binary only.
    let ok_out = isolated_cmd(&copied_bin, dir.path(), &db_path)
        .args([
            "update",
            "--yes",
            "--force",
            "--manifest-url",
            &good_url,
            "--format",
            "json",
        ])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let ok_json: Value = serde_json::from_slice(&ok_out).unwrap();
    assert_eq!(ok_json["ok"], true);
    assert_eq!(ok_json["data"]["action"], "updated");
    assert_eq!(ok_json["data"]["managed_by"], "standalone");
    assert_eq!(std::fs::read(&copied_bin).unwrap(), payload);

    let updated_meta: Value =
        serde_json::from_slice(&std::fs::read(dir.path().join("cli-install-meta.json")).unwrap())
            .unwrap();
    assert_eq!(updated_meta["managed_by"], "standalone");
    assert_eq!(updated_meta["installed_version"], "99.0.0");
    assert_eq!(updated_meta["path_auto_configured_once"], true);
    assert!(updated_meta.get("desktop_app_path").is_none());
}

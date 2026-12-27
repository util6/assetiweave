//! Test-only HTTP registry mock for the adapter catalog transport.
//!
//! The conversation adapter catalog chain must be exercised through a real
//! socket, a real `reqwest` stack and real `If-None-Match` revalidation —
//! hand-rolled handlers that short-circuit the client prove nothing about the
//! transport under test. This mock is therefore a plain `std::net::TcpListener`
//! on an ephemeral port that speaks just enough HTTP/1.1 for the registry
//! client: one request per connection, `Connection: close`, optional `ETag` and
//! `304 Not Modified`.
//!
//! `plugin_manager::test_support` offers an equivalent mock, but it lives
//! behind that crate's `cfg(test)` and is therefore not linkable from
//! `asset_core`; this module is the local equivalent.
//!
//! Every socket is bound to `127.0.0.1` and every document is served from
//! memory, so nothing here can touch the network or the user's home.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

/// One request observed by the mock.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MockRequest {
    /// Request target, including any query string.
    pub path: String,
    /// Validator the client sent, if any.
    pub if_none_match: Option<String>,
}

/// A document served by the mock, together with its validator.
#[derive(Debug, Clone)]
struct MockDocument {
    body: Vec<u8>,
    etag: String,
}

/// Loopback registry server serving a fixed path → document map.
pub struct MockRegistry {
    addr: SocketAddr,
    stop: Arc<AtomicBool>,
    requests: Arc<Mutex<Vec<MockRequest>>>,
    handle: Option<JoinHandle<()>>,
}

impl MockRegistry {
    /// Starts a server answering `documents` (path → body).
    ///
    /// The `ETag` is derived from the body, so changing a body invalidates the
    /// client's cached validator exactly like a real publish would.
    pub fn start(documents: &[(&str, &str)]) -> Self {
        let documents = documents
            .iter()
            .map(|(path, body)| {
                let normalized = normalize_path(path);
                (
                    normalized.clone(),
                    MockDocument {
                        etag: format!("\"{}\"", body_etag(body)),
                        body: body.as_bytes().to_vec(),
                    },
                )
            })
            .collect::<HashMap<_, _>>();

        let listener = TcpListener::bind("127.0.0.1:0").expect("bind mock registry");
        let addr = listener.local_addr().expect("mock registry addr");
        listener
            .set_nonblocking(true)
            .expect("non-blocking mock registry");

        let stop = Arc::new(AtomicBool::new(false));
        let requests = Arc::new(Mutex::new(Vec::new()));
        let documents = Arc::new(documents);

        let thread_stop = Arc::clone(&stop);
        let thread_requests = Arc::clone(&requests);
        let handle = std::thread::spawn(move || {
            while !thread_stop.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        let _ = stream.set_nonblocking(false);
                        let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                        serve(stream, &documents, &thread_requests);
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    Err(_) => break,
                }
            }
        });

        Self {
            addr,
            stop,
            requests,
            handle: Some(handle),
        }
    }

    /// Absolute URL of `path` on this server.
    pub fn url(&self, path: &str) -> String {
        format!("http://{}/{}", self.addr, normalize_path(path))
    }

    /// Requests observed so far, in arrival order.
    pub fn requests(&self) -> Vec<MockRequest> {
        self.requests.lock().expect("mock requests").clone()
    }

    /// Stops listening so later connections are refused.
    pub fn shutdown(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for MockRegistry {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn normalize_path(path: &str) -> String {
    path.trim_start_matches('/').to_string()
}

fn body_etag(body: &str) -> String {
    // FNV-1a: stable across runs and enough to distinguish fixtures.
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for byte in body.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{hash:016x}")
}

fn serve(
    mut stream: TcpStream,
    documents: &HashMap<String, MockDocument>,
    requests: &Mutex<Vec<MockRequest>>,
) {
    let Some(request) = read_request(&mut stream) else {
        return;
    };
    let document = documents.get(&request.path);
    let revalidated = document.is_some_and(|document| {
        request
            .if_none_match
            .as_deref()
            .is_some_and(|etag| etag == document.etag)
    });
    requests.lock().expect("mock requests").push(request);

    let head = match (revalidated, document) {
        (true, Some(document)) => format!(
            "HTTP/1.1 304 Not Modified\r\nETag: {}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            document.etag
        ),
        (_, Some(document)) => format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nETag: {}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            document.etag,
            document.body.len()
        ),
        (_, None) => "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            .to_string(),
    };
    let _ = stream.write_all(head.as_bytes());
    if !head.starts_with("HTTP/1.1 200") {
        let _ = stream.flush();
        return;
    }
    if let Some(document) = document {
        let _ = stream.write_all(&document.body);
    }
    let _ = stream.flush();
}

fn read_request(stream: &mut TcpStream) -> Option<MockRequest> {
    let mut buffer = Vec::new();
    let mut chunk = [0_u8; 512];
    loop {
        let read = stream.read(&mut chunk).ok()?;
        if read == 0 {
            break;
        }
        buffer.extend_from_slice(&chunk[..read]);
        if buffer.windows(4).any(|window| window == b"\r\n\r\n") {
            break;
        }
        if buffer.len() > 64 * 1024 {
            break;
        }
    }
    if buffer.is_empty() {
        return None;
    }
    let head = String::from_utf8_lossy(&buffer).into_owned();
    let mut lines = head.lines();
    let path = lines.next()?.split_whitespace().nth(1)?.to_string();
    let mut if_none_match = None;
    for line in lines {
        if let Some((name, value)) = line.split_once(':') {
            if name.eq_ignore_ascii_case("if-none-match") {
                if_none_match = Some(value.trim().to_string());
            }
        }
    }
    Some(MockRequest {
        path: normalize_path(&path),
        if_none_match,
    })
}

/// A loopback address that is bound and immediately released.
///
/// Connections to it are refused, which is how "the machine is offline" is
/// represented without depending on a remote host.
pub fn unreachable_url(path: &str) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind placeholder");
    let addr = listener.local_addr().expect("placeholder addr");
    drop(listener);
    format!("http://{addr}/{}", normalize_path(path))
}

/// A minimal, schema-valid adapter catalog index for the given packages.
///
/// Each package advertises one stable release and a *relative* `history_url`,
/// which is what the real published catalog does.
pub fn sample_index(packages: &[(&str, &str, &str)]) -> String {
    let entries = packages
        .iter()
        .map(|(package_id, _adapter_id, version)| {
            serde_json::json!({
                "package_id": package_id,
                "stable_version": version,
                "beta_version": null,
                "history_url": format!("history/{package_id}.json"),
            })
        })
        .collect::<Vec<_>>();
    serde_json::json!({ "schema_version": 2, "packages": entries }).to_string()
}

/// A minimal, schema-valid adapter catalog history holding exactly one release.
pub fn sample_history(package_id: &str, adapter_id: &str, version: &str) -> String {
    serde_json::json!({
        "schema_version": 2,
        "package_id": package_id,
        "adapter_id": adapter_id,
        "name": format!("Sample {adapter_id}"),
        "publisher": "Example",
        "record_kind": "session",
        "releases": [{
            "version": version,
            "channel": "stable",
            "released_at": "2026-12-01T00:00:00Z",
            "core_compatibility": ">=0.5.0, <1.0.0",
            "artifact_url": format!("https://example.test/{package_id}-{version}-universal.zip"),
            "artifact_size": 1024,
            "artifact_sha256": "a".repeat(64),
            "changelog_markdown": "## Sample",
            "runtime_protocol": "embedded-js",
            "source": { "type": "github", "url": format!("https://example.test/{adapter_id}") }
        }]
    })
    .to_string()
}

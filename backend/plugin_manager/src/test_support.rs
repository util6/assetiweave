//! Test-only helpers: a hand-rolled HTTP/1.1 mock registry and temp homes.
//!
//! The mock is built on `tokio::net` rather than a mocking crate so the client
//! is exercised through a real socket, a real `reqwest` stack and real timeouts.
//! Nothing here is compiled outside `cfg(test)`.

use std::net::SocketAddr;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use sha2::{Digest, Sha256};
use tempfile::TempDir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::oneshot;

/// How long a [`MockReply::Stall`] keeps the socket open without answering.
const STALL: Duration = Duration::from_secs(30);

/// A request observed by the mock server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MockRequest {
    /// Request path, including any query string.
    pub path: String,
    /// Value the client sent for `If-None-Match`, if it sent one.
    pub if_none_match: Option<String>,
}

impl MockRequest {
    /// Whether the request carried a conditional validator.
    pub fn is_conditional(&self) -> bool {
        self.if_none_match.is_some()
    }
}

/// Canned response produced by a mock handler.
#[derive(Debug, Clone)]
pub enum MockReply {
    /// A body response with an optional `ETag`.
    Document {
        status: u16,
        body: Vec<u8>,
        etag: Option<String>,
    },
    /// `302 Found` pointing at `location`.
    Redirect { location: String },
    /// Accept the socket and never answer (drives client timeouts).
    Stall,
    /// Accept the socket and close it without answering.
    HangUp,
}

impl MockReply {
    /// `200 OK` with an `ETag`.
    pub fn ok(body: impl Into<Vec<u8>>, etag: &str) -> Self {
        Self::Document {
            status: 200,
            body: body.into(),
            etag: Some(etag.to_string()),
        }
    }

    /// `200 OK` without an `ETag`.
    pub fn ok_without_etag(body: impl Into<Vec<u8>>) -> Self {
        Self::Document {
            status: 200,
            body: body.into(),
            etag: None,
        }
    }

    /// `304 Not Modified`.
    pub fn not_modified() -> Self {
        Self::Document {
            status: 304,
            body: Vec::new(),
            etag: None,
        }
    }

    /// Any status without a body.
    pub fn status(status: u16) -> Self {
        Self::Document {
            status,
            body: Vec::new(),
            etag: None,
        }
    }
}

/// A local HTTP server that answers with whatever the handler returns.
pub struct MockRegistryServer {
    addr: SocketAddr,
    requests: Arc<Mutex<Vec<MockRequest>>>,
    shutdown: Option<oneshot::Sender<()>>,
    task: Option<tokio::task::JoinHandle<()>>,
}

impl MockRegistryServer {
    /// Starts a server that consults `handler` for every request.
    pub async fn start<F>(handler: F) -> Self
    where
        F: Fn(&MockRequest) -> MockReply + Send + Sync + 'static,
    {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind mock");
        let addr = listener.local_addr().expect("mock addr");
        let requests = Arc::new(Mutex::new(Vec::new()));
        let recorded = Arc::clone(&requests);
        let handler = Arc::new(handler);
        let (shutdown, mut shutdown_rx) = oneshot::channel();

        let task = tokio::spawn(async move {
            loop {
                let accepted = tokio::select! {
                    biased;
                    _ = &mut shutdown_rx => break,
                    accepted = listener.accept() => accepted,
                };
                let Ok((mut stream, _)) = accepted else {
                    break;
                };
                let recorded = Arc::clone(&recorded);
                let handler = Arc::clone(&handler);
                tokio::spawn(async move {
                    let Some(request) = read_request(&mut stream).await else {
                        return;
                    };
                    let reply = handler(&request);
                    recorded.lock().expect("requests").push(request);
                    write_reply(&mut stream, reply).await;
                });
            }
        });

        Self {
            addr,
            requests,
            shutdown: Some(shutdown),
            task: Some(task),
        }
    }

    /// URL of `path` on this server.
    pub fn url(&self, path: &str) -> String {
        format!("http://{}/{}", self.addr, path.trim_start_matches('/'))
    }

    /// Number of requests the server answered (or stalled on).
    pub fn request_count(&self) -> usize {
        self.requests.lock().expect("requests").len()
    }

    /// All requests observed so far, in arrival order.
    pub fn requests(&self) -> Vec<MockRequest> {
        self.requests.lock().expect("requests").clone()
    }
}

impl Drop for MockRegistryServer {
    fn drop(&mut self) {
        if let Some(shutdown) = self.shutdown.take() {
            let _ = shutdown.send(());
        }
        if let Some(task) = self.task.take() {
            task.abort();
        }
    }
}

/// An address that is bound and then released, so connections are refused.
///
/// Represents "the network is gone" without depending on a remote host.
pub fn unreachable_url() -> String {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
    let addr = listener.local_addr().expect("addr");
    drop(listener);
    format!("http://{addr}/index.json")
}

/// A temporary `ASSETIWEAVE_HOME`.
pub fn temp_home() -> TempDir {
    TempDir::new().expect("temp home")
}

async fn read_request(stream: &mut TcpStream) -> Option<MockRequest> {
    let mut buffer = Vec::new();
    let mut chunk = [0_u8; 512];
    loop {
        let read = stream.read(&mut chunk).await.ok()?;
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
    let path = lines
        .next()?
        .split_whitespace()
        .nth(1)
        .unwrap_or("/")
        .to_string();
    let mut if_none_match = None;
    for line in lines {
        if let Some((name, value)) = line.split_once(':') {
            if name.eq_ignore_ascii_case("if-none-match") {
                if_none_match = Some(value.trim().to_string());
            }
        }
    }
    Some(MockRequest {
        path,
        if_none_match,
    })
}

async fn write_reply(stream: &mut TcpStream, reply: MockReply) {
    let (head, body) = match reply {
        MockReply::Stall => {
            tokio::time::sleep(STALL).await;
            return;
        }
        MockReply::HangUp => return,
        MockReply::Redirect { location } => (
            format!("HTTP/1.1 302 Found\r\nLocation: {location}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"),
            Vec::new(),
        ),
        MockReply::Document { status, body, etag } => {
            let reason = reason_phrase(status);
            let etag_header = match etag {
                Some(etag) => format!("ETag: {etag}\r\n"),
                None => String::new(),
            };
            let head = format!(
                "HTTP/1.1 {status} {reason}\r\nContent-Length: {}\r\n{etag_header}Connection: close\r\n\r\n",
                body.len()
            );
            (head, body)
        }
    };
    let _ = stream.write_all(head.as_bytes()).await;
    if !body.is_empty() {
        let _ = stream.write_all(&body).await;
    }
    let _ = stream.flush().await;
}

fn reason_phrase(status: u16) -> &'static str {
    match status {
        200 => "OK",
        304 => "Not Modified",
        302 => "Found",
        404 => "Not Found",
        500 => "Internal Server Error",
        _ => "Unknown",
    }
}

/// Counts requests so a test can assert a code path never touched the network.
pub struct RequestCounter(Arc<AtomicUsize>);

impl RequestCounter {
    /// Wraps a fresh counter.
    pub fn new() -> Self {
        Self(Arc::new(AtomicUsize::new(0)))
    }

    /// Records one request.
    pub fn bump(&self) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }

    /// Total requests recorded.
    pub fn count(&self) -> usize {
        self.0.load(Ordering::SeqCst)
    }
}

impl Default for RequestCounter {
    fn default() -> Self {
        Self::new()
    }
}

// -- archive building ---------------------------------------------------------

/// One entry intended for a synthetic `.zip` or `.tar.gz`.
#[derive(Debug, Clone)]
pub struct ArchiveEntry {
    /// Path inside the archive, verbatim (may be hostile on purpose).
    pub name: String,
    /// File body; for links this is the link target.
    pub bytes: Vec<u8>,
    /// Unix mode, when the test cares about it.
    pub unix_mode: Option<u32>,
    /// Whether the entry is a directory.
    pub is_dir: bool,
    /// Whether the entry is a symlink.
    pub is_symlink: bool,
}

impl ArchiveEntry {
    /// A regular file at the default mode.
    pub fn file(name: impl Into<String>, bytes: impl Into<Vec<u8>>) -> Self {
        Self {
            name: name.into(),
            bytes: bytes.into(),
            unix_mode: None,
            is_dir: false,
            is_symlink: false,
        }
    }

    /// A regular file with the executable bit set.
    pub fn executable(name: impl Into<String>, bytes: impl Into<Vec<u8>>) -> Self {
        Self {
            unix_mode: Some(0o100755),
            ..Self::file(name, bytes)
        }
    }

    /// A directory entry.
    pub fn dir(name: impl Into<String>) -> Self {
        Self {
            is_dir: true,
            ..Self::file(name, Vec::new())
        }
    }

    /// A symlink pointing at `target`.
    pub fn symlink(name: impl Into<String>, target: impl Into<String>) -> Self {
        Self {
            is_symlink: true,
            unix_mode: Some(0o120777),
            ..Self::file(name, target.into().into_bytes())
        }
    }
}

/// Lowercase hexadecimal SHA-256 of `bytes`.
pub fn sha256_hex(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

/// Builds an in-memory zip archive, hostile entries included.
pub fn zip_archive(entries: &[ArchiveEntry]) -> Vec<u8> {
    use std::io::Write;

    let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for entry in entries {
        let mode = entry
            .unix_mode
            .unwrap_or(if entry.is_dir { 0o040755 } else { 0o100644 });
        let options = zip::write::SimpleFileOptions::default().unix_permissions(mode);
        if entry.is_symlink {
            writer
                .add_symlink(
                    &entry.name,
                    String::from_utf8_lossy(&entry.bytes).as_ref(),
                    options,
                )
                .expect("add zip symlink");
            continue;
        }
        if entry.is_dir {
            writer
                .add_directory(entry.name.trim_end_matches('/'), options)
                .expect("add zip directory");
            continue;
        }
        writer
            .start_file(&entry.name, options)
            .expect("start zip entry");
        writer.write_all(&entry.bytes).expect("write zip entry");
    }
    writer.finish().expect("finish zip").into_inner()
}

/// Builds an in-memory gzip-compressed tar archive.
pub fn tar_gz_archive(entries: &[ArchiveEntry]) -> Vec<u8> {
    use flate2::write::GzEncoder;
    use flate2::Compression;

    let encoder = GzEncoder::new(Vec::new(), Compression::default());
    let mut builder = tar::Builder::new(encoder);
    for entry in entries {
        let mut header = tar::Header::new_gnu();
        header.set_size(entry.bytes.len() as u64);
        header.set_mode(
            entry
                .unix_mode
                .map_or(if entry.is_dir { 0o755 } else { 0o644 }, |mode| {
                    mode & 0o7777
                }),
        );
        let entry_type = if entry.is_symlink {
            tar::EntryType::Symlink
        } else if entry.is_dir {
            tar::EntryType::Directory
        } else {
            tar::EntryType::Regular
        };
        header.set_entry_type(entry_type);
        // `Header::set_path` refuses hostile paths, which is exactly what the
        // archive under test must contain, so the raw GNU name field is used.
        if let Some(gnu) = header.as_gnu_mut() {
            let raw = entry.name.as_bytes();
            let len = raw.len().min(gnu.name.len());
            gnu.name[..len].copy_from_slice(&raw[..len]);
        }
        let body: &[u8] = if entry.is_symlink { &[] } else { &entry.bytes };
        header.set_cksum();
        builder.append(&header, body).expect("append tar entry");
    }
    builder
        .into_inner()
        .expect("finish tar")
        .finish()
        .expect("finish gzip")
}

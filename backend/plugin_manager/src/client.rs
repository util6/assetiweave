//! Async registry client: fetch, revalidate, cache, degrade gracefully.
//!
//! The client owns the entire "get me the latest document" story so that callers
//! (conversation adapter market, later ACP providers) never touch HTTP, ETags or
//! cache paths. Four behaviours are guaranteed:
//!
//! | Outcome | Result |
//! | --- | --- |
//! | `200` | bytes persisted, `origin = Remote` |
//! | `304` | disk copy reused, only `fetched_at` refreshed, `origin = RemoteNotModified` |
//! | transport failure **with** cache | disk copy reused, `origin = CachedAfterFailure` |
//! | transport failure **without** cache | [`RegistryError::OfflineWithoutCache`] — never a fabricated document |
//!
//! A `source` that is not an `http(s)://` URL is treated as a local file or
//! directory (developer mode): it is read from disk with no HTTP request and no
//! cache write.

use std::path::{Path, PathBuf};
use std::time::Duration;

use chrono::Utc;
use reqwest::header::{ETAG, IF_NONE_MATCH};
use reqwest::StatusCode;

use crate::cache::{RegistryCache, RegistryCacheEntry, RegistryCacheMeta};
use crate::document::{RegistryDocument, RegistryDocumentOrigin};
use crate::error::RegistryError;
use crate::namespace::validate_namespace;

/// File read when a local source is a directory.
///
/// A directory source points at a checked-out developer package; the registry
/// document inside it keeps the same name the published repository uses.
pub const LOCAL_SOURCE_DOCUMENT_FILE: &str = "index.json";

/// Tunables for a [`RegistryClient`].
#[derive(Debug, Clone)]
pub struct RegistryClientConfig {
    /// End-to-end budget for one request, body included.
    pub request_timeout: Duration,
    /// Number of retries after a transient timeout or connection error.
    pub max_retries: usize,
    /// Base backoff between retries (scaled linearly by attempt index).
    pub retry_delay: Duration,
    /// Hard cap on the response body; larger documents are rejected unread.
    pub max_document_bytes: usize,
    /// Maximum redirects followed before failing.
    pub max_redirects: usize,
    /// `User-Agent` sent with every request.
    pub user_agent: String,
}

impl Default for RegistryClientConfig {
    fn default() -> Self {
        Self {
            request_timeout: Duration::from_secs(15),
            max_retries: 2,
            retry_delay: Duration::from_millis(150),
            max_document_bytes: 8 * 1024 * 1024,
            max_redirects: 5,
            user_agent: format!("AssetIWeave/{} plugin-registry", env!("CARGO_PKG_VERSION")),
        }
    }
}

/// Async, cache-backed reader of plugin registry documents.
pub struct RegistryClient {
    http: reqwest::Client,
    loopback_http: reqwest::Client,
    cache: RegistryCache,
    config: RegistryClientConfig,
}

pub(crate) fn is_loopback_http_url(raw_url: &str) -> bool {
    let Ok(parsed) = reqwest::Url::parse(raw_url) else {
        return false;
    };
    matches!(
        parsed.host_str(),
        Some("127.0.0.1" | "localhost" | "::1" | "[::1]")
    )
}

impl RegistryClient {
    /// Builds a client with [`RegistryClientConfig::default`].
    pub fn new(cache: RegistryCache) -> Result<Self, RegistryError> {
        Self::with_config(cache, RegistryClientConfig::default())
    }

    /// Builds a client with explicit tunables.
    pub fn with_config(
        cache: RegistryCache,
        config: RegistryClientConfig,
    ) -> Result<Self, RegistryError> {
        let http = reqwest::Client::builder()
            .user_agent(config.user_agent.clone())
            .timeout(config.request_timeout)
            .redirect(reqwest::redirect::Policy::limited(config.max_redirects))
            .build()
            .map_err(|error| RegistryError::ClientBuild {
                message: error.to_string(),
            })?;
        let loopback_http = reqwest::Client::builder()
            .no_proxy()
            .user_agent(config.user_agent.clone())
            .timeout(config.request_timeout)
            .redirect(reqwest::redirect::Policy::limited(config.max_redirects))
            .build()
            .map_err(|error| RegistryError::ClientBuild {
                message: error.to_string(),
            })?;
        Ok(Self {
            http,
            loopback_http,
            cache,
            config,
        })
    }

    fn client_for_url(&self, url: &str) -> &reqwest::Client {
        if is_loopback_http_url(url) {
            &self.loopback_http
        } else {
            &self.http
        }
    }

    /// Builds a client whose cache lives under `$ASSETIWEAVE_HOME`.
    pub fn from_env() -> Result<Self, RegistryError> {
        Self::new(RegistryCache::from_env()?)
    }

    /// Cache backing this client.
    pub fn cache(&self) -> &RegistryCache {
        &self.cache
    }

    /// Active tunables.
    pub fn config(&self) -> &RegistryClientConfig {
        &self.config
    }

    /// Fetches the registry document for `namespace` from `source`.
    ///
    /// `source` is an `http(s)://` URL or a local file/directory path. Local
    /// paths are read directly and never cached.
    pub async fn fetch(
        &self,
        namespace: &str,
        source: &str,
    ) -> Result<RegistryDocument, RegistryError> {
        validate_namespace(namespace)?;
        let source = source.trim();
        if is_remote_source(source) {
            self.fetch_remote(namespace, source).await
        } else {
            self.read_local(namespace, source).await
        }
    }

    async fn fetch_remote(
        &self,
        namespace: &str,
        url: &str,
    ) -> Result<RegistryDocument, RegistryError> {
        let cached = self.cache.load(namespace).await?;
        let etag = cached
            .as_ref()
            .and_then(|entry| entry.meta.etag.as_deref())
            .filter(|etag| !etag.is_empty());

        let mut response = None;
        let max_attempts = self.config.max_retries.saturating_add(1);
        for attempt in 0..max_attempts {
            let mut request = self.client_for_url(url).get(url);
            if let Some(etag) = etag {
                request = request.header(IF_NONE_MATCH, etag);
            }
            match request.send().await {
                Ok(ok) => {
                    response = Some(ok);
                    break;
                }
                Err(error) => {
                    let transient = error.is_timeout() || error.is_connect();
                    if transient && attempt + 1 < max_attempts {
                        let backoff = self.config.retry_delay.saturating_mul((attempt + 1) as u32);
                        if !backoff.is_zero() {
                            tokio::time::sleep(backoff).await;
                        }
                        continue;
                    }
                    return offline_document(namespace, cached, error);
                }
            }
        }
        let mut response = match response {
            Some(response) => response,
            None => {
                return Err(RegistryError::OfflineWithoutCache {
                    namespace: namespace.to_string(),
                    reason: format!("request to {url} failed after retries"),
                });
            }
        };

        let status = response.status();
        if status == StatusCode::NOT_MODIFIED {
            let Some(entry) = cached else {
                return Err(RegistryError::UnexpectedNotModified {
                    namespace: namespace.to_string(),
                });
            };
            let checked_at = Utc::now();
            self.cache.touch(namespace, checked_at).await?;
            return Ok(revalidated_document(namespace, entry, checked_at));
        }
        if !status.is_success() {
            return Err(RegistryError::HttpStatus {
                namespace: namespace.to_string(),
                status: status.as_u16(),
                url: url.to_string(),
            });
        }

        let etag = response
            .headers()
            .get(ETAG)
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned);
        let bytes = self.read_capped_body(namespace, &mut response).await?;
        let fetched_at = Utc::now();
        self.cache
            .store(
                namespace,
                &bytes,
                &RegistryCacheMeta {
                    url: url.to_string(),
                    etag: etag.clone(),
                    fetched_at,
                },
            )
            .await?;
        Ok(RegistryDocument::new(
            namespace,
            bytes,
            etag,
            fetched_at,
            RegistryDocumentOrigin::Remote,
        ))
    }

    async fn read_capped_body(
        &self,
        namespace: &str,
        response: &mut reqwest::Response,
    ) -> Result<Vec<u8>, RegistryError> {
        let limit = self.config.max_document_bytes;
        let mut body = Vec::new();
        loop {
            let chunk = response
                .chunk()
                .await
                .map_err(|error| RegistryError::Transport {
                    namespace: namespace.to_string(),
                    message: error.to_string(),
                })?;
            let Some(chunk) = chunk else {
                break;
            };
            if body.len() + chunk.len() > limit {
                return Err(RegistryError::DocumentTooLarge {
                    namespace: namespace.to_string(),
                    limit,
                });
            }
            body.extend_from_slice(&chunk);
        }
        Ok(body)
    }

    async fn read_local(
        &self,
        namespace: &str,
        source: &str,
    ) -> Result<RegistryDocument, RegistryError> {
        let source = Path::new(source);
        let path = resolve_local_document(source).await?;
        let bytes = tokio::fs::read(&path)
            .await
            .map_err(|error| local_read_error(&path, error))?;
        Ok(RegistryDocument::new(
            namespace,
            bytes,
            None,
            Utc::now(),
            RegistryDocumentOrigin::LocalDirectory,
        ))
    }
}

/// Degrades a failed request into either the cached copy or an explicit offline miss.
fn offline_document(
    namespace: &str,
    cached: Option<RegistryCacheEntry>,
    error: reqwest::Error,
) -> Result<RegistryDocument, RegistryError> {
    match cached {
        Some(entry) => Ok(RegistryDocument::new(
            namespace,
            entry.bytes,
            entry.meta.etag,
            entry.meta.fetched_at,
            RegistryDocumentOrigin::CachedAfterFailure,
        )),
        None => Err(RegistryError::OfflineWithoutCache {
            namespace: namespace.to_string(),
            reason: error.to_string(),
        }),
    }
}

fn revalidated_document(
    namespace: &str,
    entry: RegistryCacheEntry,
    checked_at: chrono::DateTime<Utc>,
) -> RegistryDocument {
    RegistryDocument::new(
        namespace,
        entry.bytes,
        entry.meta.etag,
        checked_at,
        RegistryDocumentOrigin::RemoteNotModified,
    )
}

/// Whether `source` should be fetched over HTTP.
pub fn is_remote_source(source: &str) -> bool {
    source.starts_with("http://") || source.starts_with("https://")
}

async fn resolve_local_document(source: &Path) -> Result<PathBuf, RegistryError> {
    let owned = source.to_path_buf();
    let metadata = tokio::fs::metadata(source)
        .await
        .map_err(|error| local_read_error(&owned, error))?;
    if metadata.is_dir() {
        return Ok(source.join(LOCAL_SOURCE_DOCUMENT_FILE));
    }
    Ok(owned)
}

fn local_read_error(path: &Path, error: std::io::Error) -> RegistryError {
    if error.kind() == std::io::ErrorKind::NotFound {
        return RegistryError::LocalSourceNotFound {
            path: path.to_path_buf(),
        };
    }
    RegistryError::Io {
        path: path.to_path_buf(),
        source: error,
    }
}

#[cfg(test)]
#[path = "client_tests.rs"]
mod tests;

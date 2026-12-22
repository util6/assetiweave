//! On-disk registry cache.
//!
//! Layout (per namespace, so two markets never share an ETag):
//!
//! ```text
//! $ASSETIWEAVE_HOME/cache/plugin-registry/<namespace>/
//! ├── document.bin   # response body, byte-for-byte
//! └── meta.json      # { url, etag, fetched_at }
//! ```
//!
//! `meta.json` is always written *after* `document.bin`, and both files are
//! written through a temporary file plus `rename`, so a crash or a failed write
//! can never leave a half-written body paired with a valid ETag. The worst case
//! is a body without metadata, which reads back as a cache miss.

use std::path::{Path, PathBuf};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::error::RegistryError;
use crate::namespace::validate_namespace;

/// Subdirectory of `$ASSETIWEAVE_HOME` that holds regenerable data.
pub const CACHE_DIR_NAME: &str = "cache";
/// Subdirectory of the cache owned by this crate.
pub const REGISTRY_DIR_NAME: &str = "plugin-registry";
/// File holding the raw registry document.
pub const DOCUMENT_FILE_NAME: &str = "document.bin";
/// File holding the ETag and fetch timestamp.
pub const META_FILE_NAME: &str = "meta.json";

/// Validator and timestamp recorded next to a cached document.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RegistryCacheMeta {
    /// URL the document was downloaded from.
    pub url: String,
    /// `ETag` supplied by the server, if any.
    pub etag: Option<String>,
    /// When the cached bytes were last obtained from the remote.
    pub fetched_at: DateTime<Utc>,
}

/// A cached document together with its metadata.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegistryCacheEntry {
    /// Body bytes exactly as downloaded.
    pub bytes: Vec<u8>,
    /// Validator and timestamp for the body.
    pub meta: RegistryCacheMeta,
}

/// Disk cache rooted at `$ASSETIWEAVE_HOME/cache/plugin-registry`.
#[derive(Debug, Clone)]
pub struct RegistryCache {
    root: PathBuf,
}

impl RegistryCache {
    /// Cache rooted at an explicit `plugin-registry` directory.
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    /// Cache for a given `$ASSETIWEAVE_HOME`, i.e. `<home>/cache/plugin-registry`.
    pub fn at_home(home: impl AsRef<Path>) -> Self {
        Self::new(home.as_ref().join(CACHE_DIR_NAME).join(REGISTRY_DIR_NAME))
    }

    /// Cache derived from `$ASSETIWEAVE_HOME`, falling back to `~/.assetiweave`.
    ///
    /// Tests must point `ASSETIWEAVE_HOME` at a temporary directory so the real
    /// user home is never touched.
    // Explicit host env boundary: cache root resolution is the plugin_manager entrypoint (ADR-0029 T05).
    #[allow(clippy::disallowed_methods)]
    pub fn from_env() -> Result<Self, RegistryError> {
        if let Some(home) = std::env::var_os("ASSETIWEAVE_HOME").filter(|v| !v.is_empty()) {
            return Ok(Self::at_home(home));
        }
        let home = dirs::home_dir().ok_or(RegistryError::HomeNotResolved)?;
        Ok(Self::at_home(home.join(".assetiweave")))
    }

    /// Root directory of the cache.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Directory holding one namespace's cache files.
    pub fn namespace_dir(&self, namespace: &str) -> PathBuf {
        self.root.join(namespace)
    }

    /// Path of the cached body for `namespace`.
    pub fn document_path(&self, namespace: &str) -> PathBuf {
        self.namespace_dir(namespace).join(DOCUMENT_FILE_NAME)
    }

    /// Path of the cached metadata for `namespace`.
    pub fn meta_path(&self, namespace: &str) -> PathBuf {
        self.namespace_dir(namespace).join(META_FILE_NAME)
    }

    /// Reads the cached document, or `None` when the namespace was never cached.
    pub async fn load(&self, namespace: &str) -> Result<Option<RegistryCacheEntry>, RegistryError> {
        validate_namespace(namespace)?;
        let meta_path = self.meta_path(namespace);
        let Some(meta) = read_meta(&meta_path).await? else {
            return Ok(None);
        };
        let document_path = self.document_path(namespace);
        let bytes = match tokio::fs::read(&document_path).await {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(source) => {
                return Err(RegistryError::Io {
                    path: document_path,
                    source,
                })
            }
        };
        Ok(Some(RegistryCacheEntry { bytes, meta }))
    }

    /// Persists a freshly downloaded document, replacing any previous copy.
    pub async fn store(
        &self,
        namespace: &str,
        bytes: &[u8],
        meta: &RegistryCacheMeta,
    ) -> Result<(), RegistryError> {
        validate_namespace(namespace)?;
        let namespace_dir = self.namespace_dir(namespace);
        tokio::fs::create_dir_all(&namespace_dir)
            .await
            .map_err(|source| RegistryError::Io {
                path: namespace_dir.clone(),
                source,
            })?;
        let document_path = self.document_path(namespace);
        write_atomically(&document_path, bytes).await?;
        self.write_meta(namespace, meta).await
    }

    /// Refreshes `fetched_at` after a `304 Not Modified`, leaving the body alone.
    ///
    /// A `304` for a namespace with no cached copy is a no-op: there is nothing
    /// to revalidate, and the caller reports
    /// [`RegistryError::UnexpectedNotModified`] instead.
    pub async fn touch(
        &self,
        namespace: &str,
        fetched_at: DateTime<Utc>,
    ) -> Result<(), RegistryError> {
        validate_namespace(namespace)?;
        let meta_path = self.meta_path(namespace);
        let Some(mut meta) = read_meta(&meta_path).await? else {
            return Ok(());
        };
        meta.fetched_at = fetched_at;
        self.write_meta(namespace, &meta).await
    }

    async fn write_meta(
        &self,
        namespace: &str,
        meta: &RegistryCacheMeta,
    ) -> Result<(), RegistryError> {
        let meta_path = self.meta_path(namespace);
        let encoded =
            serde_json::to_vec_pretty(meta).map_err(|error| RegistryError::Serialization {
                path: meta_path.clone(),
                message: error.to_string(),
            })?;
        write_atomically(&meta_path, &encoded).await
    }
}

/// Derives the on-disk cache namespace for one `source`.
///
/// A registry namespace alone is not a cache key: when the user repoints a
/// market at a mirror or a local snapshot, the cached document and its `ETag`
/// belong to the *old* source. Scoping the namespace with a stable fingerprint
/// of the source keeps each source's bytes and validators in their own
/// directory, so a switch is a cache miss instead of a stale hit.
pub fn scoped_namespace(namespace: &str, source: &str) -> String {
    use sha2::{Digest, Sha256};

    let digest = Sha256::digest(source.trim().as_bytes());
    let fingerprint = digest[..8]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    format!("{namespace}.s{fingerprint}")
}

/// Writes `bytes` to `path` through a sibling temp file, so a reader never
/// observes a partially written cache file.
async fn write_atomically(path: &Path, bytes: &[u8]) -> Result<(), RegistryError> {
    let file_name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "cache".to_string());
    let temp_path = path.with_file_name(format!(".{file_name}.tmp"));
    tokio::fs::write(&temp_path, bytes)
        .await
        .map_err(|source| RegistryError::Io {
            path: temp_path.clone(),
            source,
        })?;
    tokio::fs::rename(&temp_path, path)
        .await
        .map_err(|source| RegistryError::Io {
            path: path.to_path_buf(),
            source,
        })
}
async fn read_meta(path: &Path) -> Result<Option<RegistryCacheMeta>, RegistryError> {
    let raw = match tokio::fs::read(path).await {
        Ok(raw) => raw,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(source) => {
            return Err(RegistryError::Io {
                path: path.to_path_buf(),
                source,
            })
        }
    };
    serde_json::from_slice(&raw)
        .map(Some)
        .map_err(|error| RegistryError::Serialization {
            path: path.to_path_buf(),
            message: error.to_string(),
        })
}

#[cfg(test)]
#[path = "cache_tests.rs"]
mod tests;

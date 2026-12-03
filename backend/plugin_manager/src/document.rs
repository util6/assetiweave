//! The value object returned by every registry read.
//!
//! A [`RegistryDocument`] always carries the **raw bytes** exactly as received
//! (or as stored on disk). The substrate never decodes, re-serializes or
//! normalizes a registry document: a lossy round-trip would silently change the
//! ETag-relevant payload and could invalidate a signature checked upstream.

use chrono::{DateTime, Utc};

/// Where the bytes of a [`RegistryDocument`] came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RegistryDocumentOrigin {
    /// Freshly downloaded (`200`) and persisted to the cache.
    Remote,
    /// Revalidated with `If-None-Match` (`304`); bytes were served from disk.
    RemoteNotModified,
    /// The network failed, so a previously cached copy was reused.
    CachedAfterFailure,
    /// Read from a local directory/file source; no HTTP, no cache.
    LocalDirectory,
}

impl RegistryDocumentOrigin {
    /// Whether the bytes were read off the local disk rather than freshly downloaded.
    pub fn is_from_disk(self) -> bool {
        !matches!(self, Self::Remote)
    }
}

/// A registry document plus the provenance callers need to render it honestly.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegistryDocument {
    namespace: String,
    bytes: Vec<u8>,
    etag: Option<String>,
    fetched_at: DateTime<Utc>,
    origin: RegistryDocumentOrigin,
}

impl RegistryDocument {
    /// Builds a document. Prefer the [`crate::RegistryClient`] entry points; this
    /// exists so callers can synthesize fixtures and so later tickets can hand
    /// through already-fetched bytes.
    pub fn new(
        namespace: impl Into<String>,
        bytes: Vec<u8>,
        etag: Option<String>,
        fetched_at: DateTime<Utc>,
        origin: RegistryDocumentOrigin,
    ) -> Self {
        Self {
            namespace: namespace.into(),
            bytes,
            etag,
            fetched_at,
            origin,
        }
    }

    /// Registry namespace this document was requested for.
    pub fn namespace(&self) -> &str {
        &self.namespace
    }

    /// The document body, byte-for-byte.
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// Consumes the document, yielding the body.
    pub fn into_bytes(self) -> Vec<u8> {
        self.bytes
    }

    /// `ETag` returned with the document, if the server sent one.
    pub fn etag(&self) -> Option<&str> {
        self.etag.as_deref()
    }

    /// When the remote last **confirmed** these bytes.
    ///
    /// That is the time of the `200` download, or of the most recent
    /// `304 Not Modified` revalidation — a revalidated document keeps its old
    /// body but a fresh confirmation time.
    pub fn fetched_at(&self) -> DateTime<Utc> {
        self.fetched_at
    }

    /// Provenance of the bytes.
    pub fn origin(&self) -> RegistryDocumentOrigin {
        self.origin
    }

    /// Timestamp of the local copy when the result was served from disk.
    ///
    /// Returns `None` for a fresh download and for local directory sources,
    /// where "cached at" has no meaning. Callers rendering a `CachedAfterFailure`
    /// document use this to show how old the fallback copy is.
    pub fn cached_at(&self) -> Option<DateTime<Utc>> {
        match self.origin {
            RegistryDocumentOrigin::RemoteNotModified
            | RegistryDocumentOrigin::CachedAfterFailure => Some(self.fetched_at),
            RegistryDocumentOrigin::Remote | RegistryDocumentOrigin::LocalDirectory => None,
        }
    }

    /// Whether the bytes were read from the local disk.
    pub fn is_from_disk(&self) -> bool {
        self.origin.is_from_disk()
    }
}

#[cfg(test)]
#[path = "document_tests.rs"]
mod tests;

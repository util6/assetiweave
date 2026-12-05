//! Artifact acquisition: stream the bytes in, hash them on the way through.
//!
//! Two sources, one contract:
//!
//! * **Remote** — `GET` the URL, stream the body in chunks, abort the moment the
//!   configured byte cap is crossed.
//! * **Local** — read a file from disk in the same chunked fashion, so a
//!   developer-mode install and a published install share every downstream code
//!   path, including progress reporting and hashing.
//!
//! Hashing happens *while* streaming, so verification never needs a second pass
//! over the artifact. The digest is mandatory: [`acquire`] refuses to run with a
//! blank expectation, and a mismatch deletes the bytes it just wrote.

use std::path::Path;

use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use crate::artifact::{
    ArtifactInstallOptions, ArtifactPhase, ArtifactProgress, ArtifactSource, ArtifactSpec,
    ProgressReporter,
};
use crate::error::RegistryError;

/// Read/write granularity for streaming; 64 KiB keeps progress ticks useful
/// without flooding a task pipeline with one update per network packet.
const CHUNK_BYTES: usize = 64 * 1024;

/// Bytes written and the digest they produce.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AcquiredArtifact {
    pub(crate) bytes: u64,
    pub(crate) sha256: String,
}

/// Downloads or copies `spec`'s artifact to `destination` and verifies its hash.
///
/// `expected` is the already-normalised, lowercase hexadecimal digest, or `None`
/// when the caller's [`crate::verify_policy::VerificationPolicy`] explicitly
/// permits an unsigned artifact. Even when `expected` is `None` the bytes are
/// still hashed on the way through, so the returned [`AcquiredArtifact`] always
/// records the digest that was actually observed.
pub(crate) async fn acquire(
    http: &reqwest::Client,
    spec: &ArtifactSpec,
    destination: &Path,
    expected: Option<&str>,
    options: &ArtifactInstallOptions,
    progress: &ProgressReporter,
) -> Result<AcquiredArtifact, RegistryError> {
    let mut hasher = Sha256::new();
    let written = match &spec.source {
        ArtifactSource::Remote { url } => {
            validate_remote_url(url)?;
            stream_remote(http, url, destination, &mut hasher, spec, options, progress).await?
        }
        ArtifactSource::Local { path } => {
            stream_local(path, destination, &mut hasher, options, progress).await?
        }
    };

    let actual = format!("{:x}", hasher.finalize());
    if let Some(expected) = expected {
        if actual != expected {
            let _ = tokio::fs::remove_file(destination).await;
            return Err(RegistryError::ArtifactHashMismatch {
                expected: expected.to_string(),
                actual,
            });
        }
    }
    Ok(AcquiredArtifact {
        bytes: written,
        sha256: actual,
    })
}

/// Plaintext HTTP is only tolerated on loopback (local mirrors, mock registry).
pub(crate) fn validate_remote_url(url: &str) -> Result<(), RegistryError> {
    let insecure = || RegistryError::ArtifactInsecureSource {
        url: url.to_string(),
    };
    if url.starts_with("https://") {
        return Ok(());
    }
    let Some(authority) = url.strip_prefix("http://") else {
        return Err(insecure());
    };
    let host_port = authority.split(['/', '?', '#']).next().unwrap_or_default();
    let host = host_port
        .rsplit_once(':')
        .map_or(host_port, |(host, _)| host);
    let is_loopback = matches!(host, "127.0.0.1" | "localhost" | "[::1]" | "::1");
    if is_loopback {
        Ok(())
    } else {
        Err(insecure())
    }
}

/// Destination file plus the path used in I/O error messages.
struct Sink<'a> {
    file: &'a mut tokio::fs::File,
    path: &'a Path,
}

impl Sink<'_> {
    async fn write_chunk(&mut self, chunk: &[u8]) -> Result<(), RegistryError> {
        self.file
            .write_all(chunk)
            .await
            .map_err(|source| RegistryError::Io {
                path: self.path.to_path_buf(),
                source,
            })
    }
}

async fn stream_remote(
    http: &reqwest::Client,
    url: &str,
    destination: &Path,
    hasher: &mut Sha256,
    spec: &ArtifactSpec,
    options: &ArtifactInstallOptions,
    progress: &ProgressReporter,
) -> Result<u64, RegistryError> {
    let mut response =
        http.get(url)
            .send()
            .await
            .map_err(|error| RegistryError::ArtifactTransport {
                url: url.to_string(),
                message: error.to_string(),
            })?;
    let status = response.status();
    if !status.is_success() {
        return Err(RegistryError::ArtifactHttpStatus {
            url: url.to_string(),
            status: status.as_u16(),
        });
    }
    let total = response.content_length().or(spec.size).unwrap_or(0);
    let mut file = create_sink_file(destination).await?;
    let mut sink = Sink {
        file: &mut file,
        path: destination,
    };
    let mut written = 0_u64;
    while let Some(chunk) =
        response
            .chunk()
            .await
            .map_err(|error| RegistryError::ArtifactTransport {
                url: url.to_string(),
                message: error.to_string(),
            })?
    {
        written = persist_chunk(
            &mut sink,
            hasher,
            &chunk,
            written,
            options.max_download_bytes,
        )
        .await?;
        progress.report(ArtifactProgress::new(
            ArtifactPhase::Downloading,
            written,
            total.max(written),
        ));
    }
    sink.file
        .flush()
        .await
        .map_err(|source| RegistryError::Io {
            path: destination.to_path_buf(),
            source,
        })?;
    progress.report(ArtifactProgress::new(
        ArtifactPhase::Downloading,
        written,
        written,
    ));
    Ok(written)
}

async fn stream_local(
    path: &Path,
    destination: &Path,
    hasher: &mut Sha256,
    options: &ArtifactInstallOptions,
    progress: &ProgressReporter,
) -> Result<u64, RegistryError> {
    let mut source = tokio::fs::File::open(path)
        .await
        .map_err(|error| local_source_error(path, &error))?;
    let total = source
        .metadata()
        .await
        .map_err(|error| local_source_error(path, &error))?
        .len();
    if total > options.max_download_bytes {
        return Err(RegistryError::ArtifactDownloadTooLarge {
            actual: total,
            limit: options.max_download_bytes,
        });
    }
    let mut file = create_sink_file(destination).await?;
    let mut sink = Sink {
        file: &mut file,
        path: destination,
    };
    let mut written = 0_u64;
    let mut buffer = vec![0_u8; CHUNK_BYTES];
    loop {
        let read = source
            .read(&mut buffer)
            .await
            .map_err(|error| local_source_error(path, &error))?;
        if read == 0 {
            break;
        }
        written = persist_chunk(
            &mut sink,
            hasher,
            &buffer[..read],
            written,
            options.max_download_bytes,
        )
        .await?;
        progress.report(ArtifactProgress::new(
            ArtifactPhase::Downloading,
            written,
            total,
        ));
    }
    sink.file
        .flush()
        .await
        .map_err(|source| RegistryError::Io {
            path: destination.to_path_buf(),
            source,
        })?;
    Ok(written)
}

async fn create_sink_file(destination: &Path) -> Result<tokio::fs::File, RegistryError> {
    tokio::fs::File::create(destination)
        .await
        .map_err(|source| RegistryError::Io {
            path: destination.to_path_buf(),
            source,
        })
}

async fn persist_chunk(
    sink: &mut Sink<'_>,
    hasher: &mut Sha256,
    chunk: &[u8],
    written: u64,
    limit: u64,
) -> Result<u64, RegistryError> {
    let written = written.saturating_add(chunk.len() as u64);
    if written > limit {
        return Err(RegistryError::ArtifactDownloadTooLarge {
            actual: written,
            limit,
        });
    }
    sink.write_chunk(chunk).await?;
    hasher.update(chunk);
    Ok(written)
}

fn local_source_error(path: &Path, error: &std::io::Error) -> RegistryError {
    if error.kind() == std::io::ErrorKind::NotFound {
        return RegistryError::ArtifactSourceNotFound {
            path: path.to_path_buf(),
        };
    }
    RegistryError::Io {
        path: path.to_path_buf(),
        source: std::io::Error::new(error.kind(), error.to_string()),
    }
}

#[cfg(test)]
#[path = "artifact_download_tests.rs"]
mod tests;

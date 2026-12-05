//! Safe unpacking of `.zip`, `.tar.gz` and single-binary artifacts.
//!
//! Every entry is screened **before** a byte hits the disk:
//!
//! | Screen | Why |
//! | --- | --- |
//! | portable relative path | absolute paths, drive letters and `.`/`..` would escape the staging root (zip-slip) |
//! | Windows device names / reserved characters | a package built on macOS must not explode when extracted on Windows |
//! | case-insensitive comparison key | `Package/A.js` and `package/a.js` would silently overwrite each other on APFS/NTFS |
//! | no symlinks, no hardlinks, no special files | a link inside an archive turns a later write into an arbitrary-file write |
//! | entry count, declared size and *actual* written bytes | a decompression bomb never gets to fill the disk |
//!
//! The screens are the ones the conversation-adapter installer has been running
//! in production; #340 removed the asset_core copy so this module is now the
//! single extraction implementation every surface shares.

use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};

use tokio::io::AsyncWriteExt;

use crate::artifact::{
    ArtifactFormat, ArtifactInstallOptions, ArtifactPhase, ArtifactProgress, ArtifactSpec,
    ProgressReporter,
};
use crate::error::RegistryError;

/// Stream granularity when copying entry bodies out of an archive.
const CHUNK_BYTES: usize = 64 * 1024;
/// Permission bits a freshly installed executable gets.
#[cfg(unix)]
const EXECUTABLE_MODE: u32 = 0o755;

/// What an extraction produced, for the caller's bookkeeping.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ExtractOutcome {
    /// Number of files materialised (directories are not counted).
    pub(crate) entries: usize,
    /// Bytes actually written after unpacking.
    pub(crate) bytes: u64,
}

/// Unpacks `artifact_path` into `payload_dir` according to `spec.format`.
pub(crate) async fn extract(
    spec: &ArtifactSpec,
    artifact_path: &Path,
    payload_dir: &Path,
    options: &ArtifactInstallOptions,
    progress: &ProgressReporter,
) -> Result<ExtractOutcome, RegistryError> {
    tokio::fs::create_dir_all(payload_dir)
        .await
        .map_err(|source| RegistryError::Io {
            path: payload_dir.to_path_buf(),
            source,
        })?;
    match spec.format {
        ArtifactFormat::Binary => {
            let outcome = extract_binary(spec, artifact_path, payload_dir).await?;
            // A single binary still reports an extraction tick so callers can
            // present the same phase sequence for every format.
            progress.report(ArtifactProgress::new(
                ArtifactPhase::Extracting,
                outcome.bytes,
                outcome.bytes,
            ));
            Ok(outcome)
        }
        ArtifactFormat::Zip => extract_zip(artifact_path, payload_dir, options, progress).await,
        ArtifactFormat::TarGz => {
            extract_tar_gz(artifact_path, payload_dir, options, progress).await
        }
    }
}

/// A validated archive entry: safe relative path plus a case-folded identity.
#[derive(Debug, Clone)]
struct SafeEntry {
    /// Original name, for error messages.
    raw: String,
    /// Relative path below the payload root.
    path: PathBuf,
    /// Index of the entry inside the zip archive, so pass two can re-read it.
    index: usize,
    is_dir: bool,
    /// Unix mode bits when the archive carries them.
    unix_mode: Option<u32>,
}

/// Validates one archive path.
///
/// Returns `None` for entries that name the archive root itself (`"."`, `"./"`),
/// which tar producers emit routinely and which carry no payload.
fn validate_entry_path(raw: &str) -> Result<Option<(PathBuf, String)>, RegistryError> {
    let unsafe_entry = |reason: &str| RegistryError::ArtifactUnsafeEntry {
        entry: raw.to_string(),
        reason: reason.to_string(),
    };
    let normalized = raw.replace('\\', "/");
    let trimmed = normalized.trim_end_matches('/');
    let bytes = trimmed.as_bytes();
    if trimmed.starts_with('/') {
        return Err(unsafe_entry("absolute paths are not allowed"));
    }
    if bytes.len() >= 2 && bytes[1] == b':' && bytes[0].is_ascii_alphabetic() {
        return Err(unsafe_entry("drive-letter paths are not allowed"));
    }

    let mut path = PathBuf::new();
    let mut key = Vec::new();
    for segment in trimmed.split('/') {
        if segment.is_empty() || segment == "." {
            continue;
        }
        if segment == ".." {
            return Err(unsafe_entry("parent directory segments are not allowed"));
        }
        validate_segment(segment).map_err(|reason| unsafe_entry(&reason))?;
        path.push(segment);
        key.push(segment.to_ascii_lowercase());
    }
    if path.as_os_str().is_empty() {
        return Ok(None);
    }
    Ok(Some((path, key.join("/"))))
}

/// One portable path segment: no reserved characters, no trailing dot/space, no
/// Windows device name.
fn validate_segment(segment: &str) -> Result<(), String> {
    if segment.ends_with([' ', '.']) {
        return Err("path segment must not end with a space or period".to_string());
    }
    if segment
        .chars()
        .any(|character| character.is_control() || r#"<>:"/\|?*"#.contains(character))
    {
        return Err("path segment contains a platform-reserved character".to_string());
    }
    let stem = segment
        .split('.')
        .next()
        .unwrap_or(segment)
        .to_ascii_uppercase();
    let numbered_device = |prefix: &str| {
        stem.strip_prefix(prefix)
            .is_some_and(|rest| rest.len() == 1 && rest.as_bytes()[0].is_ascii_digit())
    };
    let reserved = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CLOCK$")
        || numbered_device("COM")
        || numbered_device("LPT");
    if reserved {
        return Err("path segment is reserved on Windows".to_string());
    }
    Ok(())
}

/// Rejects any path that is not lexically inside `root`.
fn ensure_inside(root: &Path, path: &Path) -> Result<(), RegistryError> {
    if path.starts_with(root) {
        return Ok(());
    }
    Err(RegistryError::ArtifactUnsafeEntry {
        entry: path.display().to_string(),
        reason: "entry resolves outside the staging root".to_string(),
    })
}

/// Records `comparison_key` and rejects the second entry that claims it.
fn record_collision(
    seen: &mut HashMap<String, String>,
    key: &str,
    raw: &str,
) -> Result<(), RegistryError> {
    if let Some(previous) = seen.insert(key.to_string(), raw.to_string()) {
        return Err(RegistryError::ArtifactPathCollision {
            first: previous,
            second: raw.to_string(),
        });
    }
    Ok(())
}

/// Interprets a zip entry's Unix mode: only regular files and directories pass.
fn screen_unix_mode(raw: &str, mode: Option<u32>) -> Result<(), RegistryError> {
    let Some(mode) = mode else {
        return Ok(());
    };
    let kind = mode & 0o170000;
    let unsafe_entry = |reason: &str| RegistryError::ArtifactUnsafeEntry {
        entry: raw.to_string(),
        reason: reason.to_string(),
    };
    if kind == 0o120000 {
        return Err(unsafe_entry("symlinks are not allowed"));
    }
    if kind != 0 && kind != 0o100000 && kind != 0o040000 {
        return Err(unsafe_entry("special files are not allowed"));
    }
    Ok(())
}

async fn write_entry(
    destination: &Path,
    reader: &mut impl Read,
    unix_mode: Option<u32>,
    budget: &mut ExtractOutcome,
    limit: u64,
) -> Result<(), RegistryError> {
    if let Some(parent) = destination.parent() {
        tokio::fs::create_dir_all(parent)
            .await
            .map_err(|source| RegistryError::Io {
                path: parent.to_path_buf(),
                source,
            })?;
    }
    let mut output = tokio::fs::File::create(destination)
        .await
        .map_err(|source| RegistryError::Io {
            path: destination.to_path_buf(),
            source,
        })?;
    let mut buffer = vec![0_u8; CHUNK_BYTES];
    loop {
        let read = reader
            .read(&mut buffer)
            .map_err(|error| RegistryError::ArtifactCorrupt {
                reason: error.to_string(),
            })?;
        if read == 0 {
            break;
        }
        budget.bytes = budget.bytes.saturating_add(read as u64);
        if budget.bytes > limit {
            return Err(RegistryError::ArtifactExtractedTooLarge { limit });
        }
        output
            .write_all(&buffer[..read])
            .await
            .map_err(|source| RegistryError::Io {
                path: destination.to_path_buf(),
                source,
            })?;
    }
    output.flush().await.map_err(|source| RegistryError::Io {
        path: destination.to_path_buf(),
        source,
    })?;
    drop(output);
    apply_mode(destination, unix_mode).await?;
    budget.entries += 1;
    Ok(())
}

async fn apply_mode(path: &Path, unix_mode: Option<u32>) -> Result<(), RegistryError> {
    #[cfg(unix)]
    if let Some(mode) = unix_mode {
        use std::os::unix::fs::PermissionsExt;
        let mut permissions = tokio::fs::metadata(path)
            .await
            .map_err(|source| RegistryError::Io {
                path: path.to_path_buf(),
                source,
            })?
            .permissions();
        permissions.set_mode(mode & 0o777);
        tokio::fs::set_permissions(path, permissions)
            .await
            .map_err(|source| RegistryError::Io {
                path: path.to_path_buf(),
                source,
            })?;
    }
    #[cfg(not(unix))]
    let _ = (path, unix_mode);
    Ok(())
}

async fn extract_zip(
    artifact_path: &Path,
    payload_dir: &Path,
    options: &ArtifactInstallOptions,
    progress: &ProgressReporter,
) -> Result<ExtractOutcome, RegistryError> {
    let file = open_reader(artifact_path).await?;
    let mut archive =
        zip::ZipArchive::new(file).map_err(|error| RegistryError::ArtifactCorrupt {
            reason: format!("cannot read zip: {error}"),
        })?;
    if archive.len() > options.max_entries {
        return Err(RegistryError::ArtifactTooManyEntries {
            limit: options.max_entries,
        });
    }

    // Pass one: screen every entry so a hostile archive is rejected before any
    // file is created.
    let mut entries = Vec::with_capacity(archive.len());
    let mut seen = HashMap::new();
    let mut declared_total = 0_u64;
    for index in 0..archive.len() {
        let entry = archive
            .by_index(index)
            .map_err(|error| RegistryError::ArtifactCorrupt {
                reason: format!("cannot read zip entry {index}: {error}"),
            })?;
        let raw = entry
            .name()
            .map_err(|error| RegistryError::ArtifactCorrupt {
                reason: format!("cannot read zip entry name {index}: {error}"),
            })?
            .to_string();
        screen_unix_mode(&raw, entry.unix_mode())?;
        let Some((path, comparison_key)) = validate_entry_path(&raw)? else {
            continue;
        };
        record_collision(&mut seen, &comparison_key, &raw)?;
        declared_total = declared_total.saturating_add(entry.size());
        if declared_total > options.max_extracted_bytes {
            return Err(RegistryError::ArtifactExtractedTooLarge {
                limit: options.max_extracted_bytes,
            });
        }
        entries.push(SafeEntry {
            raw,
            path,
            index,
            is_dir: entry.is_dir(),
            unix_mode: entry.unix_mode(),
        });
    }

    // Pass two: materialise. Byte counts are re-checked against what actually
    // comes out of the decompressor, not against the declared sizes.
    let mut budget = ExtractOutcome {
        entries: 0,
        bytes: 0,
    };
    let expected_total = declared_total;
    for entry in &entries {
        let mut zipped =
            archive
                .by_index(entry.index)
                .map_err(|error| RegistryError::ArtifactCorrupt {
                    reason: format!("cannot read zip entry {}: {error}", entry.raw),
                })?;
        let destination = payload_dir.join(&entry.path);
        ensure_inside(payload_dir, &destination)?;
        if entry.is_dir {
            tokio::fs::create_dir_all(&destination)
                .await
                .map_err(|source| RegistryError::Io {
                    path: destination,
                    source,
                })?;
            continue;
        }
        write_entry(
            &destination,
            &mut zipped,
            entry.unix_mode,
            &mut budget,
            options.max_extracted_bytes,
        )
        .await?;
        progress.report(ArtifactProgress::new(
            ArtifactPhase::Extracting,
            budget.bytes,
            expected_total.max(budget.bytes),
        ));
    }
    Ok(budget)
}

enum TarEvent {
    Dir {
        path: PathBuf,
    },
    FileStart {
        path: PathBuf,
        unix_mode: Option<u32>,
        declared_total: u64,
    },
    FileChunk(Vec<u8>),
    FileEnd,
}

fn stream_tar_gz_entries(
    file: impl Read + Send + 'static,
    options: &ArtifactInstallOptions,
    tx: &tokio::sync::mpsc::Sender<Result<TarEvent, RegistryError>>,
) -> Result<(), RegistryError> {
    let decoder = flate2::read::GzDecoder::new(file);
    let mut archive = tar::Archive::new(decoder);
    let mut seen = HashMap::new();
    let mut entry_count = 0_usize;
    let mut declared_total = 0_u64;
    let entries = archive
        .entries()
        .map_err(|error| RegistryError::ArtifactCorrupt {
            reason: format!("cannot read tar: {error}"),
        })?;
    for entry in entries {
        let mut entry = entry.map_err(|error| RegistryError::ArtifactCorrupt {
            reason: format!("cannot read tar entry: {error}"),
        })?;
        entry_count += 1;
        if entry_count > options.max_entries {
            return Err(RegistryError::ArtifactTooManyEntries {
                limit: options.max_entries,
            });
        }
        let raw = entry
            .path()
            .map_err(|error| RegistryError::ArtifactCorrupt {
                reason: format!("cannot read tar entry path: {error}"),
            })?
            .to_string_lossy()
            .into_owned();
        screen_tar_entry(&raw, entry.header().entry_type())?;
        let Some((path, comparison_key)) = validate_entry_path(&raw)? else {
            continue;
        };
        record_collision(&mut seen, &comparison_key, &raw)?;
        let declared_size = entry.header().size().unwrap_or(0);
        declared_total = declared_total.saturating_add(declared_size);
        if declared_total > options.max_extracted_bytes {
            return Err(RegistryError::ArtifactExtractedTooLarge {
                limit: options.max_extracted_bytes,
            });
        }
        if entry.header().entry_type().is_dir() {
            if tx.blocking_send(Ok(TarEvent::Dir { path })).is_err() {
                return Ok(());
            }
            continue;
        }
        let unix_mode = entry.header().mode().ok();
        if tx
            .blocking_send(Ok(TarEvent::FileStart {
                path,
                unix_mode,
                declared_total,
            }))
            .is_err()
        {
            return Ok(());
        }
        let mut buffer = vec![0_u8; CHUNK_BYTES];
        loop {
            let read = entry
                .read(&mut buffer)
                .map_err(|error| RegistryError::ArtifactCorrupt {
                    reason: error.to_string(),
                })?;
            if read == 0 {
                break;
            }
            if tx
                .blocking_send(Ok(TarEvent::FileChunk(buffer[..read].to_vec())))
                .is_err()
            {
                return Ok(());
            }
        }
        if tx.blocking_send(Ok(TarEvent::FileEnd)).is_err() {
            return Ok(());
        }
    }
    Ok(())
}

async fn extract_tar_gz(
    artifact_path: &Path,
    payload_dir: &Path,
    options: &ArtifactInstallOptions,
    progress: &ProgressReporter,
) -> Result<ExtractOutcome, RegistryError> {
    let file = open_reader(artifact_path).await?;
    let (tx, mut rx) = tokio::sync::mpsc::channel(8);
    let cloned_options = options.clone();
    let producer = tokio::task::spawn_blocking(move || {
        if let Err(error) = stream_tar_gz_entries(file, &cloned_options, &tx) {
            let _ = tx.blocking_send(Err(error));
        }
    });

    let mut budget = ExtractOutcome {
        entries: 0,
        bytes: 0,
    };
    let mut current_file: Option<(PathBuf, tokio::fs::File, Option<u32>, u64)> = None;
    while let Some(event) = rx.recv().await {
        match event? {
            TarEvent::Dir { path } => {
                let destination = payload_dir.join(&path);
                ensure_inside(payload_dir, &destination)?;
                tokio::fs::create_dir_all(&destination)
                    .await
                    .map_err(|source| RegistryError::Io {
                        path: destination,
                        source,
                    })?;
            }
            TarEvent::FileStart {
                path,
                unix_mode,
                declared_total,
            } => {
                let destination = payload_dir.join(&path);
                ensure_inside(payload_dir, &destination)?;
                if let Some(parent) = destination.parent() {
                    tokio::fs::create_dir_all(parent).await.map_err(|source| {
                        RegistryError::Io {
                            path: parent.to_path_buf(),
                            source,
                        }
                    })?;
                }
                let output = tokio::fs::File::create(&destination)
                    .await
                    .map_err(|source| RegistryError::Io {
                        path: destination.clone(),
                        source,
                    })?;
                current_file = Some((destination, output, unix_mode, declared_total));
            }
            TarEvent::FileChunk(chunk) => {
                let Some((destination, output, _, declared_total)) = current_file.as_mut() else {
                    continue;
                };
                budget.bytes = budget.bytes.saturating_add(chunk.len() as u64);
                if budget.bytes > options.max_extracted_bytes {
                    return Err(RegistryError::ArtifactExtractedTooLarge {
                        limit: options.max_extracted_bytes,
                    });
                }
                output
                    .write_all(&chunk)
                    .await
                    .map_err(|source| RegistryError::Io {
                        path: destination.clone(),
                        source,
                    })?;
                progress.report(ArtifactProgress::new(
                    ArtifactPhase::Extracting,
                    budget.bytes,
                    (*declared_total).max(budget.bytes),
                ));
            }
            TarEvent::FileEnd => {
                if let Some((destination, mut output, unix_mode, declared_total)) =
                    current_file.take()
                {
                    output.flush().await.map_err(|source| RegistryError::Io {
                        path: destination.clone(),
                        source,
                    })?;
                    drop(output);
                    apply_mode(&destination, unix_mode).await?;
                    budget.entries += 1;
                    progress.report(ArtifactProgress::new(
                        ArtifactPhase::Extracting,
                        budget.bytes,
                        declared_total.max(budget.bytes),
                    ));
                }
            }
        }
    }
    producer
        .await
        .map_err(|error| RegistryError::ArtifactCorrupt {
            reason: format!("tar extraction task panicked: {error}"),
        })?;
    Ok(budget)
}

fn screen_tar_entry(raw: &str, entry_type: tar::EntryType) -> Result<(), RegistryError> {
    let unsafe_entry = |reason: &str| RegistryError::ArtifactUnsafeEntry {
        entry: raw.to_string(),
        reason: reason.to_string(),
    };
    if entry_type.is_symlink() {
        return Err(unsafe_entry("symlinks are not allowed"));
    }
    if entry_type.is_hard_link() {
        return Err(unsafe_entry("hard links are not allowed"));
    }
    if !entry_type.is_file() && !entry_type.is_dir() {
        return Err(unsafe_entry("special files are not allowed"));
    }
    Ok(())
}

async fn extract_binary(
    spec: &ArtifactSpec,
    artifact_path: &Path,
    payload_dir: &Path,
) -> Result<ExtractOutcome, RegistryError> {
    let name = spec
        .binary_name
        .as_deref()
        .ok_or_else(|| RegistryError::ArtifactUnsafeEntry {
            entry: "<unnamed>".to_string(),
            reason: "binary artifacts require a binary_name".to_string(),
        })?;
    let Some((relative, _)) = validate_entry_path(name)? else {
        return Err(RegistryError::ArtifactUnsafeEntry {
            entry: name.to_string(),
            reason: "binary_name must be a portable relative path".to_string(),
        });
    };
    let destination = payload_dir.join(&relative);
    ensure_inside(payload_dir, &destination)?;
    let bytes = tokio::fs::copy(artifact_path, &destination)
        .await
        .map_err(|source| RegistryError::Io {
            path: destination.clone(),
            source,
        })?;
    #[cfg(unix)]
    apply_mode(&destination, Some(EXECUTABLE_MODE)).await?;
    Ok(ExtractOutcome { entries: 1, bytes })
}

/// Opens the artifact with a synchronous reader for the archive crates while
/// keeping the file open through tokio, so no blocking call happens on the
/// async executor's own thread pool.
async fn open_reader(path: &Path) -> Result<impl Read + std::io::Seek, RegistryError> {
    let file = tokio::fs::File::open(path)
        .await
        .map_err(|source| RegistryError::Io {
            path: path.to_path_buf(),
            source,
        })?;
    Ok(file.into_std().await)
}

#[cfg(test)]
#[path = "artifact_extract_tests.rs"]
mod tests;

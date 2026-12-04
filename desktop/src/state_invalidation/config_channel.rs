//! `plugins.json` change channel (#350 / T20).
//!
//! `plugins.json` is the single enablement authority (#346), and it is a plain
//! file that anyone can edit: the desktop toggle, `aiwc`, or the user's own
//! editor. The resident host therefore cannot poll a table for it — it watches the
//! operating system's file notifications.
//!
//! ### Why the parent directory is watched too
//!
//! [`plugin_manager::EnabledPluginsStore`] writes **atomically**: a sibling temp
//! file (`.plugins.json.<pid>-<n>.tmp`), an fsync, then a `rename(2)` over the
//! target. A rename publishes a brand-new inode, so a watch registered on the old
//! inode sees nothing. Watching the containing directory catches the directory
//! entry change regardless of which writer style produced it.
//!
//! ### Why the content hash, not the event count
//!
//! One logical write produces one to three OS events (temp create, temp write,
//! rename). Comparing a SHA-256 of the file content means the change is reported
//! exactly when the bytes actually differ, so a rename-only event, an `mtime`
//! touch or a rewrite of identical content can never wake the frontend.

use crate::state_invalidation::payload::StateInvalidatedPayload;
use notify::{RecursiveMode, Watcher};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

/// Debounce window that folds one atomic write's event burst into one report.
///
/// Small enough to stay inside the 100 ms end-to-end budget: OS notification
/// (single-digit ms) + this window + one small file read.
pub(crate) const COALESCE_WINDOW: Duration = Duration::from_millis(25);

/// Long-lived `plugins.json` watcher.
///
/// Dropping it stops the OS watch; the debounce thread then exits on its own when
/// the last sender goes away.
pub(crate) struct PluginsFileChannel {
    _watcher: notify::RecommendedWatcher,
}

impl PluginsFileChannel {
    /// Watch `plugins_json` and its parent directory, reporting real content
    /// changes through `on_change`.
    ///
    /// The payload's tenant is resolved at report time through `resolve_tenant`:
    /// `plugins.json` itself is process-global, but a window can only invalidate
    /// caches for the tenant it is showing, so the notice names whichever tenant is
    /// active when the bytes changed.
    ///
    /// The first report never fires for a pre-existing file: the current content
    /// hash is adopted as the baseline before the watch becomes live.
    pub(crate) fn start(
        plugins_json: PathBuf,
        resolve_tenant: Box<dyn Fn() -> String + Send>,
        on_change: Box<dyn Fn(StateInvalidatedPayload) + Send>,
    ) -> Result<Self, notify::Error> {
        let directory = plugins_json
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("."));
        std::fs::create_dir_all(&directory)?;

        let baseline = PluginsContent::read(&plugins_json);

        let (sender, receiver) = std::sync::mpsc::channel::<()>();
        let mut watcher =
            notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
                let Ok(event) = event else {
                    return;
                };
                if event.paths.iter().any(|path| is_plugins_json_entry(path)) {
                    let _ = sender.send(());
                }
            })?;
        // The parent directory is the load-bearing watch: it survives the inode
        // replacement an atomic write performs.
        watcher.watch(&directory, RecursiveMode::NonRecursive)?;
        if plugins_json.exists() {
            // Direct file watch additionally catches in-place rewrites by editors
            // that do not use temp+rename. Never fatal: the directory watch covers us.
            let _ = watcher.watch(&plugins_json, RecursiveMode::NonRecursive);
        }

        std::thread::Builder::new()
            .name("plugins-json-watch".to_string())
            .spawn(move || {
                run_debounce(receiver, plugins_json, baseline, resolve_tenant, on_change)
            })
            .map_err(notify::Error::io)?;

        Ok(Self { _watcher: watcher })
    }
}

/// Arms of the debounce loop; extracted so tests can drive it deterministically.
fn run_debounce(
    receiver: Receiver<()>,
    plugins_json: PathBuf,
    mut baseline: PluginsContent,
    resolve_tenant: Box<dyn Fn() -> String + Send>,
    on_change: Box<dyn Fn(StateInvalidatedPayload) + Send>,
) {
    while receiver.recv().is_ok() {
        // Fold the rest of this write's event burst into the same report.
        let deadline = Instant::now() + COALESCE_WINDOW;
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                break;
            }
            match receiver.recv_timeout(remaining) {
                Ok(()) => {}
                Err(RecvTimeoutError::Timeout) | Err(RecvTimeoutError::Disconnected) => break,
            }
        }
        let observed = PluginsContent::read(&plugins_json);
        if observed == baseline {
            continue;
        }
        baseline = observed;
        on_change(StateInvalidatedPayload::for_plugin_config(resolve_tenant()));
    }
}

/// Content identity of `plugins.json` for change detection.
#[derive(Debug, Clone, PartialEq, Eq)]
enum PluginsContent {
    /// Readable file: SHA-256 of its bytes.
    Hash([u8; 32]),
    /// Absent, unreadable, or a directory. Distinct from the hash of an empty file.
    Missing,
}

impl PluginsContent {
    /// Never returns an error: a transiently missing file (the gap between unlink
    /// and rename) must not be reported as "content became empty".
    fn read(path: &Path) -> Self {
        match std::fs::read(path) {
            Ok(bytes) => {
                use sha2::{Digest, Sha256};
                let mut hasher = Sha256::new();
                hasher.update(&bytes);
                PluginsContent::Hash(hasher.finalize().into())
            }
            Err(_) => PluginsContent::Missing,
        }
    }
}

/// Whether a notification path names `plugins.json` or one of its atomic-write
/// temp siblings.
///
/// Filtering matters: `$ASSETIWEAVE_HOME` also holds `app.db`, `app.db-wal` and
/// `app.db-shm`, so an unfiltered directory watch would fire on every SQLite
/// commit.
fn is_plugins_json_entry(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
        return false;
    };
    if name == plugin_manager::PLUGINS_FILE_NAME {
        return true;
    }
    name.starts_with(&format!(".{}.", plugin_manager::PLUGINS_FILE_NAME)) && name.ends_with(".tmp")
}

#[cfg(test)]
#[path = "config_channel_tests.rs"]
mod tests;

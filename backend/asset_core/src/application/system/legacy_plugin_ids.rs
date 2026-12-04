//! #338: one-time, idempotent migration of legacy `io.github.util6.*` plugin ids.
//!
//! The publisher moved from the GitHub-scoped namespace `io.github.util6.*` to
//! the brand namespace `com.assetiweave.*` (#336). Ids live on three surfaces
//! that must move **together**, otherwise the user's installed plugin silently
//! disappears:
//!
//! 1. **SQLite** — `app_extensions`, `app_extension_versions`,
//!    `app_extension_catalog_releases` and the urls inside
//!    `app_extensions.capability_meta_json`. Owned by the migration
//!    `20261204000001_migrate_legacy_plugin_ids.sql`, because a migration cannot
//!    touch the filesystem.
//! 2. **Disk** — `conversation-adapters/packages/<id>/versions/<ver>/`. Owned by
//!    this startup step, which runs right after the pool applied the migration.
//! 3. **`plugins.json`** — the declarative enablement list. Owned by
//!    [`plugin_manager::EnabledPluginsStore`], which normalizes on read.
//!
//! ## Ordering and failure handling
//!
//! The startup step does all filesystem work first and only then updates the
//! path columns in a single `BEGIN IMMEDIATE` transaction. If a directory cannot
//! be renamed, or the transaction fails, every directory touched by this run is
//! moved back to its legacy location, so the database never points at a
//! directory that does not exist. A crash between the two phases is repaired on
//! the next start: the legacy directory may already be gone, but the pair is
//! still derived from the stored install paths, so the rows are rewritten then.
//!
//! Ids are never rewritten by hand: [`plugin_manager::normalize_plugin_id`] is
//! the single authority, and [`plugin_manager::is_legacy_brand_id`] decides which
//! directories are migrated (`io.github.util6x.agent` is a different publisher
//! and is left alone).

use crate::backend::application::prelude::{AppError, AppResult};
use crate::backend::store::begin_immediate;
use plugin_manager::{is_legacy_brand_id, normalize_plugin_id, EnabledPluginsStore};
use sqlx::SqlitePool;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// Directory under `conversation-adapters/` that holds one folder per package id.
pub const PACKAGES_DIR_NAME: &str = "packages";
/// Immutable per-version directory inside a package folder.
pub const VERSIONS_DIR_NAME: &str = "versions";

/// What a single startup pass changed. `Default` is the no-op report.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct LegacyPluginIdMigrationReport {
    /// Package directories renamed to their branded name.
    pub renamed_directories: usize,
    /// Package directories merged into an existing branded directory.
    pub merged_directories: usize,
    /// `app_extensions` rows whose stored paths were rewritten.
    pub rewritten_package_rows: u64,
    /// `app_extension_versions` rows whose stored paths were rewritten.
    pub rewritten_version_rows: u64,
    /// `conversation_adapters` rows whose stored paths were rewritten.
    pub rewritten_adapter_rows: u64,
    /// Whether `plugins.json` actually had something to normalize.
    pub plugins_json_rewritten: bool,
}

impl LegacyPluginIdMigrationReport {
    /// True when the pass touched nothing, i.e. the migration already ran.
    pub fn is_noop(&self) -> bool {
        *self == Self::default()
    }

    fn record(&mut self, change: &DirectoryChange) {
        match change {
            DirectoryChange::Renamed { .. } => self.renamed_directories += 1,
            DirectoryChange::Merged { .. } => self.merged_directories += 1,
        }
    }
}

/// Startup wrapper: migrate and log, never abort the boot.
///
/// A failed pass leaves the database pointing at the legacy directories that are
/// still on disk (ids are already branded, local paths stay legacy), so the app
/// keeps working and the pass is retried on the next start. This mirrors the
/// existing `migrate_legacy_dev_override_packages_on_startup` precedent.
pub async fn migrate_legacy_plugin_ids_on_startup(
    pool: &SqlitePool,
    home: &Path,
    packages_root: &Path,
) {
    match migrate_legacy_plugin_ids(pool, home, packages_root).await {
        Ok(report) if report.is_noop() => {}
        Ok(report) => tracing::info!(
            target: "assetiweave.operation",
            operation = "app.plugin.legacy_id_migration",
            renamed_directories = report.renamed_directories,
            merged_directories = report.merged_directories,
            rewritten_package_rows = report.rewritten_package_rows,
            rewritten_version_rows = report.rewritten_version_rows,
            rewritten_adapter_rows = report.rewritten_adapter_rows,
            plugins_json_rewritten = report.plugins_json_rewritten,
            "legacy io.github.util6 plugin ids were migrated to com.assetiweave"
        ),
        Err(error) => tracing::warn!(
            target: "assetiweave.operation",
            operation = "app.plugin.legacy_id_migration",
            error = %error,
            "legacy plugin id migration was skipped; it will be retried on the next start"
        ),
    }
}

/// One pass of the paired migration. Idempotent: a second call is a no-op.
pub async fn migrate_legacy_plugin_ids(
    pool: &SqlitePool,
    home: &Path,
    packages_root: &Path,
) -> AppResult<LegacyPluginIdMigrationReport> {
    let pairs = collect_id_pairs(pool, packages_root).await?;
    let mut report = LegacyPluginIdMigrationReport::default();
    let mut undo: Vec<DirectoryChange> = Vec::new();

    // Phase 1 — filesystem. Nothing is written to the database until every
    // directory is where it belongs.
    for (legacy_id, branded_id) in &pairs {
        match migrate_package_directory(packages_root, legacy_id, branded_id).await {
            Ok(Some(change)) => {
                report.record(&change);
                undo.push(change);
            }
            Ok(None) => {}
            Err(error) => {
                rollback_directories(&undo).await;
                return Err(AppError::external(format!(
                    "legacy package directory `{legacy_id}` could not be migrated to `{branded_id}`: {error}"
                )));
            }
        }
    }

    // Phase 2 — database, one transaction for every pair.
    if let Err(error) = rewrite_registered_paths(pool, &pairs, &mut report).await {
        rollback_directories(&undo).await;
        return Err(AppError::external(format!(
            "legacy package paths could not be rewritten in the database: {error}"
        )));
    }

    // Phase 3 — the committed transaction is the point of no return: only now may
    // a merged legacy directory (whose versions were moved out) be removed.
    for change in &undo {
        if let DirectoryChange::Merged { legacy, .. } = change {
            remove_merged_directory(legacy).await;
        }
    }

    // Phase 4 — `plugins.json` is an independent declaration file; a problem
    // there must not abort the disk/database pair.
    report.plugins_json_rewritten = normalize_plugins_json(home).await;

    Ok(report)
}

/// A directory change that a failed pass must be able to undo.
#[derive(Debug, Clone)]
enum DirectoryChange {
    Renamed {
        legacy: PathBuf,
        branded: PathBuf,
    },
    Merged {
        legacy: PathBuf,
        moved: Vec<(PathBuf, PathBuf)>,
    },
}

/// Derive the `legacy -> branded` pairs that may need migrating.
///
/// The disk is the source of truth for what can be renamed; the stored install
/// paths add pairs whose directory was already renamed by an earlier pass that
/// did not manage to commit the database update (crash recovery).
async fn collect_id_pairs(
    pool: &SqlitePool,
    packages_root: &Path,
) -> AppResult<BTreeSet<(String, String)>> {
    let mut pairs = BTreeSet::new();

    match tokio::fs::read_dir(packages_root).await {
        Ok(mut entries) => {
            while let Some(entry) = entries.next_entry().await.map_err(|error| {
                AppError::external(format!("read {}: {error}", packages_root.display()))
            })? {
                let file_type = entry.file_type().await.map_err(|error| {
                    AppError::external(format!("stat {}: {error}", entry.path().display()))
                })?;
                if !file_type.is_dir() {
                    continue;
                }
                let name = entry.file_name().to_string_lossy().into_owned();
                if is_legacy_brand_id(&name) {
                    pairs.insert((name.clone(), normalize_plugin_id(&name).into_owned()));
                }
            }
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => {
            return Err(AppError::external(format!(
                "read {}: {error}",
                packages_root.display()
            )))
        }
    }

    for sql in [
        "SELECT install_dir FROM app_extensions WHERE install_dir IS NOT NULL",
        "SELECT install_dir FROM app_extension_versions",
    ] {
        for install_dir in sqlx::query_scalar::<_, String>(sql).fetch_all(pool).await? {
            if let Some(legacy_id) = legacy_package_id_from_path(&install_dir) {
                pairs.insert((
                    legacy_id.clone(),
                    normalize_plugin_id(&legacy_id).into_owned(),
                ));
            }
        }
    }

    Ok(pairs)
}

/// Extract the package id from a stored path that still names a legacy package
/// folder (`.../packages/io.github.util6.codex-session/versions/1.0.0`).
fn legacy_package_id_from_path(path: &str) -> Option<String> {
    let marker = format!("{PACKAGES_DIR_NAME}/");
    let (_, after) = path.split_once(&marker)?;
    let candidate = after.split('/').next()?;
    if is_legacy_brand_id(candidate) {
        Some(candidate.to_string())
    } else {
        None
    }
}

/// Move one package folder. A rename is atomic; when a branded folder already
/// exists the immutable version folders are merged into it one by one, and a
/// partial merge undoes itself before returning the error.
async fn migrate_package_directory(
    packages_root: &Path,
    legacy_id: &str,
    branded_id: &str,
) -> std::io::Result<Option<DirectoryChange>> {
    let legacy_dir = packages_root.join(legacy_id);
    let branded_dir = packages_root.join(branded_id);
    if !tokio::fs::try_exists(&legacy_dir).await? {
        // Nothing to rename; a branded directory may already be in place.
        return Ok(None);
    }
    if !tokio::fs::try_exists(&branded_dir).await? {
        tokio::fs::rename(&legacy_dir, &branded_dir).await?;
        return Ok(Some(DirectoryChange::Renamed {
            legacy: legacy_dir,
            branded: branded_dir,
        }));
    }

    let legacy_versions = legacy_dir.join(VERSIONS_DIR_NAME);
    let branded_versions = branded_dir.join(VERSIONS_DIR_NAME);
    tokio::fs::create_dir_all(&branded_versions).await?;
    let mut moved = Vec::new();
    match merge_versions(&legacy_versions, &branded_versions, &mut moved).await {
        Ok(()) => Ok(Some(DirectoryChange::Merged {
            legacy: legacy_dir,
            moved,
        })),
        Err(error) => {
            for (from, to) in moved.iter().rev() {
                if let Err(restore) = tokio::fs::rename(to, from).await {
                    tracing::warn!(
                        target: "assetiweave.operation",
                        operation = "app.plugin.legacy_id_migration",
                        from = %from.display(),
                        error = %restore,
                        "could not roll back a merged version directory"
                    );
                }
            }
            Err(error)
        }
    }
}

async fn merge_versions(
    legacy_versions: &Path,
    branded_versions: &Path,
    moved: &mut Vec<(PathBuf, PathBuf)>,
) -> std::io::Result<()> {
    let mut entries = match tokio::fs::read_dir(legacy_versions).await {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    while let Some(entry) = entries.next_entry().await? {
        let from = entry.path();
        let name = entry.file_name();
        let to = branded_versions.join(&name);
        if tokio::fs::try_exists(&to).await? {
            // The branded copy wins; the legacy duplicate is dropped with the
            // legacy folder once the transaction commits.
            continue;
        }
        tokio::fs::rename(&from, &to).await?;
        moved.push((from, to));
    }
    Ok(())
}

async fn rollback_directories(changes: &[DirectoryChange]) {
    for change in changes.iter().rev() {
        let result = match change {
            DirectoryChange::Renamed { legacy, branded } => {
                tokio::fs::rename(branded, legacy).await
            }
            DirectoryChange::Merged { moved, .. } => {
                let mut failure = None;
                for (from, to) in moved.iter().rev() {
                    if let Err(error) = tokio::fs::rename(to, from).await {
                        failure = Some(error);
                    }
                }
                match failure {
                    Some(error) => Err(error),
                    None => Ok(()),
                }
            }
        };
        if let Err(error) = result {
            tracing::warn!(
                target: "assetiweave.operation",
                operation = "app.plugin.legacy_id_migration",
                error = %error,
                "could not roll back a legacy package directory"
            );
        }
    }
}

/// Remove a legacy folder whose versions were merged out of it. Refuses when a
/// regular file is still inside, so unexpected user data is never deleted.
async fn remove_merged_directory(legacy: &Path) {
    match contains_regular_file(legacy).await {
        Ok(true) => tracing::warn!(
            target: "assetiweave.operation",
            operation = "app.plugin.legacy_id_migration",
            path = %legacy.display(),
            "a merged legacy package directory still contains files; leaving it in place"
        ),
        Ok(false) => {
            if let Err(error) = tokio::fs::remove_dir_all(legacy).await {
                tracing::warn!(
                    target: "assetiweave.operation",
                    operation = "app.plugin.legacy_id_migration",
                    path = %legacy.display(),
                    error = %error,
                    "could not remove a merged legacy package directory"
                );
            }
        }
        Err(error) => tracing::warn!(
            target: "assetiweave.operation",
            operation = "app.plugin.legacy_id_migration",
            path = %legacy.display(),
            error = %error,
            "could not inspect a merged legacy package directory"
        ),
    }
}

async fn contains_regular_file(directory: &Path) -> std::io::Result<bool> {
    let mut entries = match tokio::fs::read_dir(directory).await {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(error),
    };
    while let Some(entry) = entries.next_entry().await? {
        let file_type = entry.file_type().await?;
        if file_type.is_file() {
            return Ok(true);
        }
        if file_type.is_dir() && Box::pin(contains_regular_file(&entry.path())).await? {
            return Ok(true);
        }
    }
    Ok(false)
}

const PACKAGE_PATH_REWRITE_SQL: &str = r#"
    UPDATE app_extensions
    SET install_dir = replace(install_dir, ?1, ?2),
        capability_meta_json = replace(capability_meta_json, ?1, ?2)
    WHERE instr(coalesce(install_dir, ''), ?1) > 0
       OR instr(capability_meta_json, ?1) > 0
"#;

const VERSION_PATH_REWRITE_SQL: &str = r#"
    UPDATE app_extension_versions
    SET install_dir = replace(install_dir, ?1, ?2)
    WHERE instr(install_dir, ?1) > 0
"#;

const ADAPTER_PATH_REWRITE_SQL: &str = r#"
    UPDATE conversation_adapters
    SET manifest_path = replace(manifest_path, ?1, ?2),
        executable_path = replace(executable_path, ?1, ?2)
    WHERE instr(coalesce(manifest_path, ''), ?1) > 0
       OR instr(coalesce(executable_path, ''), ?1) > 0
"#;

/// Rewrite the stored paths of every pair inside one transaction.
///
/// Adapter identity (`conversation_adapters.id`, `conversation_streams.adapter_id`)
/// is never touched — only the file locations inside the package folder move.
async fn rewrite_registered_paths(
    pool: &SqlitePool,
    pairs: &BTreeSet<(String, String)>,
    report: &mut LegacyPluginIdMigrationReport,
) -> AppResult<()> {
    let mut transaction = begin_immediate(pool)
        .await
        .map_err(|error| AppError::external(format!("begin transaction: {error}")))?;
    for (legacy_id, branded_id) in pairs {
        let from = format!("{PACKAGES_DIR_NAME}/{legacy_id}");
        let to = format!("{PACKAGES_DIR_NAME}/{branded_id}");
        report.rewritten_package_rows += sqlx::query(PACKAGE_PATH_REWRITE_SQL)
            .bind(&from)
            .bind(&to)
            .execute(&mut *transaction)
            .await?
            .rows_affected();
        report.rewritten_version_rows += sqlx::query(VERSION_PATH_REWRITE_SQL)
            .bind(&from)
            .bind(&to)
            .execute(&mut *transaction)
            .await?
            .rows_affected();
        report.rewritten_adapter_rows += sqlx::query(ADAPTER_PATH_REWRITE_SQL)
            .bind(&from)
            .bind(&to)
            .execute(&mut *transaction)
            .await?
            .rows_affected();
    }
    transaction
        .commit()
        .await
        .map_err(|error| AppError::external(format!("commit transaction: {error}")))?;
    Ok(())
}

/// Normalize `$ASSETIWEAVE_HOME/plugins.json` when it holds a legacy id.
///
/// Returns whether the file was rewritten. Failures are logged, never fatal: the
/// enablement list is a declaration and the store already normalizes ids on
/// read, so a stale file cannot make a plugin disappear.
async fn normalize_plugins_json(home: &Path) -> bool {
    let store = EnabledPluginsStore::new(home);
    let path = store.path();
    let raw = match tokio::fs::read_to_string(&path).await {
        Ok(raw) => raw,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return false,
        Err(error) => {
            tracing::warn!(
                target: "assetiweave.operation",
                operation = "app.plugin.legacy_id_migration",
                path = %path.display(),
                error = %error,
                "plugins.json could not be read; legacy ids are normalized on read anyway"
            );
            return false;
        }
    };
    let needs_rewrite = match serde_json::from_str::<serde_json::Value>(&raw) {
        Ok(document) => document
            .get("enabledPlugins")
            .and_then(serde_json::Value::as_array)
            .is_some_and(|ids| raw_ids_need_normalization(ids)),
        Err(error) => {
            tracing::warn!(
                target: "assetiweave.operation",
                operation = "app.plugin.legacy_id_migration",
                path = %path.display(),
                error = %error,
                "plugins.json is not valid json; leaving it untouched"
            );
            return false;
        }
    };
    if !needs_rewrite {
        return false;
    }
    let plugins = match store.load().await {
        Ok(plugins) => plugins,
        Err(error) => {
            tracing::warn!(
                target: "assetiweave.operation",
                operation = "app.plugin.legacy_id_migration",
                path = %path.display(),
                error = %error,
                "plugins.json could not be normalized; leaving it untouched"
            );
            return false;
        }
    };
    match store.save(&plugins).await {
        Ok(()) => true,
        Err(error) => {
            tracing::warn!(
                target: "assetiweave.operation",
                operation = "app.plugin.legacy_id_migration",
                path = %path.display(),
                error = %error,
                "plugins.json could not be written; legacy ids are normalized on read anyway"
            );
            false
        }
    }
}

/// Whether the raw list differs from its normalized, deduplicated form.
fn raw_ids_need_normalization(ids: &[serde_json::Value]) -> bool {
    let mut normalized: Vec<String> = Vec::with_capacity(ids.len());
    for id in ids {
        let Some(id) = id.as_str() else {
            return true;
        };
        if id.trim().is_empty() {
            return true;
        }
        let candidate = normalize_plugin_id(id).into_owned();
        if candidate != id {
            return true;
        }
        if normalized.contains(&candidate) {
            return true;
        }
        normalized.push(candidate);
    }
    false
}

#[cfg(test)]
#[path = "legacy_plugin_ids_tests.rs"]
mod tests;

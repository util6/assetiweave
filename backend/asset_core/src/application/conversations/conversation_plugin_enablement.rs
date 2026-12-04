//! #346: `$ASSETIWEAVE_HOME/plugins.json` is the single authority for
//! conversation-adapter enablement.
//!
//! Every read path derives "effective enabled" from this file instead of the
//! legacy `conversation_adapters.enabled` column:
//!
//! - adapter listing and runtime status projection,
//! - the sync pipeline's selection of participating adapters,
//! - the web-account sync precondition.
//!
//! The file is read on every call. It is tiny (a handful of ids) and the read is
//! sub-millisecond, so the resident process must **never** keep a cached enabled
//! set as a second source of truth — otherwise an external edit would require a
//! restart.
//!
//! Plugin ids live in the branded `com.assetiweave.*` namespace while adapter ids
//! are the manifest ids (`claude-code`). The package table is the bridge; an
//! adapter is enabled when either its package id or its adapter id is declared.

use crate::backend::application::prelude::*;
use crate::backend::application::{AppError, AppResult};
use crate::backend::domain::{ConversationAdapter, StateDomain};
use plugin_manager::{EnabledPlugins, EnabledPluginsStore, PluginError, PluginErrorKind};

/// The effective result of flipping one adapter's `plugins.json` declaration.
///
/// `enabled` is re-read from the file after the write, so callers render the
/// persisted truth instead of an optimistic guess. `source` is a stable marker
/// naming the single authority, so a JSON consumer can assert where the state
/// came from without inferring it from `plugins_file`.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ConversationAdapterEnablement {
    pub adapter_id: String,
    pub enabled: bool,
    pub plugins_file: String,
    pub source: String,
}

/// Marker value for [`ConversationAdapterEnablement::source`].
pub const ENABLEMENT_SOURCE: &str = "plugins.json";

/// Why an otherwise declared plugin cannot take part in sync right now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PluginSkip {
    pub(crate) reason: &'static str,
    pub(crate) message: String,
}

impl PluginSkip {
    pub(crate) fn disabled(adapter_id: &str) -> Self {
        Self {
            reason: "plugin_disabled",
            message: format!("conversation plugin is not enabled in plugins.json: {adapter_id}"),
        }
    }

    pub(crate) fn unavailable(adapter_id: &str, reason: impl Into<String>) -> Self {
        Self {
            reason: "plugin_unavailable",
            message: format!("{adapter_id}: {}", reason.into()),
        }
    }

    pub(crate) fn to_value(&self, source_id: &str, adapter_id: &str) -> Value {
        json!({
            "source_id": source_id,
            "adapter_id": adapter_id,
            "reason": self.reason,
            "message": self.message,
        })
    }
}

/// The user's declaration plus the adapter→package bridge needed to resolve it.
#[derive(Debug, Clone, Default)]
pub(crate) struct PluginEnablement {
    declared: EnabledPlugins,
    plugin_by_adapter: BTreeMap<String, String>,
}

impl PluginEnablement {
    pub(crate) fn new(
        declared: EnabledPlugins,
        plugin_by_adapter: BTreeMap<String, String>,
    ) -> Self {
        Self {
            declared,
            plugin_by_adapter,
        }
    }

    /// The branded `com.assetiweave.*` package id for an adapter, or the adapter
    /// id itself when no package bridge is known.
    ///
    /// #349 surfaces plugin-level skips keyed by the package id, so every
    /// adapter id must be resolvable back to the declaration namespace.
    pub(crate) fn plugin_id_for_adapter(&self, adapter_id: &str) -> String {
        self.plugin_by_adapter
            .get(adapter_id)
            .cloned()
            .unwrap_or_else(|| adapter_id.to_string())
    }

    /// Whether the user declared this adapter's plugin enabled.
    ///
    /// Both spellings are accepted: the branded package id from the declaration
    /// file and the manifest adapter id used by every other surface.
    pub(crate) fn is_adapter_enabled(&self, adapter_id: &str) -> bool {
        if self.declared.is_enabled(adapter_id) {
            return true;
        }
        self.plugin_by_adapter
            .get(adapter_id)
            .is_some_and(|package_id| self.declared.is_enabled(package_id))
    }

    /// Overwrite the legacy `enabled` flag on each adapter with the declaration.
    ///
    /// The SQLite column is no longer a business switch; it survives only as a
    /// historical seed for the one-time `plugins.json` initialization.
    pub(crate) fn apply(&self, adapters: &mut [ConversationAdapter]) {
        for adapter in adapters {
            adapter.enabled = self.is_adapter_enabled(&adapter.id);
        }
    }

    /// Why this source must be skipped, or `None` when it may run.
    pub(crate) fn skip_for_source(
        &self,
        adapter_id: &str,
        adapter: Option<&ConversationAdapter>,
    ) -> Option<PluginSkip> {
        if !self.is_adapter_enabled(adapter_id) {
            return Some(PluginSkip::disabled(adapter_id));
        }
        let Some(adapter) = adapter else {
            return Some(PluginSkip::unavailable(
                adapter_id,
                "conversation adapter is not installed",
            ));
        };
        if let Some(reason) = adapter_manifest_unavailable_reason(adapter) {
            return Some(PluginSkip::unavailable(adapter_id, reason));
        }
        None
    }
}

/// Whether an on-disk adapter manifest is present and parseable.
///
/// Missing or corrupt plugin directories are reported as "unavailable" at sync
/// time instead of flipping the user's declaration. Repairing the directory makes
/// the next sync pick the adapter up again without any restart.
pub(crate) fn adapter_manifest_unavailable_reason(adapter: &ConversationAdapter) -> Option<String> {
    if adapter.trust_state == crate::backend::domain::ConversationAdapterTrustState::Untrusted {
        return Some("adapter package is not trusted".to_string());
    }
    let manifest_path = adapter.manifest_path.as_deref()?;
    let path = match crate::backend::infrastructure::path_utils::expand_path(manifest_path) {
        Ok(path) => path,
        Err(error) => return Some(format!("adapter manifest path cannot be resolved: {error}")),
    };
    let bytes = match std::fs::read(&path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Some(format!("adapter manifest is missing: {}", path.display()))
        }
        Err(error) => {
            return Some(format!(
                "adapter manifest is unreadable ({}): {error}",
                path.display()
            ))
        }
    };
    if serde_json::from_slice::<
        crate::backend::infrastructure::conversations::ConversationAdapterManifest,
    >(&bytes)
    .is_err()
    {
        return Some(format!("adapter manifest is corrupt: {}", path.display()));
    }
    None
}

impl AppService {
    /// Path of the declaration file, always inside the active `$ASSETIWEAVE_HOME`.
    pub(crate) fn plugins_json_path(&self) -> PathBuf {
        EnabledPluginsStore::new(self.runtime.config().home_dir.clone()).path()
    }

    /// Load the effective declaration plus the adapter→package bridge.
    ///
    /// A missing file is the empty declaration. A corrupt or newer-schema file is
    /// also treated as empty (with a warning) so one bad file cannot take the
    /// whole surface down; the user can repair or delete it and the next read
    /// reflects the repaired content.
    pub(crate) async fn load_plugin_enablement(&self) -> AppResult<PluginEnablement> {
        let store = EnabledPluginsStore::new(self.runtime.config().home_dir.clone());
        let path = self.plugins_json_path();
        let declared = match store.load().await {
            Ok(declared) => declared,
            Err(error) => {
                tracing::warn!(
                    target: "assetiweave.operation",
                    operation = "app.plugin.enablement_read",
                    path = %path.display(),
                    error = %error,
                    "plugins.json could not be read; treating it as an empty declaration"
                );
                EnabledPlugins::new()
            }
        };
        let packages =
            crate::backend::store::list_conversation_adapter_packages_sqlx(self.db.pool())
                .await
                .map_err(AppError::Store)?;
        let plugin_by_adapter = packages
            .into_iter()
            .map(|package| (package.adapter_id, package.package_id))
            .collect();
        Ok(PluginEnablement::new(declared, plugin_by_adapter))
    }

    /// Declare a just-installed adapter's plugin enabled in `plugins.json`.
    ///
    /// Installation is an explicit user action, so it writes to the single
    /// declaration file instead of resurrecting the legacy SQLite switch. Failure
    /// is reported: the caller installed a package the user expects to run.
    pub(crate) async fn declare_adapter_plugin_enabled(&self, adapter_id: &str) -> AppResult<()> {
        let packages =
            crate::backend::store::list_conversation_adapter_packages_sqlx(self.db.pool())
                .await
                .map_err(AppError::Store)?;
        let plugin_id = packages
            .into_iter()
            .find(|package| package.adapter_id == adapter_id)
            .map(|package| package.package_id)
            .unwrap_or_else(|| adapter_id.to_string());
        let store = EnabledPluginsStore::new(self.runtime.config().home_dir.clone());
        store
            .set_enabled(&plugin_id, true)
            .await
            .map_err(AppError::external)?;
        Ok(())
    }

    /// Symmetric enable/disable of one conversation adapter (#348 / T15).
    ///
    /// `plugins.json` is the single authority, so this only rewrites that file:
    /// no SQLite column is touched. The id is normalized and validated first, so
    /// a traversal or control-character id is rejected before any write. The
    /// adapter id is resolved to its branded package id through the package
    /// bridge, matching how every read path derives "enabled".
    ///
    /// A file-only toggle does not move any business table, so the `adapters`
    /// domain revision is bumped **explicitly** in its own transaction. Without
    /// that forced bump a cross-process reader polling `state_revisions` would
    /// never learn the switch moved (#345 / T13).
    pub async fn set_conversation_adapter_enabled(
        &self,
        adapter_id: &str,
        enabled: bool,
    ) -> AppResult<ConversationAdapterEnablement> {
        let normalized = validated_plugin_id(adapter_id)?;

        let packages =
            crate::backend::store::list_conversation_adapter_packages_sqlx(self.db.pool())
                .await
                .map_err(AppError::Store)?;
        let plugin_id = packages
            .into_iter()
            .find(|package| package.adapter_id == normalized)
            .map(|package| package.package_id)
            .unwrap_or_else(|| normalized.clone());

        let store = EnabledPluginsStore::new(self.runtime.config().home_dir.clone());
        store
            .set_enabled(&plugin_id, enabled)
            .await
            .map_err(plugin_error_to_app)?;

        // Re-read the file so the returned state is what a fresh process sees.
        let effective = self
            .load_plugin_enablement()
            .await?
            .is_adapter_enabled(&normalized);

        // Explicit/forced bump: the business write happened in the filesystem,
        // not in a store transaction, so nothing else would raise the doorbell.
        let mut tx = self.db.pool().begin().await.map_err(AppError::Db)?;
        crate::backend::store::bump_state_revision_sqlx(
            &mut *tx,
            self.tenant_id(),
            StateDomain::Adapters,
        )
        .await
        .map_err(AppError::Store)?;
        tx.commit().await.map_err(AppError::Db)?;

        Ok(ConversationAdapterEnablement {
            adapter_id: normalized,
            enabled: effective,
            plugins_file: store.path().to_string_lossy().to_string(),
            source: ENABLEMENT_SOURCE.to_string(),
        })
    }
}

/// Normalize `raw` with the plugin substrate's authority, surfacing bad ids as
/// validation errors instead of leaking a filesystem error later.
fn validated_plugin_id(raw: &str) -> AppResult<String> {
    let mut probe = EnabledPlugins::new();
    probe.enable(raw).map_err(plugin_error_to_app)?;
    probe
        .ids()
        .first()
        .cloned()
        .ok_or_else(|| AppError::Validation(format!("plugin id must not be empty: `{raw}`")))
}

/// A malformed id is a caller error; every other plugin failure is external.
fn plugin_error_to_app(error: PluginError) -> AppError {
    if error.kind() == PluginErrorKind::InvalidInput {
        AppError::Validation(error.to_string())
    } else {
        AppError::external(error)
    }
}

#[cfg(test)]
#[path = "conversation_plugin_enablement_tests.rs"]
mod tests;

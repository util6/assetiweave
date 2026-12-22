//! Declarative enablement authority backed by SQLite `plugin_enablements`.
//!
//! Every read path derives "effective enabled" from `plugin_enablements` instead
//! of the legacy `conversation_adapters.enabled` column:
//!
//! - adapter listing, catalog entries, and runtime status projection,
//! - the sync pipeline's selection of participating adapters,
//! - the web-account sync precondition.
//!
//! `plugin_enablements` is queried directly on every call and never cached in
//! resident process memory. Reconciliation and broken-package checks never
//! mutate it.
//!
//! Plugin ids live in the branded `com.assetiweave.*` namespace while adapter ids
//! are the manifest ids (`claude-code`). The package table is the bridge; an
//! adapter is enabled when either its package id or its adapter id is declared.

use crate::backend::application::conversations::service::ConversationsService;
use crate::backend::application::prelude::*;
use crate::backend::application::{AppError, AppResult};
use crate::backend::domain::ConversationAdapter;
use plugin_manager::{normalize_plugin_id, EnabledPlugins, PluginError, PluginErrorKind};

/// The effective result of flipping one adapter's `plugin_enablements` row.
///
/// `enabled` is re-read from SQLite after the write, so callers render the
/// persisted truth instead of an optimistic guess. `source` is a stable marker
/// naming the single authority (`sqlite`).
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ConversationAdapterEnablement {
    pub adapter_id: String,
    pub plugin_id: String,
    pub enabled: bool,
    pub source: String,
}

/// Marker value for [`ConversationAdapterEnablement::source`].
pub const ENABLEMENT_SOURCE: &str = "sqlite";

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
            message: format!("conversation plugin is not enabled: {adapter_id}"),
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
    /// Both spellings are accepted: the branded package id from `plugin_enablements`
    /// and the manifest adapter id used by every other surface.
    pub(crate) fn is_adapter_enabled(&self, adapter_id: &str) -> bool {
        if self.declared.is_enabled(adapter_id) {
            return true;
        }
        self.plugin_by_adapter
            .get(adapter_id)
            .is_some_and(|package_id| self.declared.is_enabled(package_id))
    }

    /// Whether either the package id or its adapter id is declared enabled.
    pub(crate) fn is_plugin_or_adapter_enabled(
        &self,
        package_id: Option<&str>,
        adapter_id: Option<&str>,
    ) -> bool {
        if package_id.is_some_and(|id| self.declared.is_enabled(id)) {
            return true;
        }
        adapter_id.is_some_and(|id| self.is_adapter_enabled(id))
    }

    /// Overwrite the legacy `enabled` flag on each adapter with the declaration.
    ///
    /// `conversation_adapters.enabled` is no longer a business switch; it is
    /// hydrated on read from `plugin_enablements`.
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

impl ConversationsService {
    /// Load the effective declaration plus the adapter→package bridge from SQLite.
    pub(crate) async fn load_plugin_enablement(&self) -> AppResult<PluginEnablement> {
        let enabled_ids = crate::backend::store::list_enabled_plugin_ids_sqlx(self.kernel.pool())
            .await
            .map_err(AppError::Store)?;
        let mut declared = EnabledPlugins::new();
        for id in enabled_ids {
            if let Err(error) = declared.enable(&id) {
                tracing::warn!(
                    target: "assetiweave.operation",
                    operation = "app.plugin.enablement_read",
                    plugin_id = %id,
                    error = %error,
                    "ignoring invalid plugin id in plugin_enablements"
                );
            }
        }
        let packages =
            crate::backend::store::list_conversation_adapter_packages_sqlx(self.kernel.pool())
                .await
                .map_err(AppError::Store)?;
        let plugin_by_adapter = packages
            .into_iter()
            .map(|package| {
                (
                    package.adapter_id,
                    normalize_plugin_id(&package.package_id).into_owned(),
                )
            })
            .collect();
        Ok(PluginEnablement::new(declared, plugin_by_adapter))
    }

    async fn resolve_plugin_and_aliases(
        &self,
        raw_or_adapter_id: &str,
        normalized: &str,
    ) -> AppResult<(String, Vec<String>)> {
        let packages =
            crate::backend::store::list_conversation_adapter_packages_sqlx(self.kernel.pool())
                .await
                .map_err(AppError::Store)?;
        let mut aliases = std::collections::BTreeSet::new();
        let canonical = if let Some(package) = packages.into_iter().find(|package| {
            package.adapter_id == raw_or_adapter_id
                || package.adapter_id == normalized
                || normalize_plugin_id(&package.package_id) == normalized
        }) {
            let canonical = normalize_plugin_id(&package.package_id).into_owned();
            aliases.insert(package.adapter_id);
            aliases.insert(package.package_id);
            aliases.insert(normalized.to_string());
            aliases.insert(raw_or_adapter_id.to_string());
            canonical
        } else {
            aliases.insert(raw_or_adapter_id.to_string());
            normalized.to_string()
        };
        aliases.remove(&canonical);
        Ok((canonical, aliases.into_iter().collect()))
    }

    /// Declare a just-installed adapter's plugin enabled in `plugin_enablements`.
    pub(crate) async fn declare_adapter_plugin_enabled(&self, adapter_id: &str) -> AppResult<()> {
        let normalized = validated_plugin_id(adapter_id)?;
        let (plugin_id, aliases) = self
            .resolve_plugin_and_aliases(adapter_id, &normalized)
            .await?;
        let alias_refs = aliases.iter().map(String::as_str).collect::<Vec<_>>();
        crate::backend::store::set_plugin_enabled_clearing_aliases_and_bump_adapters_sqlx(
            self.kernel.pool(),
            &plugin_id,
            &alias_refs,
            true,
        )
        .await
        .map_err(AppError::Store)?;
        Ok(())
    }

    /// Symmetric enable/disable of one conversation adapter or plugin package.
    ///
    /// `plugin_enablements` is the single authority, so this atomically writes
    /// that table, clears any stale alias spellings, and bumps `StateDomain::Adapters`
    /// across all tenants in the same SQLite transaction.
    pub async fn set_conversation_adapter_enabled(
        &self,
        adapter_id: &str,
        enabled: bool,
    ) -> AppResult<ConversationAdapterEnablement> {
        let normalized = validated_plugin_id(adapter_id)?;
        let (plugin_id, aliases) = self
            .resolve_plugin_and_aliases(adapter_id, &normalized)
            .await?;
        let alias_refs = aliases.iter().map(String::as_str).collect::<Vec<_>>();

        crate::backend::store::set_plugin_enabled_clearing_aliases_and_bump_adapters_sqlx(
            self.kernel.pool(),
            &plugin_id,
            &alias_refs,
            enabled,
        )
        .await
        .map_err(AppError::Store)?;

        let effective = self
            .load_plugin_enablement()
            .await?
            .is_plugin_or_adapter_enabled(Some(&plugin_id), Some(&normalized));

        Ok(ConversationAdapterEnablement {
            adapter_id: normalized,
            plugin_id,
            enabled: effective,
            source: ENABLEMENT_SOURCE.to_string(),
        })
    }
}

/// Normalize `raw` with the plugin substrate's authority, surfacing bad ids as
/// validation errors instead of leaking a storage error later.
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

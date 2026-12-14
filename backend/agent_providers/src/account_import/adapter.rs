//! The domain-neutral importer-adapter boundary.
//!
//! An **import adapter** is the only thing that knows *where* a third-party account store
//! lives and *how* its on-disk format is shaped. Everything above this module — the preview,
//! the de-duplication, the control-plane write — is vendor-neutral and talks to adapters only
//! through this trait.
//!
//! Three properties are structural rather than documented:
//!
//! 1. **Read-only.** [`AccountImportAdapter::discover`] has no write channel at all: an
//!    adapter that wanted to mutate the source directory would have to reach for `std::fs`
//!    itself, and nothing in this crate gives it a reason to.
//! 2. **Self-describing.** [`AccountImportAdapter::descriptor`] is the single declaration of
//!    identity and capability, so the registry never hard-codes a product name.
//! 3. **Forward-compatible.** The quota-observation and TOTP-entry seams default to
//!    "unsupported / empty", which is what lets a later phase adopt the same adapter boundary
//!    without reworking any adapter that already exists.
//!
//! [`AccountImportRoot`] deliberately carries an opaque `state` slot: an adapter may need to
//! remember something about its own probe (a per-source directory, an index generation) that
//! has no meaning in the neutral vocabulary, and forcing it into a shared struct would leak
//! vendor shape back into this module.

use std::{
    any::Any,
    fmt,
    path::{Path, PathBuf},
    sync::Arc,
};

use agent_contracts::DriverKind;
use serde_json::Value;

use super::AccountImportDiscovery;
use crate::{error::ProviderServiceError, paths::PathAnchors};

/// What one adapter declares about itself.
///
/// This is the only place an adapter's identity is spelled, so adding a second import source
/// never means touching the registry, the service or the host command surface.
#[derive(Clone, Debug)]
pub struct AccountImportAdapterDescriptor {
    /// Stable, persisted namespace for `import_source`. Never a display string.
    pub adapter_id: &'static str,
    /// Human-readable name for the source picker.
    pub display_name: &'static str,
    /// One-line explanation of what this source reads.
    pub summary: &'static str,
    /// Target engines this adapter can produce accounts for.
    pub supported_drivers: Vec<DriverKind>,
    /// Which read-only capabilities this adapter actually implements.
    pub capabilities: AccountImportCapabilities,
}

/// The read-only capabilities an adapter claims.
///
/// `read_only` is not a preference an adapter may decline — it is a declaration the registry
/// surfaces so the UI can state the guarantee. The two extension flags say whether the
/// corresponding default-empty seam is really implemented.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AccountImportCapabilities {
    /// Discovery never writes to the source directory.
    pub read_only: bool,
    /// [`AccountImportAdapter::read_quota_observations`] returns real data.
    pub quota_observations: bool,
    /// [`AccountImportAdapter::discover_totp_entries`] returns real data.
    pub totp_entries: bool,
}

impl Default for AccountImportCapabilities {
    fn default() -> Self {
        Self {
            read_only: true,
            quota_observations: false,
            totp_entries: false,
        }
    }
}

/// The resolved local data root one adapter would read.
///
/// `state` is the adapter's own opaque carry-over from the probe. Keeping it boxed behind
/// `Any` is what stops a vendor-specific concept (a per-source directory, an index
/// generation) from being promoted into the neutral vocabulary.
pub struct AccountImportRoot {
    /// The directory the adapter would read, when it found one.
    pub root: Option<PathBuf>,
    /// Stable machine identifier of the probe step that produced `root`.
    pub origin: Option<String>,
    /// Human-readable explanation of how the root was located.
    pub detail: String,
    /// Adapter-private probe state; never inspected outside the adapter that produced it.
    pub(crate) state: Option<Box<dyn Any + Send + Sync>>,
}

impl AccountImportRoot {
    /// Builds a root with no adapter-private state.
    pub fn new(root: Option<PathBuf>, origin: Option<String>, detail: String) -> Self {
        Self {
            root,
            origin,
            detail,
            state: None,
        }
    }

    /// Attaches adapter-private probe state.
    pub(crate) fn with_state(mut self, state: Box<dyn Any + Send + Sync>) -> Self {
        self.state = Some(state);
        self
    }

    /// Reads back adapter-private probe state of type `T`.
    pub(crate) fn state<T: 'static>(&self) -> Option<&T> {
        self.state.as_ref()?.downcast_ref::<T>()
    }

    /// True when this probe found a readable directory.
    pub fn detected(&self) -> bool {
        self.root.is_some()
    }
}

impl fmt::Debug for AccountImportRoot {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AccountImportRoot")
            .field("root", &self.root)
            .field("origin", &self.origin)
            .field("detail", &self.detail)
            .field("state", &self.state.as_ref().map(|_| "<adapter-private>"))
            .finish()
    }
}

/// One quota window observed in an external store.
///
/// A read-only seam for a later phase: today every adapter returns an empty vector, so the
/// shape here only has to be stable enough that adopting it costs no rework.
#[derive(Clone, Debug, Default)]
pub struct ExternalQuotaObservation {
    /// The external store's own key for the account this observation belongs to.
    pub external_account_key: Option<String>,
    /// Account identity as the external store spelled it.
    pub account_identifier: Option<String>,
    /// Window label (`5h`, `weekly`, …) as the external store spelled it.
    pub label: Option<String>,
    /// Consumed percentage in `0..=100`.
    pub used_percent: Option<f64>,
    /// Remaining percentage in `0..=100`.
    pub remaining_percent: Option<f64>,
    /// RFC 3339 reset time, when the external store declares one.
    pub resets_at: Option<String>,
    /// RFC 3339 time the external store recorded the observation.
    pub observed_at: Option<String>,
}

/// One TOTP credential entry discovered in an external store.
///
/// A read-only seam for a later phase. The secret is in memory only and is redacted by
/// `Debug`, exactly like a discovered account credential.
#[derive(Clone, Default)]
pub struct ExternalTotpEntry {
    /// Account identity as the external store spelled it.
    pub account_identifier: Option<String>,
    /// Issuer the external store declared.
    pub issuer: Option<String>,
    /// Label the external store declared.
    pub label: Option<String>,
    /// The shared secret, in memory only.
    pub secret: Option<Value>,
}

impl fmt::Debug for ExternalTotpEntry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ExternalTotpEntry")
            .field("account_identifier", &self.account_identifier)
            .field("issuer", &self.issuer)
            .field("label", &self.label)
            .field(
                "secret",
                &self.secret.as_ref().map(|_| "<redacted>".to_string()),
            )
            .finish()
    }
}

/// One external account source this build can import from.
pub trait AccountImportAdapter: Send + Sync {
    /// Declares identity and capability. Called once per registry listing, never cached.
    fn descriptor(&self) -> AccountImportAdapterDescriptor;

    /// Resolves this adapter's local data root.
    ///
    /// `explicit` is a directory the user chose; it wins over every automatic step. A probe
    /// that finds nothing returns a root with `root: None` rather than an error, because a
    /// machine without this store must still be able to list every adapter.
    fn probe_root(&self, home: &Path, explicit: Option<&Path>) -> AccountImportRoot;

    /// Reads every account this adapter can see under `root`.
    ///
    /// Strictly read-only. A missing or unreadable directory yields an empty discovery
    /// rather than an error.
    fn discover(
        &self,
        root: &AccountImportRoot,
        anchors: &PathAnchors,
    ) -> Result<AccountImportDiscovery, ProviderServiceError>;

    /// Reads quota windows the external store already observed.
    ///
    /// Default: unsupported. Adapters opt in by overriding this and setting
    /// [`AccountImportCapabilities::quota_observations`].
    fn read_quota_observations(
        &self,
        _root: &AccountImportRoot,
        _anchors: &PathAnchors,
    ) -> Result<Vec<ExternalQuotaObservation>, ProviderServiceError> {
        Ok(Vec::new())
    }

    /// Reads TOTP credential entries the external store already holds.
    ///
    /// Default: unsupported. Adapters opt in by overriding this and setting
    /// [`AccountImportCapabilities::totp_entries`].
    fn discover_totp_entries(
        &self,
        _root: &AccountImportRoot,
        _anchors: &PathAnchors,
    ) -> Result<Vec<ExternalTotpEntry>, ProviderServiceError> {
        Ok(Vec::new())
    }
}

/// The set of import sources this build knows.
///
/// The registry owns no vendor knowledge: it is a list of trait objects plus lookup by the
/// id each adapter declared for itself.
#[derive(Clone, Default)]
pub struct AccountImportRegistry {
    adapters: Vec<Arc<dyn AccountImportAdapter>>,
}

impl AccountImportRegistry {
    /// An empty registry, for callers that want to compose their own set.
    pub fn empty() -> Self {
        Self::default()
    }

    /// Adds one adapter. Registration order is the order the UI lists sources in.
    pub fn register(&mut self, adapter: Arc<dyn AccountImportAdapter>) {
        self.adapters.push(adapter);
    }

    /// Every registered adapter, in registration order.
    pub fn adapters(&self) -> &[Arc<dyn AccountImportAdapter>] {
        &self.adapters
    }

    /// Looks one adapter up by the id it declared.
    pub fn get(&self, adapter_id: &str) -> Option<Arc<dyn AccountImportAdapter>> {
        self.adapters
            .iter()
            .find(|adapter| adapter.descriptor().adapter_id == adapter_id)
            .cloned()
    }

    /// Every declared descriptor, in registration order.
    pub fn descriptors(&self) -> Vec<AccountImportAdapterDescriptor> {
        self.adapters
            .iter()
            .map(|adapter| adapter.descriptor())
            .collect()
    }

    /// Number of registered adapters.
    pub fn len(&self) -> usize {
        self.adapters.len()
    }

    /// True when no adapter is registered.
    pub fn is_empty(&self) -> bool {
        self.adapters.is_empty()
    }
}

impl fmt::Debug for AccountImportRegistry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AccountImportRegistry")
            .field(
                "adapter_ids",
                &self
                    .adapters
                    .iter()
                    .map(|adapter| adapter.descriptor().adapter_id)
                    .collect::<Vec<_>>(),
            )
            .finish()
    }
}

#[cfg(test)]
#[path = "adapter_tests.rs"]
mod tests;

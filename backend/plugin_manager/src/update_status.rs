//! Four-state update verdict for one installed plugin.
//!
//! Every plugin surface used to compare version strings by hand, and several
//! compared them lexicographically (`"10.0.0" < "9.0.0"`) or silently treated an
//! unparsable version as "an update is available". [`UpdateStatus`] is the single
//! authority instead, and it is **strict**:
//!
//! | Relationship | State |
//! | --- | --- |
//! | `remote > local` | [`UpdateStatus::UpdateAvailable`] |
//! | `remote == local` | [`UpdateStatus::UpToDate`] |
//! | `remote < local` | [`UpdateStatus::AheadOfRemote`] |
//! | remote could not be read | [`UpdateStatus::Offline`] |
//!
//! Precedence follows SemVer 2.0: numeric identifiers compare numerically,
//! a prerelease sorts *below* its release, and build metadata never affects
//! precedence. A string that is not a complete `major.minor.patch` version is an
//! explicit [`PluginError::InvalidVersion`] — never a silent "update available".
//!
//! The state serialises as a tagged envelope so the frontend can switch on it
//! without re-deriving anything:
//!
//! ```
//! use plugin_manager::UpdateStatus;
//!
//! let status = UpdateStatus::evaluate("1.2.3", "1.3.0").unwrap();
//! assert_eq!(status.latest().map(|v| v.to_string()), Some("1.3.0".to_string()));
//! assert_eq!(status.title_key(), "plugin_status_update_available");
//! ```

use chrono::{DateTime, Utc};
use schemars::JsonSchema;
use semver::Version;
use serde::{Deserialize, Serialize};

use crate::error::PluginError;

/// Verdict for comparing an installed plugin version against its registry entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum UpdateStatus {
    /// The installed version *is* the published version.
    UpToDate,

    /// The registry publishes a strictly newer version.
    UpdateAvailable {
        /// Newest published version.
        latest: Version,
    },

    /// The installed version is strictly newer than the registry's.
    ///
    /// Common for developer builds and for a catalog that has been rolled back;
    /// the UI offers "keep mine" rather than a downgrade.
    AheadOfRemote {
        /// Locally installed version.
        local: Version,
    },

    /// The registry could not be read, so no verdict can be given.
    Offline {
        /// When the cached catalog the caller fell back to was last confirmed.
        #[serde(rename = "cachedAt")]
        cached_at: DateTime<Utc>,
    },
}

impl UpdateStatus {
    /// Parses both versions strictly and compares them.
    ///
    /// Returns [`PluginError::InvalidVersion`] naming the offending side
    /// (`local` or `remote`) when either string is not strict SemVer.
    pub fn evaluate(local: &str, remote: &str) -> Result<Self, PluginError> {
        let local = parse_side("local", local)?;
        let remote = parse_side("remote", remote)?;
        Ok(Self::compare(&local, &remote))
    }

    /// Compares two already-parsed versions by SemVer **precedence**.
    ///
    /// `Version`'s own `Ord` breaks ties on build metadata, which SemVer says
    /// must not affect precedence, so `1.2.3+def` would otherwise rank above
    /// `1.2.3+abc`. [`Version::cmp_precedence`] is the correct comparison.
    pub fn compare(local: &Version, remote: &Version) -> Self {
        match remote.cmp_precedence(local) {
            std::cmp::Ordering::Greater => Self::UpdateAvailable {
                latest: remote.clone(),
            },
            std::cmp::Ordering::Less => Self::AheadOfRemote {
                local: local.clone(),
            },
            std::cmp::Ordering::Equal => Self::UpToDate,
        }
    }

    /// The state to report when the registry is unreachable and a cached
    /// catalog of age `cached_at` is being shown.
    pub fn offline(cached_at: DateTime<Utc>) -> Self {
        Self::Offline { cached_at }
    }

    /// The published version, when the comparison produced one.
    pub fn latest(&self) -> Option<&Version> {
        match self {
            Self::UpdateAvailable { latest } => Some(latest),
            _ => None,
        }
    }

    /// The locally installed version, when the comparison produced one.
    pub fn local(&self) -> Option<&Version> {
        match self {
            Self::AheadOfRemote { local } => Some(local),
            _ => None,
        }
    }

    /// Whether the state asks the user to do something.
    ///
    /// `AheadOfRemote` counts: it means the catalog disagrees with what is on
    /// disk, which the user should at least be told about.
    pub fn is_actionable(&self) -> bool {
        matches!(
            self,
            Self::UpdateAvailable { .. } | Self::AheadOfRemote { .. }
        )
    }

    /// Stable i18n key describing the state.
    pub fn title_key(&self) -> &'static str {
        match self {
            Self::UpToDate => "plugin_status_up_to_date",
            Self::UpdateAvailable { .. } => "plugin_status_update_available",
            Self::AheadOfRemote { .. } => "plugin_status_ahead_of_remote",
            Self::Offline { .. } => "plugin_status_offline",
        }
    }
}

fn parse_side(field: &'static str, raw: &str) -> Result<Version, PluginError> {
    Version::parse(raw).map_err(|error| PluginError::invalid_version(field, raw, error.to_string()))
}

#[cfg(test)]
#[path = "update_status_tests.rs"]
mod tests;

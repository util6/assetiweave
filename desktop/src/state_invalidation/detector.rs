//! Revision diffing for the cross-process state-sync host (#350 / T20).
//!
//! Pure decision logic: no filesystem, no database, no Tauri types. The host
//! feeds in the active tenant plus a freshly read [`StateRevisions`] snapshot and
//! gets back one [`Observation`]. Everything that decides "is this a real state
//! change worth waking the frontend for?" lives here so it can be unit tested
//! without a window or a resident event loop.

use crate::backend::domain::{StateDomain, StateRevisions};

/// Outcome of comparing one observed snapshot against the detector's baseline.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Observation {
    /// The baseline already held these exact values — zero further work.
    Unchanged,
    /// First observation ever: the baseline was adopted silently.
    Initialized,
    /// The stored history diverged *backwards* (database restored from a backup).
    /// The baseline was rebuilt silently because a monotonic "greater than"
    /// test can never converge against a lower counter.
    BaselineReset,
    /// These domains advanced strictly past the baseline. Baseline updated.
    Advanced(Vec<StateDomain>),
}

impl Observation {
    /// Domains that must be reported to listeners; empty for every silent arm.
    #[cfg(test)]
    pub(crate) fn advanced_domains(&self) -> &[StateDomain] {
        match self {
            Observation::Advanced(domains) => domains,
            _ => &[],
        }
    }
}

/// Baseline of the five domain revisions.
#[derive(Debug, Default)]
pub(crate) struct RevisionDetector {
    initialized: bool,
    baseline: StateRevisions,
}

impl RevisionDetector {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    #[cfg(test)]
    pub(crate) fn baseline(&self) -> &StateRevisions {
        &self.baseline
    }

    /// Compare one observed snapshot against the baseline and move it forward.
    ///
    /// Rules, in order:
    ///
    /// 1. First observation replaces the baseline wholesale and never reports anything.
    /// 2. Any domain that moved *backwards* is treated as a divergent history and
    ///    also replaces the baseline wholesale, silently.
    /// 3. Otherwise a domain is reported only when its revision is strictly
    ///    greater than the baseline. Equal revisions repeat the previous answer:
    ///    `Unchanged`, so the same revision can never be reported twice.
    pub(crate) fn observe(&mut self, observed: &StateRevisions) -> Observation {
        if !self.initialized {
            self.initialized = true;
            self.baseline = observed.clone();
            return Observation::Initialized;
        }

        let mut advanced: Vec<StateDomain> = Vec::new();
        let mut diverged = false;
        for (domain, revision) in observed.entries() {
            let previous = self.baseline.revision(domain);
            if revision < previous {
                diverged = true;
                break;
            }
            if revision > previous {
                advanced.push(domain);
            }
        }

        if diverged {
            self.baseline = observed.clone();
            return Observation::BaselineReset;
        }

        if advanced.is_empty() {
            return Observation::Unchanged;
        }

        for domain in &advanced {
            self.baseline.set(*domain, observed.revision(*domain));
        }
        Observation::Advanced(advanced)
    }
}

#[cfg(test)]
#[path = "detector_tests.rs"]
mod tests;

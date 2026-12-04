//! The resident host's SQLite change loop (#350 / T20).
//!
//! One dedicated read-only connection ([`RevisionBell`]) plus the pure diffing
//! rules ([`RevisionDetector`]) plus a sink for the aggregated event. No Tauri
//! types live here, so the whole loop can be driven by tests against two
//! independent `AppService` instances sharing one temporary database.
//!
//! ### Cost model
//!
//! * Window **hidden** → nothing at all.
//! * Window **visible**, every [`BELL_TICK`] → one `PRAGMA data_version` on the
//!   doorbell connection. If the integer is unchanged the check returns
//!   immediately: no business table is touched, so an idle desktop is invisible to
//!   the application database.
//! * `data_version` moved → one ~6-row primary-key read of `state_revisions`, then
//!   a per-domain diff.
//! * Window **focus** (`WindowEvent::Focused(true)`) → the read-and-diff runs
//!   immediately, skipping the doorbell, so an alt-tab back always shows the truth.
//!
//! ### The `settings` domain decision
//!
//! `app_settings` is a single global row, but `state_revisions` is per tenant
//! (#345), so a settings save is recorded against **the tenant that performed the
//! write** — the semantics #345 shipped. The host honours that as-is: it compares
//! the `settings` revision of the **active tenant only**. Consequence, accepted
//! and documented in the ticket report: a settings save performed by another
//! process while a *different* tenant was active is not announced by this channel.
//! Inventing a second global revision row would fork the per-tenant contract of
//! #345 and desynchronise the CLI, so it is deliberately not done.
//!
//! ### Tenant switching
//!
//! The active tenant is resolved on every check instead of being captured once.
//! [`RevisionDetector`] rebuilds its baseline whenever the tenant identity changes,
//! which covers *every* way the active tenant can move — the `switch_tenant`
//! command, a startup activation, or a future activation path — instead of just
//! the one Tauri command we know about today.

use crate::state_invalidation::bell::RevisionBell;
use crate::state_invalidation::detector::{Observation, RevisionDetector};
use crate::state_invalidation::payload::StateInvalidatedPayload;
use std::time::Duration;
use tokio::sync::mpsc::UnboundedReceiver;

/// Interval of the doorbell check while the window is visible.
pub(crate) const BELL_TICK: Duration = Duration::from_secs(2);

/// Why a check is running; decides whether the doorbell is consulted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Trigger {
    /// Window focus: read the revisions immediately, always.
    Focus,
    /// Periodic tick: consult `PRAGMA data_version` first and stop early.
    Tick,
}

/// Resident revision watcher.
pub(crate) struct RevisionPump {
    bell: RevisionBell,
    detector: RevisionDetector,
    last_data_version: i64,
    resolve_tenant: Box<dyn Fn() -> String + Send>,
    is_window_visible: Box<dyn Fn() -> bool + Send>,
    emit: Box<dyn Fn(StateInvalidatedPayload) + Send>,
}

impl RevisionPump {
    /// Build a pump, seeding **both** baselines up front.
    ///
    /// * The doorbell generation is read from the live connection so the first tick
    ///   does not mistake startup for a change.
    /// * The revision baseline is adopted from the active tenant immediately. If it
    ///   were left for the first tick, everything committed between `build()` and
    ///   that first tick would be diffed against "all zeroes" and silently swallowed
    ///   as the initial adoption.
    pub(crate) fn new(
        bell: RevisionBell,
        resolve_tenant: Box<dyn Fn() -> String + Send>,
        is_window_visible: Box<dyn Fn() -> bool + Send>,
        emit: Box<dyn Fn(StateInvalidatedPayload) + Send>,
    ) -> rusqlite::Result<Self> {
        let last_data_version = bell.data_version()?;
        let mut detector = RevisionDetector::new();
        let tenant_id = resolve_tenant();
        if let Ok(observed) = bell.read_revisions(&tenant_id) {
            let _ = detector.observe(&tenant_id, &observed);
        }
        Ok(Self {
            bell,
            detector,
            last_data_version,
            resolve_tenant,
            is_window_visible,
            emit,
        })
    }

    /// Current doorbell generation; exposed for tests and diagnostics.
    #[cfg(test)]
    pub(crate) fn data_version(&self) -> i64 {
        self.last_data_version
    }

    /// Run one check and report at most one aggregated payload.
    ///
    /// Returns the payload that was emitted, or `None` when nothing was.
    ///
    /// The two reads below are single primary-key lookups on a dedicated
    /// connection — microseconds, no lock contention with the writer pool — so they
    /// run inline rather than crossing a `spawn_blocking` boundary that would cost
    /// more than the work itself.
    pub(crate) fn check(&mut self, trigger: Trigger) -> Option<StateInvalidatedPayload> {
        if trigger == Trigger::Tick {
            match self.bell.data_version() {
                Ok(version) if version == self.last_data_version => return None,
                Ok(version) => self.last_data_version = version,
                Err(error) => {
                    tracing::warn!(
                        action = "state_invalidation.data_version",
                        error = %error,
                        "doorbell read failed; deferring to the next tick"
                    );
                    return None;
                }
            }
        }

        let tenant_id = (self.resolve_tenant)();
        let observed = match self.bell.read_revisions(&tenant_id) {
            Ok(observed) => observed,
            Err(error) => {
                tracing::warn!(
                    action = "state_invalidation.revisions",
                    tenant_id = %tenant_id,
                    error = %error,
                    "state revision read failed; deferring to the next tick"
                );
                return None;
            }
        };

        let Observation::Advanced(domains) = self.detector.observe(&tenant_id, &observed) else {
            return None;
        };
        let payload = StateInvalidatedPayload::from_state_domains(tenant_id, &domains)?;
        (self.emit)(payload.clone());
        Some(payload)
    }

    /// Drive the pump until the focus channel closes.
    ///
    /// `focus` carries `WindowEvent::Focused(true)` notifications from the Tauri
    /// window callback; the periodic tick is skipped while the window is hidden so
    /// a minimised window costs nothing at all.
    pub(crate) async fn run(mut self, mut focus: UnboundedReceiver<()>) {
        let mut ticker = tokio::time::interval(BELL_TICK);
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        // The first tick of a fresh `interval` resolves immediately; the focus path
        // owns startup, so drop it.
        ticker.tick().await;

        loop {
            tokio::select! {
                biased;
                signal = focus.recv() => {
                    if signal.is_none() {
                        return;
                    }
                    let _ = self.check(Trigger::Focus);
                }
                _ = ticker.tick() => {
                    if (self.is_window_visible)() {
                        let _ = self.check(Trigger::Tick);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
#[path = "pump_tests.rs"]
mod tests;

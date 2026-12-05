//! Control-plane doorbell (#378).
//!
//! Providers live in the independent `control_plane.sqlite`, which has no
//! `state_revisions` table. A change made by another process (`aiwc`, a
//! background task) is detected purely from `PRAGMA data_version` on one
//! dedicated read-only connection, then announced as a `providers` domain token
//! on the existing aggregated `state-invalidated` track. It never appends to a
//! persisted event table and never opens a private `*-task-updated` track
//! (ADR-0017). The domain token is an open string so it does not touch the
//! app.db [`crate::backend::domain::StateDomain`] enum.

use crate::state_invalidation::bell::RevisionBell;
use crate::state_invalidation::payload::StateInvalidatedPayload;
use crate::state_invalidation::pump::{Trigger, BELL_TICK};
use tokio::sync::mpsc::UnboundedReceiver;

/// Resident watcher over the provider control-plane database.
pub(crate) struct ProviderPump {
    bell: RevisionBell,
    last_data_version: i64,
    resolve_tenant: Box<dyn Fn() -> String + Send>,
    is_window_visible: Box<dyn Fn() -> bool + Send>,
    emit: Box<dyn Fn(StateInvalidatedPayload) + Send>,
}

impl ProviderPump {
    /// Build a pump, seeding the doorbell generation so startup is not mistaken
    /// for a change.
    pub(crate) fn new(
        bell: RevisionBell,
        resolve_tenant: Box<dyn Fn() -> String + Send>,
        is_window_visible: Box<dyn Fn() -> bool + Send>,
        emit: Box<dyn Fn(StateInvalidatedPayload) + Send>,
    ) -> rusqlite::Result<Self> {
        let last_data_version = bell.data_version()?;
        Ok(Self {
            bell,
            last_data_version,
            resolve_tenant,
            is_window_visible,
            emit,
        })
    }

    /// Run one check and report at most one aggregated `providers` payload.
    ///
    /// Focus and tick behave the same at the doorbell level — both compare
    /// `data_version`; focus is simply not gated on window visibility (handled by
    /// the caller). The integer only moves when another connection commits, so an
    /// idle control plane costs a single cheap pragma.
    pub(crate) fn check(&mut self, _trigger: Trigger) -> Option<StateInvalidatedPayload> {
        let version = match self.bell.data_version() {
            Ok(version) => version,
            Err(error) => {
                tracing::warn!(
                    action = "state_invalidation.provider_data_version",
                    error = %error,
                    "control-plane doorbell read failed; deferring to the next tick"
                );
                return None;
            }
        };
        if version == self.last_data_version {
            return None;
        }
        self.last_data_version = version;
        let tenant_id = (self.resolve_tenant)();
        let payload = StateInvalidatedPayload::from_domain_tokens(tenant_id, &["providers"])?;
        (self.emit)(payload.clone());
        Some(payload)
    }

    /// Drive the pump until the focus channel closes. The periodic tick is
    /// skipped while the window is hidden so a minimised app costs nothing.
    pub(crate) async fn run(mut self, mut focus: UnboundedReceiver<()>) {
        let mut ticker = tokio::time::interval(BELL_TICK);
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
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
#[path = "provider_pump_tests.rs"]
mod tests;

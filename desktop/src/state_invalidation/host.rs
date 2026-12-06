//! Tauri glue for the cross-process state-sync host (#350 / T20).
//!
//! Everything that needs a window, an `AppHandle` or the Tauri event emitter lives
//! here and nowhere else: the watcher decisions, the doorbell and the diffing are
//! all Tauri-free modules so they can be tested without a webview.
//!
//! Wiring, in boot order:
//!
//! 1. [`focus_signal`] creates the channel *before* `Builder::default()` so
//!    `on_window_event` can hold the sender while `.manage(AppState)` has not run
//!    yet.
//! 2. [`spawn`] runs after `.build(context)`, when an `AppHandle` exists to emit on.
//!
//! The window callback only ever pushes a `()` into an unbounded channel; it never
//! touches SQLite on the UI thread.

use crate::backend::infrastructure::runtime::AppRuntime;
use crate::state_invalidation::bell::RevisionBell;
use crate::state_invalidation::payload::{StateInvalidatedPayload, STATE_INVALIDATED_EVENT};
use crate::state_invalidation::provider_pump::{ProviderChangeHook, ProviderPump};
use crate::state_invalidation::pump::RevisionPump;
use agent_providers::AssetCoreExecutionBridge;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tauri::{AppHandle, Emitter, Manager};
use tokio::sync::mpsc::{self, UnboundedReceiver, UnboundedSender};

/// Clonable wake-up handle captured by the window-event callback.
#[derive(Clone)]
pub(crate) struct FocusSignal {
    sender: UnboundedSender<()>,
}

impl FocusSignal {
    /// Ask the pump to read the revisions immediately (window gained focus).
    pub(crate) fn notify_focus(&self) {
        // A closed receiver only means the app is shutting down.
        let _ = self.sender.send(());
    }
}

/// Create the focus channel; the receiver belongs to [`spawn`].
pub(crate) fn focus_signal() -> (FocusSignal, UnboundedReceiver<()>) {
    let (sender, receiver) = mpsc::unbounded_channel();
    (FocusSignal { sender }, receiver)
}

/// Start the resident state-invalidation doorbell pump.
///
/// Never blocks startup: a failure to open the doorbell is logged and the
/// channel alone is disabled.
pub(crate) fn spawn(app: AppHandle, runtime: Arc<AppRuntime>, focused: UnboundedReceiver<()>) {
    let db_path = runtime.db_path().to_path_buf();

    spawn_revision_pump(&app, &db_path, runtime, focused);
}

/// Start the control-plane doorbell pump (#378).
///
/// Watches `control_plane.sqlite` through its own read-only connection,
/// refreshes the host execution bridge's synchronous cache when an external
/// process commits, and emits a `providers` token on `state-invalidated`.
/// Never blocks startup: an unopenable doorbell disables the channel and logs once.
pub(crate) fn spawn_provider(
    app: AppHandle,
    runtime: Arc<AppRuntime>,
    control_plane_db_path: PathBuf,
    execution_bridge: Arc<AssetCoreExecutionBridge>,
    focused: UnboundedReceiver<()>,
) {
    let bell = match RevisionBell::open_read_only(&control_plane_db_path) {
        Ok(bell) => bell,
        Err(error) => {
            tracing::warn!(
                action = "state_invalidation.provider_doorbell",
                path = %control_plane_db_path.display(),
                error = %error,
                "control-plane read-only doorbell unavailable; provider channel disabled"
            );
            return;
        }
    };

    let tenant_runtime = runtime.clone();
    let visible_app = app.clone();
    let emit_app = app.clone();
    let on_change: ProviderChangeHook = Box::new(move || {
        let bridge = Arc::clone(&execution_bridge);
        Box::pin(async move {
            if let Err(error) = bridge.refresh_cache().await {
                tracing::warn!(
                    action = "state_invalidation.provider_bridge_refresh",
                    error = %error,
                    "failed to refresh execution bridge cache after external control-plane write"
                );
            }
        })
    });
    let pump = match ProviderPump::new(
        bell,
        Box::new(move || tenant_runtime.context().tenant.id.clone()),
        Box::new(move || is_main_window_visible(&visible_app)),
        Some(on_change),
        Box::new(move |payload| emit_invalidated(&emit_app, payload)),
    ) {
        Ok(pump) => pump,
        Err(error) => {
            tracing::warn!(
                action = "state_invalidation.provider_doorbell",
                error = %error,
                "failed to read the initial control-plane data_version; provider channel disabled"
            );
            return;
        }
    };

    tauri::async_runtime::spawn(pump.run(focused));
}

/// Emit one aggregated `state-invalidated` event.
fn emit_invalidated(app: &AppHandle, payload: StateInvalidatedPayload) {
    if let Err(error) = app.emit(STATE_INVALIDATED_EVENT, &payload) {
        tracing::warn!(
            action = "state_invalidation.emit",
            tenant_id = %payload.tenant_id,
            domains = %payload.domains.join(","),
            error = %error,
            "failed to emit state-invalidated"
        );
    }
}

fn spawn_revision_pump(
    app: &AppHandle,
    db_path: &Path,
    runtime: Arc<AppRuntime>,
    focused: UnboundedReceiver<()>,
) {
    let bell = match RevisionBell::open_read_only(db_path) {
        Ok(bell) => bell,
        Err(error) => {
            tracing::warn!(
                action = "state_invalidation.doorbell",
                path = %db_path.display(),
                error = %error,
                "read-only doorbell unavailable; cross-process database changes will only be seen on window focus"
            );
            return;
        }
    };

    let tenant_runtime = runtime.clone();
    let visible_app = app.clone();
    let emit_app = app.clone();
    let pump = RevisionPump::new(
        bell,
        Box::new(move || tenant_runtime.context().tenant.id.clone()),
        Box::new(move || is_main_window_visible(&visible_app)),
        Box::new(move |payload| emit_invalidated(&emit_app, payload)),
    );
    let pump = match pump {
        Ok(pump) => pump,
        Err(error) => {
            tracing::warn!(
                action = "state_invalidation.doorbell",
                error = %error,
                "failed to read the initial data_version; revision channel disabled"
            );
            return;
        }
    };

    tauri::async_runtime::spawn(pump.run(focused));
}

fn is_main_window_visible(app: &AppHandle) -> bool {
    app.get_webview_window("main")
        .and_then(|window| window.is_visible().ok())
        .unwrap_or(false)
}

#[cfg(test)]
#[path = "host_tests.rs"]
mod tests;

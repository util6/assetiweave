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
use crate::state_invalidation::config_channel::PluginsFileChannel;
use crate::state_invalidation::payload::{StateInvalidatedPayload, STATE_INVALIDATED_EVENT};
use crate::state_invalidation::pump::RevisionPump;
use std::path::Path;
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

/// Start both channels of the resident host.
///
/// Never blocks startup: a failure to open the doorbell or the file watch is
/// logged and that channel alone is disabled.
pub(crate) fn spawn(app: AppHandle, runtime: Arc<AppRuntime>, focused: UnboundedReceiver<()>) {
    let home_dir = runtime.config().home_dir.clone();
    let db_path = runtime.db_path().to_path_buf();

    spawn_plugin_config_channel(&app, &home_dir, &runtime);
    spawn_revision_pump(&app, &db_path, runtime, focused);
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

fn spawn_plugin_config_channel(app: &AppHandle, home_dir: &Path, runtime: &Arc<AppRuntime>) {
    let plugins_json = home_dir.join(plugin_manager::PLUGINS_FILE_NAME);
    let tenant_runtime = runtime.clone();
    let emit_app = app.clone();
    let started = PluginsFileChannel::start(
        plugins_json.clone(),
        Box::new(move || tenant_runtime.context().tenant.id.clone()),
        Box::new(move |payload| emit_invalidated(&emit_app, payload)),
    );
    match started {
        Ok(channel) => {
            // The OS watch must outlive this function: dropping it is exactly what
            // stops event delivery. It is a single process-lifetime resource, so it
            // is parked here rather than threaded through `AppState`.
            std::mem::forget(channel);
            tracing::info!(
                action = "state_invalidation.watch",
                path = %plugins_json.display(),
                "watching plugins.json for cross-process enablement changes"
            );
        }
        Err(error) => {
            tracing::warn!(
                action = "state_invalidation.watch",
                path = %plugins_json.display(),
                error = %error,
                "plugins.json watch unavailable; plugin toggles from other processes will not be announced"
            );
        }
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

//! Acceptance coverage for #350 with two independent `AppService` instances over
//! one temporary SQLite file — the shape of the real deployment, where the resident
//! desktop host watches work committed by another process (`aiwc`).
//!
//! The second writer commits revisions exactly the way the sync path does:
//! [`bump_state_revision_sqlx`] inside the business transaction. What is under test
//! here is the *observation* contract, not the write contract (#345 covers that).

use super::{RevisionPump, Trigger};
use crate::backend::application::AppService;
use crate::backend::domain::StateDomain;
use crate::backend::infrastructure::runtime::{AppRuntime, RuntimeRole};
use crate::backend::store::bump_state_revision_sqlx;
use crate::state_invalidation::bell::RevisionBell;
use crate::state_invalidation::payload::StateInvalidatedPayload;
use sqlx::SqlitePool;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tempfile::TempDir;
use tokio::sync::mpsc::{self, UnboundedSender};

struct Harness {
    _directory: TempDir,
    writer: Arc<AppRuntime>,
    resident_tenant: String,
    /// Tenant the window currently shows; flipped to simulate a tenant switch.
    active_tenant: Arc<Mutex<String>>,
    /// Whether the window is currently visible; drives the 2 s tick gate.
    window_visible: Arc<AtomicBool>,
    emitted: Arc<Mutex<Vec<StateInvalidatedPayload>>>,
    /// `None` once the loop has been handed to `tokio::spawn`.
    pump: Option<RevisionPump>,
}

impl Harness {
    async fn new() -> Self {
        let directory = tempfile::tempdir().expect("temp dir");
        let db_path = directory.path().join("app.db");

        // Two bootstraps = two independent pools and request contexts over one file.
        let writer = AppService::bootstrap_runtime(db_path.clone(), RuntimeRole::OneShot)
            .await
            .expect("writer runtime");
        let resident = AppService::bootstrap_runtime(db_path.clone(), RuntimeRole::OneShot)
            .await
            .expect("resident runtime");
        let resident_tenant = resident.context().tenant.id.clone();

        let active_tenant = Arc::new(Mutex::new(resident_tenant.clone()));
        let emitted: Arc<Mutex<Vec<StateInvalidatedPayload>>> = Arc::new(Mutex::new(Vec::new()));

        let bell = RevisionBell::open_read_only(&db_path).expect("doorbell");
        let resolve_tenant = {
            let active_tenant = active_tenant.clone();
            Box::new(move || active_tenant.lock().expect("tenant lock").clone())
        };
        let emit = {
            let emitted = emitted.clone();
            Box::new(move |payload: StateInvalidatedPayload| {
                emitted.lock().expect("emit lock").push(payload);
            })
        };
        let window_visible = Arc::new(AtomicBool::new(true));
        let visibility = window_visible.clone();
        let pump = RevisionPump::new(
            bell,
            resolve_tenant,
            Box::new(move || visibility.load(Ordering::SeqCst)),
            emit,
        )
        .expect("pump baseline");

        Self {
            _directory: directory,
            writer,
            resident_tenant,
            active_tenant,
            window_visible,
            emitted,
            pump: Some(pump),
        }
    }

    fn pump_mut(&mut self) -> &mut RevisionPump {
        self.pump.as_mut().expect("pump still owned by the test")
    }

    /// Hand the pump to its real production loop and return the focus sender.
    fn start_loop(&mut self) -> UnboundedSender<()> {
        let pump = self.pump.take().expect("pump not yet spawned");
        let (focus, receiver) = mpsc::unbounded_channel();
        tokio::spawn(pump.run(receiver));
        focus
    }

    fn set_window_visible(&self, visible: bool) {
        self.window_visible.store(visible, Ordering::SeqCst);
    }

    /// Wait until at least one payload arrived, or fail the test.
    async fn await_report(&self, budget: Duration) -> StateInvalidatedPayload {
        let deadline = tokio::time::Instant::now() + budget;
        loop {
            if let Some(payload) = self.emitted.lock().expect("emit lock").first().cloned() {
                return payload;
            }
            assert!(
                tokio::time::Instant::now() < deadline,
                "no state-invalidated report within {budget:?}"
            );
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    fn writer_pool(&self) -> &SqlitePool {
        self.writer.db().pool()
    }

    fn resident_tenant(&self) -> &str {
        &self.resident_tenant
    }

    async fn bump(&self, tenant_id: &str, domain: StateDomain) {
        let pool = self.writer_pool();
        let mut connection = pool.acquire().await.expect("writer connection");
        let mut transaction = sqlx::Connection::begin(&mut *connection)
            .await
            .expect("transaction");
        bump_state_revision_sqlx(&mut transaction, tenant_id, domain)
            .await
            .expect("bump revision");
        transaction.commit().await.expect("commit");
    }

    /// Adopt the baseline silently, as the host does on startup.
    fn adopt_baseline(&mut self) {
        assert!(self.pump_mut().check(Trigger::Focus).is_none());
    }

    fn emitted_count(&self) -> usize {
        self.emitted.lock().expect("emit lock").len()
    }

    fn drain_emitted(&self) -> Vec<StateInvalidatedPayload> {
        std::mem::take(&mut *self.emitted.lock().expect("emit lock"))
    }

    fn switch_active_tenant(&self, tenant_id: &str) {
        *self.active_tenant.lock().expect("tenant lock") = tenant_id.to_string();
    }

    async fn count_outbox_rows(&self) -> i64 {
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM domain_event_outbox")
            .fetch_one(self.writer_pool())
            .await
            .expect("outbox count")
    }
}

fn domains(payload: &StateInvalidatedPayload) -> Vec<&str> {
    payload.domains.iter().map(String::as_str).collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn conversation_sync_from_another_process_reports_only_conversations() {
    let mut harness = Harness::new().await;
    harness.adopt_baseline();

    harness
        .bump(harness.resident_tenant(), StateDomain::Conversations)
        .await;

    // The 2 s doorbell tick is what the resident loop would run next.
    let payload = harness
        .pump_mut()
        .check(Trigger::Tick)
        .expect("a conversation sync by the other process must be announced");

    assert_eq!(payload.tenant_id, harness.resident_tenant());
    assert_eq!(domains(&payload), vec!["conversations"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_change_committed_right_after_build_is_still_reported() {
    // No `adopt_baseline()` here on purpose: the constructor must adopt the
    // baseline itself, otherwise everything committed between build and the first
    // tick would be swallowed as "initial adoption".
    let mut harness = Harness::new().await;

    harness
        .bump(harness.resident_tenant(), StateDomain::Conversations)
        .await;

    let payload = harness
        .pump_mut()
        .check(Trigger::Tick)
        .expect("a change made just after startup must not be swallowed");
    assert_eq!(domains(&payload), vec!["conversations"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn window_focus_reads_the_revisions_without_waiting_for_the_tick() {
    let mut harness = Harness::new().await;
    harness.adopt_baseline();

    harness
        .bump(harness.resident_tenant(), StateDomain::Conversations)
        .await;

    let payload = harness
        .pump_mut()
        .check(Trigger::Focus)
        .expect("focus must report pending changes immediately");
    assert_eq!(domains(&payload), vec!["conversations"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn task_center_and_event_log_writes_report_nothing() {
    let mut harness = Harness::new().await;
    harness.adopt_baseline();

    // Exactly what internal bookkeeping looks like from another process: rows in
    // runtime tables only, no `state_revisions` row.
    sqlx::query(
        "INSERT INTO agent_execution_bindings \
         (tenant_id, execution_context_key, provider_session_id, agent_id, workspace_path, created_at, updated_at) \
         VALUES (?1, 'ctx-1', 'session-1', 'agent-1', '/tmp/ws', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
    )
    .bind(harness.resident_tenant())
    .execute(harness.writer_pool())
    .await
    .expect("execution binding insert");
    sqlx::query(
        "INSERT INTO domain_event_outbox (event_id, tenant_id, event_type, payload, created_at) \
         VALUES ('event-1', ?1, 'conversation.synced', '{}', '2026-01-01T00:00:00Z')",
    )
    .bind(harness.resident_tenant())
    .execute(harness.writer_pool())
    .await
    .expect("event log insert");

    assert!(
        harness.pump_mut().check(Trigger::Tick).is_none(),
        "an internal write must never produce a state-invalidated storm"
    );
    assert!(
        harness.pump_mut().check(Trigger::Focus).is_none(),
        "focusing after an internal write must stay silent too"
    );
    assert!(harness.drain_emitted().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_same_revision_is_announced_exactly_once() {
    let mut harness = Harness::new().await;
    harness.adopt_baseline();
    harness
        .bump(harness.resident_tenant(), StateDomain::Conversations)
        .await;

    assert!(harness.pump_mut().check(Trigger::Tick).is_some());
    assert!(
        harness.pump_mut().check(Trigger::Tick).is_none(),
        "an unchanged revision must not repeat"
    );
    assert!(
        harness.pump_mut().check(Trigger::Focus).is_none(),
        "refocusing must not repeat the same domain"
    );
    assert_eq!(harness.drain_emitted().len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn several_domains_advance_as_one_aggregated_event() {
    let mut harness = Harness::new().await;
    harness.adopt_baseline();
    let tenant = harness.resident_tenant().to_string();

    harness.bump(&tenant, StateDomain::Adapters).await;
    harness.bump(&tenant, StateDomain::Accounts).await;

    let payload = harness
        .pump_mut()
        .check(Trigger::Tick)
        .expect("aggregated event");
    assert_eq!(domains(&payload), vec!["adapters", "accounts"]);
    assert_eq!(harness.drain_emitted().len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_tenant_switch_rebinds_the_baseline_without_a_spurious_event() {
    let mut harness = Harness::new().await;
    harness.adopt_baseline();

    // Another tenant already has a long revision history. Switching to it must not
    // look like "everything just changed".
    let other_tenant = "tenant-other".to_string();
    harness
        .bump(&other_tenant, StateDomain::Conversations)
        .await;
    harness
        .bump(&other_tenant, StateDomain::Conversations)
        .await;
    harness.bump(&other_tenant, StateDomain::Settings).await;

    harness.switch_active_tenant(&other_tenant);
    assert!(
        harness.pump_mut().check(Trigger::Focus).is_none(),
        "first observation after a tenant switch must adopt the baseline silently"
    );
    assert!(harness.drain_emitted().is_empty());

    // After the rebind only real changes of the new tenant are reported.
    harness
        .bump(&other_tenant, StateDomain::Conversations)
        .await;
    let payload = harness
        .pump_mut()
        .check(Trigger::Tick)
        .expect("real change");
    assert_eq!(payload.tenant_id, other_tenant);
    assert_eq!(domains(&payload), vec!["conversations"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn settings_bumps_are_tracked_for_the_active_tenant_only() {
    let mut harness = Harness::new().await;
    harness.adopt_baseline();

    // Documented limitation: `app_settings` is global, but revisions are per tenant
    // (#345). A settings save recorded against another tenant is invisible here.
    harness.bump("tenant-other", StateDomain::Settings).await;
    assert!(harness.pump_mut().check(Trigger::Tick).is_none());

    harness
        .bump(harness.resident_tenant(), StateDomain::Settings)
        .await;
    let payload = harness
        .pump_mut()
        .check(Trigger::Tick)
        .expect("settings change");
    assert_eq!(domains(&payload), vec!["settings"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_idle_tick_does_no_work_and_emits_nothing() {
    let mut harness = Harness::new().await;
    assert!(harness.pump_mut().check(Trigger::Tick).is_none());
    let generation = harness.pump_mut().data_version();
    assert!(harness.pump_mut().check(Trigger::Tick).is_none());
    assert_eq!(
        harness.pump_mut().data_version(),
        generation,
        "no commit, no generation move"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn reads_only_housekeeping_never_touches_the_database() {
    let mut harness = Harness::new().await;
    harness.adopt_baseline();
    let before = harness.count_outbox_rows().await;

    // Full housekeeping pass on an adopted baseline: reads only.
    assert!(harness.pump_mut().check(Trigger::Focus).is_none());
    assert!(harness.pump_mut().check(Trigger::Tick).is_none());

    assert_eq!(harness.count_outbox_rows().await, before);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_run_loop_reports_on_a_focus_notification() {
    let mut harness = Harness::new().await;
    harness.adopt_baseline();
    let focus = harness.start_loop();

    focus.send(()).expect("focus signal");

    // The loop's own focus path, not a hand-driven check.
    tokio::time::sleep(Duration::from_millis(5)).await;
    assert_eq!(harness.emitted_count(), 0, "no change yet");

    harness
        .bump(harness.resident_tenant(), StateDomain::Conversations)
        .await;
    focus.send(()).expect("focus signal");

    let payload = harness.await_report(Duration::from_secs(2)).await;
    assert_eq!(domains(&payload), vec!["conversations"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_hidden_window_does_not_tick() {
    let mut harness = Harness::new().await;
    harness.adopt_baseline();
    harness.set_window_visible(false);
    let _focus = harness.start_loop();

    harness
        .bump(harness.resident_tenant(), StateDomain::Conversations)
        .await;

    // Longer than one tick: a hidden window must spend nothing while minimised.
    tokio::time::sleep(Duration::from_millis(2_500)).await;
    assert_eq!(harness.emitted_count(), 0);

    // Becoming visible again delivers the pending change on the next tick.
    harness.set_window_visible(true);
    let payload = harness.await_report(Duration::from_secs(4)).await;
    assert_eq!(domains(&payload), vec!["conversations"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn cross_process_adapter_toggle_emits_adapters_invalidation() {
    let mut harness = Harness::new().await;
    harness.adopt_baseline();

    let writer_service = AppService::from_runtime(&harness.writer);
    writer_service
        .set_conversation_adapter_enabled("codex", true)
        .await
        .expect("enable adapter in second service");

    let payload = harness
        .pump_mut()
        .check(Trigger::Tick)
        .expect("tick must announce adapters invalidation after enablement write");
    assert_eq!(payload.tenant_id, harness.resident_tenant());
    assert_eq!(domains(&payload), vec!["adapters"]);
}

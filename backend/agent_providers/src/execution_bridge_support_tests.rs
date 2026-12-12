//! Ordering contract of [`super::teardown_session`].
//!
//! The bridge's teardown order is the only thing standing between a stateless one-shot task and
//! a scratch directory that outlives its child process, so it is asserted directly instead of
//! being inferred from an end-to-end run.

use std::time::Duration;

use agent_contracts::{
    DriverKind, OpenSessionRequest, PermissionMode, ProviderAdapter, ProviderInstanceConfig,
    ProviderInstanceId, ProviderSession, ProviderSessionId, ProviderThreadBinding,
    ProviderThreadId, StorageLayout, ThreadId,
};

use super::{teardown_session, TurnTracker};
use crate::test_support::FakeAdapter;

async fn session_and_binding(
    adapter: FakeAdapter,
) -> (FakeAdapter, Box<dyn ProviderSession>, ProviderThreadBinding) {
    let instance_id = ProviderInstanceId::parse("acp-teardown").expect("instance");
    let session = adapter
        .open_session(OpenSessionRequest {
            thread_id: ThreadId::parse("thread-1").expect("thread"),
            provider_session_id: ProviderSessionId::parse("session-1").expect("session"),
            instance_config: ProviderInstanceConfig::new(
                instance_id.clone(),
                DriverKind::GenericAcp,
            ),
            storage_layout: StorageLayout::AuthOverlay,
            cwd: "/tmp".to_string(),
            extra_roots: Vec::new(),
            permission_mode: PermissionMode::Supervised,
            interaction_mode: Default::default(),
            model_selection: None,
            resume_native_thread_id: None,
            execution_mode: Some(agent_contracts::AgentExecutionMode::OneShot),
        })
        .await
        .expect("session");
    let binding = ProviderThreadBinding {
        provider_thread_id: ProviderThreadId::parse("provider-thread-1").expect("provider thread"),
        driver: DriverKind::GenericAcp,
        instance_id,
        native_thread_id: Some("native-1".to_string()),
        native_storage_root: None,
    };
    (adapter, session, binding)
}

/// An unsettled turn must be cancelled first: `session/delete` races an in-flight prompt.
#[tokio::test]
async fn an_unsettled_turn_is_cancelled_before_the_session_is_deleted() {
    let (adapter, session, binding) =
        session_and_binding(FakeAdapter::new(DriverKind::GenericAcp)).await;
    let tracker = TurnTracker {
        provider_turn_id: None,
        settled: false,
    };

    teardown_session(session.as_ref(), &binding, &tracker, None).await;

    assert_eq!(
        adapter.teardown_order(),
        vec!["cancel", "delete", "close", "wait"]
    );
}

/// A settled turn must not be cancelled again, and the child must still be waited for last.
#[tokio::test]
async fn a_settled_turn_is_not_cancelled_again() {
    let (adapter, session, binding) =
        session_and_binding(FakeAdapter::new(DriverKind::GenericAcp)).await;
    let tracker = TurnTracker {
        provider_turn_id: None,
        settled: true,
    };

    teardown_session(session.as_ref(), &binding, &tracker, None).await;

    assert_eq!(adapter.teardown_order(), vec!["delete", "close", "wait"]);
}

/// A driver that declares no deletion must degrade to a warning, not to a failure of the
/// teardown itself: the connection still closes and the child is still reaped.
#[tokio::test]
async fn an_undeclared_deletion_still_closes_and_reaps() {
    let adapter = FakeAdapter::new(DriverKind::GenericAcp);
    adapter.set_delete_unsupported();
    let (adapter, session, binding) = session_and_binding(adapter).await;
    let tracker = TurnTracker {
        provider_turn_id: None,
        settled: true,
    };

    let cleanup = teardown_session(session.as_ref(), &binding, &tracker, None).await;

    assert_eq!(adapter.teardown_order(), vec!["delete", "close", "wait"]);
    assert_eq!(cleanup.session_deleted, Some(false));
    assert_eq!(cleanup.failure_count, 0);
    assert!(cleanup.process_reaped);
}

/// The wait must be bounded: a wedged child can never hold teardown open forever.
#[tokio::test]
async fn teardown_completes_even_when_the_child_never_exits() {
    let (adapter, session, binding) =
        session_and_binding(FakeAdapter::new(DriverKind::GenericAcp)).await;
    let tracker = TurnTracker {
        provider_turn_id: None,
        settled: true,
    };

    let started = std::time::Instant::now();
    teardown_session(session.as_ref(), &binding, &tracker, None).await;

    assert!(
        started.elapsed() < Duration::from_secs(10),
        "teardown must stay bounded"
    );
    assert_eq!(adapter.teardown_order().last(), Some(&"wait"));
}

/// Every teardown step must be bounded, `close` included: a wedged agent must never hold the
/// scratch directory open, and a `close` timeout must **not** skip the process-exit wait that
/// the caller needs before reclaiming that directory.
#[tokio::test]
async fn a_wedged_close_is_bounded_and_still_waits_for_process_exit() {
    let adapter = FakeAdapter::new(DriverKind::GenericAcp);
    adapter.set_close_wedges();
    let (adapter, session, binding) = session_and_binding(adapter).await;
    let tracker = TurnTracker {
        provider_turn_id: None,
        settled: true,
    };

    let started = std::time::Instant::now();
    let cleanup = tokio::time::timeout(
        Duration::from_secs(20),
        teardown_session(session.as_ref(), &binding, &tracker, None),
    )
    .await
    .expect("a wedged close must not hold teardown open forever");
    let elapsed = started.elapsed();

    assert!(
        elapsed < Duration::from_secs(10),
        "teardown must stay bounded, took {elapsed:?}"
    );
    assert_eq!(
        adapter.teardown_order(),
        vec!["delete", "close", "wait"],
        "the process-exit wait must still run after a close timeout"
    );
    assert_eq!(cleanup.session_closed, Some(false));
    assert!(cleanup.process_reaped);
    assert!(cleanup.failure_count >= 1);
}

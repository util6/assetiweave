use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};

use super::*;

#[tokio::test]
async fn exclusive_duplicate_is_rejected_and_recovers_after_completion() {
    let coordinator = Arc::new(ProviderMaintenanceCoordinator::new());
    let scope = MaintenanceScope::instance("codex-work");
    let gate = Arc::new(tokio::sync::Notify::new());
    let (started_tx, started_rx) = tokio::sync::oneshot::channel();

    let first_coordinator = Arc::clone(&coordinator);
    let first_scope = scope.clone();
    let first_gate = Arc::clone(&gate);
    let first = tokio::spawn(async move {
        first_coordinator
            .try_run_exclusive(&first_scope, || async move {
                let _ = started_tx.send(());
                first_gate.notified().await;
                Ok::<_, ProviderServiceError>(1u8)
            })
            .await
    });

    started_rx.await.expect("first started");
    let second = coordinator
        .try_run_exclusive(&scope, || async { Ok::<_, ProviderServiceError>(2u8) })
        .await;
    assert!(matches!(
        second,
        Err(ProviderServiceError::MaintenanceBusy { .. })
    ));

    gate.notify_one();
    assert_eq!(first.await.expect("join").expect("first result"), 1);
    assert!(!coordinator.is_running(&scope));
    let third = coordinator
        .try_run_exclusive(&scope, || async { Ok::<_, ProviderServiceError>(3u8) })
        .await;
    assert_eq!(third.expect("third"), 3);
}

#[tokio::test]
async fn serialized_operations_queue_on_the_same_scope() {
    let coordinator = Arc::new(ProviderMaintenanceCoordinator::new());
    let scope = MaintenanceScope::runtime("codex");
    let order = Arc::new(Mutex::new(Vec::new()));
    let gate = Arc::new(tokio::sync::Notify::new());
    let (started_tx, started_rx) = tokio::sync::oneshot::channel();

    let first_coordinator = Arc::clone(&coordinator);
    let first_scope = scope.clone();
    let first_order = Arc::clone(&order);
    let first_gate = Arc::clone(&gate);
    let first = tokio::spawn(async move {
        first_coordinator
            .run_serialized(&first_scope, || async move {
                first_order.lock().expect("order").push(1);
                let _ = started_tx.send(());
                first_gate.notified().await;
                first_order.lock().expect("order").push(3);
                Ok::<_, ProviderServiceError>(())
            })
            .await
    });

    started_rx.await.expect("first started");
    let second_coordinator = Arc::clone(&coordinator);
    let second_scope = scope.clone();
    let second_order = Arc::clone(&order);
    let second = tokio::spawn(async move {
        second_coordinator
            .run_serialized(&second_scope, || async move {
                second_order.lock().expect("order").push(2);
                Ok::<_, ProviderServiceError>(())
            })
            .await
    });

    tokio::task::yield_now().await;
    assert_eq!(*order.lock().expect("order"), vec![1]);
    gate.notify_one();
    first.await.expect("first join").expect("first");
    second.await.expect("second join").expect("second");
    assert_eq!(*order.lock().expect("order"), vec![1, 3, 2]);
}

#[tokio::test]
async fn different_scopes_do_not_block_each_other() {
    let coordinator = Arc::new(ProviderMaintenanceCoordinator::new());
    let first_scope = MaintenanceScope::instance("codex-a");
    let second_scope = MaintenanceScope::instance("codex-b");
    let gate = Arc::new(tokio::sync::Notify::new());
    let (started_tx, started_rx) = tokio::sync::oneshot::channel();
    let ran = Arc::new(AtomicBool::new(false));

    let first_coordinator = Arc::clone(&coordinator);
    let first_gate = Arc::clone(&gate);
    let first = tokio::spawn(async move {
        first_coordinator
            .try_run_exclusive(&first_scope, || async move {
                let _ = started_tx.send(());
                first_gate.notified().await;
                Ok::<_, ProviderServiceError>(())
            })
            .await
    });

    started_rx.await.expect("first started");
    let second_ran = Arc::clone(&ran);
    let second = coordinator
        .try_run_exclusive(&second_scope, || async move {
            second_ran.store(true, Ordering::SeqCst);
            Ok::<_, ProviderServiceError>(())
        })
        .await;
    assert!(second.is_ok());
    assert!(ran.load(Ordering::SeqCst));

    gate.notify_one();
    first.await.expect("join").expect("first");
}

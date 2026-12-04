use super::focus_signal;

#[test]
fn a_focus_notification_reaches_the_pump_receiver() {
    let (signal, mut receiver) = focus_signal();

    signal.notify_focus();

    assert_eq!(receiver.try_recv(), Ok(()));
    assert!(receiver.try_recv().is_err());
}

#[test]
fn notifying_after_shutdown_is_not_an_error() {
    let (signal, receiver) = focus_signal();
    drop(receiver);

    // The window callback must never panic during shutdown.
    signal.notify_focus();
}

use std::time::{Duration, Instant};

use agent_contracts::{MessageId, ProviderEvent, ProviderSessionState, ThreadId, TurnId};

use super::TextDeltaMerger;

fn thread() -> ThreadId {
    ThreadId::parse("thread-1").expect("thread")
}

fn turn() -> TurnId {
    TurnId::parse("turn-1").expect("turn")
}

fn message() -> MessageId {
    MessageId::parse("message-1").expect("message")
}

fn delta(text: &str) -> ProviderEvent {
    ProviderEvent::TextDelta {
        thread_id: thread(),
        turn_id: turn(),
        item_id: None,
        message_id: Some(message()),
        delta: text.to_string(),
    }
}

#[test]
fn merges_consecutive_chunks_below_threshold() {
    let mut merger = TextDeltaMerger::new(1024, Duration::from_secs(1));
    assert!(merger.push(delta("Hel")).is_empty());
    assert!(merger.push(delta("lo")).is_empty());
    assert!(merger.push(delta(" world")).is_empty());
    let flushed = merger.flush();
    assert_eq!(flushed.len(), 1);
    match &flushed[0] {
        ProviderEvent::TextDelta { delta, .. } => assert_eq!(delta, "Hello world"),
        other => panic!("unexpected event: {other:?}"),
    }
}

#[test]
fn flushes_when_character_limit_is_reached() {
    let mut merger = TextDeltaMerger::new(5, Duration::from_secs(1));
    assert!(merger.push(delta("abc")).is_empty());
    let flushed = merger.push(delta("def"));
    assert_eq!(flushed.len(), 1);
    match &flushed[0] {
        ProviderEvent::TextDelta { delta, .. } => assert_eq!(delta, "abcdef"),
        other => panic!("unexpected event: {other:?}"),
    }
}

#[test]
fn flushes_before_non_delta_events() {
    let mut merger = TextDeltaMerger::new(1024, Duration::from_secs(1));
    merger.push(delta("partial"));
    let out = merger.push(ProviderEvent::SessionStateChanged {
        session_id: agent_contracts::ProviderSessionId::parse("session-1").expect("session"),
        status: ProviderSessionState::Running,
        capabilities: None,
        error: None,
    });
    assert_eq!(out.len(), 2);
    assert!(matches!(out[0], ProviderEvent::TextDelta { .. }));
    assert!(matches!(out[1], ProviderEvent::SessionStateChanged { .. }));
}

#[test]
fn flushes_after_idle_tick() {
    let mut merger = TextDeltaMerger::new(1024, Duration::from_millis(30));
    let start = Instant::now();
    merger.push_at(delta("slow"), start);
    assert!(merger.tick(start + Duration::from_millis(10)).is_empty());
    let flushed = merger.tick(start + Duration::from_millis(31));
    assert_eq!(flushed.len(), 1);
}

#[test]
fn does_not_merge_across_messages() {
    let mut merger = TextDeltaMerger::new(1024, Duration::from_secs(1));
    merger.push(delta("one"));
    let out = merger.push(ProviderEvent::TextDelta {
        thread_id: thread(),
        turn_id: turn(),
        item_id: None,
        message_id: Some(MessageId::parse("message-2").expect("message")),
        delta: "two".to_string(),
    });
    assert_eq!(out.len(), 1);
    match &out[0] {
        ProviderEvent::TextDelta { delta, .. } => assert_eq!(delta, "one"),
        other => panic!("unexpected event: {other:?}"),
    }
    let flushed = merger.flush();
    assert_eq!(flushed.len(), 1);
    match &flushed[0] {
        ProviderEvent::TextDelta { delta, .. } => assert_eq!(delta, "two"),
        other => panic!("unexpected event: {other:?}"),
    }
}

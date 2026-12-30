//! High-frequency text delta coalescing.
//!
//! ACP agents emit message text in very small chunks (often a token at a time). Forwarding
//! each chunk as an individual [`ProviderEvent`] causes excessive projection and render work
//! downstream, so the runtime merges consecutive chunks per message. A pending buffer is flushed
//! on a size threshold, on an idle tick, or as soon as a non-delta event arrives.

use std::time::{Duration, Instant};

use agent_contracts::{ItemId, MessageId, ProviderEvent, ThreadId, TurnId};

struct PendingText {
    thread_id: ThreadId,
    turn_id: TurnId,
    item_id: Option<ItemId>,
    message_id: Option<MessageId>,
    text: String,
    first_at: Instant,
}

/// Coalesces consecutive [`ProviderEvent::TextDelta`] frames for the same message.
pub struct TextDeltaMerger {
    pending: Option<PendingText>,
    max_chars: usize,
    max_delay: Duration,
}

impl TextDeltaMerger {
    /// Creates a merger that flushes after `max_chars` characters or `max_delay` of idleness.
    pub fn new(max_chars: usize, max_delay: Duration) -> Self {
        Self {
            pending: None,
            max_chars: max_chars.max(1),
            max_delay,
        }
    }

    /// Feeds an event using the current monotonic clock.
    pub fn push(&mut self, event: ProviderEvent) -> Vec<ProviderEvent> {
        self.push_at(event, Instant::now())
    }

    /// Feeds an event at the supplied instant (used by deterministic tests).
    pub fn push_at(&mut self, event: ProviderEvent, now: Instant) -> Vec<ProviderEvent> {
        match event {
            ProviderEvent::TextDelta {
                thread_id,
                turn_id,
                item_id,
                message_id,
                delta,
            } => {
                let mut out = self.flush_if_expired(now);
                let same_message = self.pending.as_ref().is_some_and(|pending| {
                    pending.thread_id == thread_id
                        && pending.turn_id == turn_id
                        && pending.item_id == item_id
                        && pending.message_id == message_id
                });
                if !same_message {
                    out.extend(self.flush());
                    self.pending = Some(PendingText {
                        thread_id,
                        turn_id,
                        item_id,
                        message_id,
                        text: String::new(),
                        first_at: now,
                    });
                }
                let pending = self.pending.as_mut().expect("pending text initialized");
                pending.text.push_str(&delta);
                if pending.text.chars().count() >= self.max_chars {
                    out.extend(self.flush());
                }
                out
            }
            other => {
                let mut out = self.flush();
                out.push(other);
                out
            }
        }
    }

    /// Flushes the pending buffer when it has exceeded its maximum delay.
    pub fn tick(&mut self, now: Instant) -> Vec<ProviderEvent> {
        self.flush_if_expired(now)
    }

    /// Flushes any buffered text immediately.
    pub fn flush(&mut self) -> Vec<ProviderEvent> {
        let Some(pending) = self.pending.take() else {
            return Vec::new();
        };
        if pending.text.is_empty() {
            return Vec::new();
        }
        vec![ProviderEvent::TextDelta {
            thread_id: pending.thread_id,
            turn_id: pending.turn_id,
            item_id: pending.item_id,
            message_id: pending.message_id,
            delta: pending.text,
        }]
    }

    fn flush_if_expired(&mut self, now: Instant) -> Vec<ProviderEvent> {
        let expired = self.pending.as_ref().is_some_and(|pending| {
            now.saturating_duration_since(pending.first_at) >= self.max_delay
        });
        if expired {
            self.flush()
        } else {
            Vec::new()
        }
    }
}

#[cfg(test)]
#[path = "stream_merger_tests.rs"]
mod tests;

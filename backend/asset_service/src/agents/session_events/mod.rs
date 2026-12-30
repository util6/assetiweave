mod materialize;
mod projection;
mod truncation;
mod types;

pub(crate) use projection::SessionEventProjection;
pub(crate) use types::{
    SessionEvent, SessionEventDelivery, SessionEventIdentity, SessionEventKind,
    SessionItemIdentity, SessionItemKind, SessionItemSnapshot, SessionItemState,
    SessionProcessingState, SessionSnapshot, SessionTaskStatus, SessionToolState, TruncationInfo,
};
#[cfg(test)]
pub(crate) use types::{SessionEventApplyResult, SessionEventProjectionLimits};

#[cfg(test)]
#[path = "session_events_tests.rs"]
mod tests;

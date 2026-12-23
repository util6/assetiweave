pub mod conversation_last_sync;
pub mod conversation_records;
pub mod conversation_storage;
pub mod conversation_streams;
pub mod conversation_sync_contract;
pub(crate) mod conversation_sync_outcome;
pub mod conversation_sync_pipeline;
pub mod conversation_sync_support;
pub mod managed_stream_port;
pub mod params;
pub(crate) mod prelude;
pub mod runtime;
#[allow(clippy::module_inception)]
pub mod service;

#[allow(unused_imports)]
pub use crate::adapters::runner::{
    ConversationAdapterRuntimeStatus, ConversationCommandProjection,
    ConversationCommandProjectionParams, ExternalAdapterRegisterParams, ExternalAdapterRunResult,
    ExternalAdapterScaffoldParams, ExternalAdapterScaffoldResult, ExternalAdapterTryRunParams,
    ExternalAdapterValidateParams, ExternalAdapterValidationResult,
};
#[allow(unused_imports)]
pub use conversation_records::{resolve_time_window_bounds, resolve_unified_time};
#[allow(unused_imports)]
pub use runtime::ConversationsRuntime;
#[allow(unused_imports)]
pub use service::ConversationsService;

#[cfg(test)]
#[path = "conversation_state_revision_tests.rs"]
mod state_revision_tests;

#[cfg(test)]
#[path = "service_tests.rs"]
mod service_tests;

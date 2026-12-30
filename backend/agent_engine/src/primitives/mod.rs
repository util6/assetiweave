//! Provider-independent runtime primitives.

pub mod adapter;
pub mod config_options;
pub mod cwd;
pub mod errors;
pub mod health;
pub mod settlement;
pub mod stream_merger;

pub use adapter::AdapterRuntime;
pub use cwd::canonicalize_workspace;
pub use errors::classify_failure;
pub use health::{declared_probe_state, passive_status};
pub use settlement::TurnSettlement;
pub use stream_merger::TextDeltaMerger;

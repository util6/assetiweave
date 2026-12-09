//! Provider-independent runtime primitives.

pub mod adapter;
pub mod config_options;
pub mod cwd;
pub mod errors;
pub mod health;
pub mod settlement;
pub mod stream_merger;

pub use adapter::AdapterRuntime;
pub use config_options::{
    clean_selection, filter_option_selections, merge_config_options, option_id,
    resolve_model_choice, CleanedSelection,
};
pub use cwd::{canonicalize_workspace, canonicalize_workspace_str};
pub use errors::{classify_failure, classify_process_exit};
pub use health::{declared_probe_state, mode_allows_process_spawn, passive_status};
pub use settlement::TurnSettlement;
pub use stream_merger::TextDeltaMerger;

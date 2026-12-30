//! Ephemeral `aiwc` policy token registry and zero-Shell in-process proxy (ADR-0031 T08).

mod in_process_router;
mod registry;

pub use in_process_router::{
    execute_in_process_cli, InProcessCliResult, IN_PROCESS_DEFAULT_MAX_OUTPUT_BYTES,
};
pub use registry::CliPolicyRegistry;

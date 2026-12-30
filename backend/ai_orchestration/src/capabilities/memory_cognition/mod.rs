//! Bounded-agentic `memory.cognition` capability built on dual-channel exploration (ADR-0031 T09 / M1).

mod batch_exec;
mod capability;
mod commit;
mod prepare;
mod presync;
mod prompt_builder;
mod types;
mod verify;

pub use capability::MemoryCognitionCapability;
pub use presync::{run_memory_presync, MemoryPresyncOutcome};
pub use types::{
    MemoryCognitionBatchPreview, MemoryCognitionInput, MemoryCognitionOutput,
    MEMORY_COGNITION_CAPABILITY_ID, MEMORY_COGNITION_GUIDANCE_VERSION,
};

#[cfg(test)]
#[path = "memory_cognition_tests.rs"]
mod tests;

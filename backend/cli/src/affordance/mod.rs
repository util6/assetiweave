pub mod conversation;
pub mod memory;
pub mod parser;
pub mod provider;
mod registry;
pub mod skill;

pub use parser::{AffordanceRegistry, CommandAffordance};
pub use registry::domain_registry;

#[cfg(test)]
#[path = "affordance_tests.rs"]
mod tests;

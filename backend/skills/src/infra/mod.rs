pub mod scanner;
pub mod target_catalog;

pub use asset_core::infrastructure::*;
#[allow(ambiguous_glob_reexports)]
#[allow(unused_imports)]
pub use scanner::*;
#[allow(ambiguous_glob_reexports)]
#[allow(unused_imports)]
pub use target_catalog::*;

#[cfg(test)]
#[path = "skill_paths_tests.rs"]
mod skill_paths_tests;

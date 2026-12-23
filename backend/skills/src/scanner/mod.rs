mod asset_builder;
mod classifier;
mod detector;
mod dispatcher;
mod glob;
mod mixed;
mod skill;
pub mod skill_paths;

#[cfg(test)]
#[path = "scanner_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "skill_paths_tests.rs"]
mod skill_paths_tests;

pub use asset_builder::refresh_recorded_asset;
pub use dispatcher::{scan_skill_source, scan_source};

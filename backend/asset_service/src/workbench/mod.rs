//! Workbench navigation model and its four navigation tables.

mod navigation;
mod sql;

pub(crate) mod menu_repo;

mod defaults;
pub use defaults::default_navigation_model;

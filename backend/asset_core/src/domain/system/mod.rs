pub mod database_space;
pub mod error;
pub mod events;
pub mod navigation;
pub mod ports;
pub mod project_path;
pub mod state_revisions;

pub use database_space::*;
pub use error::*;
pub use events::*;
pub use navigation::*;
pub use ports::*;
pub use project_path::*;
pub use state_revisions::*;

// Transitional compatibility re-exports: shortcut read models now live under
// the mounting domain because they project `skill_mount_targets`.
pub use crate::backend::domain::mounting::shortcuts::{
    AppShortcut, AppShortcutIconPath, AppShortcutIconSvg,
};

//! First-class OpenCode ACP driver.
//!
//! OpenCode speaks plain ACP, so the protocol implementation is the generic ACP driver's. This
//! module owns the directory split: `XDG_CONFIG_HOME` stays on the host's native config root
//! (every mounted Skill and global setting stays shared) while `XDG_DATA_HOME` points at a
//! managed per-instance directory, so two OAuth identities never collide inside one SQLite
//! store. `HOME` is never rewritten.

mod driver;
pub mod home;

pub use driver::OpenCodeDriver;

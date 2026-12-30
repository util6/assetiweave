//! First-class CodeBuddy ACP driver.
//!
//! CodeBuddy speaks plain ACP, so the protocol implementation is the generic ACP driver's. What
//! this module owns is everything vendor-specific: the per-instance in-memory token, the
//! region-aware endpoint switch, the legacy token-descriptor strip list and the thin
//! `CODEBUDDY_CONFIG_DIR` overlay that keeps the machine's default sign-in untouched.

mod driver;
pub mod env;
pub mod ephemeral_sandbox;
pub mod home;

pub use driver::CodeBuddyDriver;

pub mod accounts;
pub mod agents;
pub mod catalog;
pub mod conversations;
pub mod icons;
pub mod memory;
pub mod mounting;
pub mod system;
pub mod tenant;

pub use accounts::*;
#[allow(ambiguous_glob_reexports)] // 同名项由多个 glob 同时导出，消费方走显式路径
pub use agents::*;
#[allow(ambiguous_glob_reexports)] // 同名项由多个 glob 同时导出，消费方走显式路径
pub use catalog::*;
#[allow(ambiguous_glob_reexports)] // 同名项由多个 glob 同时导出，消费方走显式路径
pub use conversations::*;
pub use icons::*;
pub use memory::*;
pub use mounting::*;
pub use system::*;
pub use tenant::*;

#[cfg(test)]
#[path = "domain_tests.rs"]
mod tests;

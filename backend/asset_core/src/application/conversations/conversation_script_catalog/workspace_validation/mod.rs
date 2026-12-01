//! 对话适配器工作区严格预检（#322）。
//!
//! 升级流水线从「先覆盖再校验」改为「先全检、临时区冒烟、再原子覆盖」，并把
//! 「忘升版本号」「版本倒退」「清单不一致」从静默放过变成编译检查式阻断。
//!
//! 五道门禁的落点：
//! 1. 目录与必需文件 + 2. 清单交叉一致性 → [`checks::validate_adapter_workspace`]
//! 3. 版本向上迭代判定矩阵 → [`version::decide_adapter_upgrade`] 与
//!    [`version::require_new_adapter_confirmation`]
//! 4. 零污染预检与临时区冒烟 → [`staging::WorkspaceStage`]
//!    （`workspace_promotion` 在系统临时目录里完成校验与 `probe`）
//! 5. 阶段 B 原子覆盖 → `workspace_promotion` 复用
//!    [`super::developer_sync::replace_directory`] 的中转替换与回滚
//!
//! 文件树 Diff 由 [`diff`] 提供，与整包 SHA-256 共用同一份清单收集器。

pub mod checks;
pub mod confirmation;
pub mod diff;
pub mod entry;
pub mod error;
pub mod staging;
pub mod version;

pub use checks::*;
pub use confirmation::*;
pub use diff::*;
pub use entry::*;
pub use error::*;
pub use staging::*;
pub use version::*;

#[cfg(test)]
#[path = "workspace_validation_tests.rs"]
mod tests;

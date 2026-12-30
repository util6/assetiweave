pub mod account;
pub mod account_agent;
mod client;
pub mod conversation;
pub mod conversation_presync;
pub mod memory;
pub mod provider;
pub mod provider_plan;
pub mod resolve;
pub mod self_update;
pub mod skill;
pub mod skill_actions;
pub mod skill_backup_delete;
pub mod skill_group;
mod skill_group_support;
pub mod skill_mounts;
pub mod skill_ops;
pub mod skill_switch;
pub mod source;
pub mod system;

pub use client::CliService;
/// 会话搜索的 CLI 入参（定义在 [`conversation`] 子模块，这里保留原路径的再导出）。
pub use conversation::ConversationSearchCliRequest;

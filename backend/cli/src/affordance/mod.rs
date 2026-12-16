pub mod conversation;
pub mod memory;
pub mod parser;
pub mod provider;
pub mod skill;

pub use parser::{AffordanceRegistry, CommandAffordance};

/// 按域取该域内嵌 Markdown 解析出的 Affordance 注册表。
///
/// 键空间是「域内短命令路径」（如 `adapter upgrade`），与 `--help-all`
/// 自省引擎去掉首段域名后的命令路径一一对应。
pub fn domain_registry(domain: &str) -> Option<&'static AffordanceRegistry> {
    match domain {
        "conversation" => Some(conversation::registry()),
        "memory" => Some(memory::registry()),
        "provider" => Some(provider::registry()),
        "skill" => Some(skill::registry()),
        _ => None,
    }
}

#[cfg(test)]
#[path = "affordance_tests.rs"]
mod tests;

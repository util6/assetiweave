//! `provider` 域的 Affordance 注册表（#381）。
//!
//! 与 `conversation` 域同构：内嵌 Markdown 在编译期解析成 [`AffordanceRegistry`]，
//! clap 的 `after_long_help` 与 `--help-all` 自省引擎共用同一份文本，避免两处漂移。

use super::parser::AffordanceRegistry;
use std::collections::HashMap;
use std::sync::LazyLock;

const PROVIDER_MARKDOWN: &str = include_str!("../../../../builtin-assets/affordance/provider.md");

static PROVIDER_REGISTRY: LazyLock<AffordanceRegistry> =
    LazyLock::new(|| AffordanceRegistry::parse(PROVIDER_MARKDOWN));

static HELP_CACHE: LazyLock<HashMap<String, String>> = LazyLock::new(|| {
    let mut map = HashMap::new();
    for (name, affordance) in PROVIDER_REGISTRY.all_commands() {
        map.insert(name.clone(), affordance.render_after_long_help());
    }
    map
});

/// Returns the formatted after_long_help text for a provider command or subcommand.
pub fn help(command: &str) -> &'static str {
    let key = command.trim().to_lowercase();
    if let Some(rendered) = HELP_CACHE.get(&key) {
        rendered.as_str()
    } else {
        let space_key = key.replace('.', " ");
        if let Some(rendered) = HELP_CACHE.get(&space_key) {
            rendered.as_str()
        } else {
            ""
        }
    }
}

/// Returns the provider affordance registry for programmatic inspection.
pub fn registry() -> &'static AffordanceRegistry {
    &PROVIDER_REGISTRY
}

#[cfg(test)]
#[path = "provider_tests.rs"]
mod tests;

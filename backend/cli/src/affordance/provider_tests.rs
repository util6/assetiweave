//! `provider` 域 Affordance 注册表与命令树的同构校验（#381）。
//!
//! 目标：clap 里新增 provider 子命令却忘了写 Affordance 时，这里立刻变红。

use super::{help, registry};
use crate::args::CliArgs;
use clap::CommandFactory;

#[test]
fn root_affordance_is_rendered() {
    let rendered = help("provider");
    assert!(rendered.contains("Use this when"), "{rendered}");
    assert!(rendered.contains("aiwc provider list"), "{rendered}");
}

#[test]
fn every_provider_subcommand_has_affordance() {
    let root = CliArgs::command();
    let provider = root
        .get_subcommands()
        .find(|command| command.get_name() == "provider")
        .expect("provider command exists");

    for sub in provider.get_subcommands() {
        let name = sub.get_name().to_string();
        let rendered = help(&name);
        assert!(
            !rendered.is_empty(),
            "`aiwc provider {name}` is missing an affordance entry"
        );
        assert!(
            rendered.contains("Use this when"),
            "`aiwc provider {name}` affordance must explain when to use it"
        );
    }
}

#[test]
fn market_subcommands_and_nested_paths_resolve() {
    for key in ["market", "market list", "market inspect", "market refresh"] {
        assert!(
            help(key).contains("Examples"),
            "`provider {key}` must list examples"
        );
    }
}

#[test]
fn unknown_command_renders_empty() {
    assert!(help("does-not-exist").is_empty());
}

#[test]
fn registry_exposes_the_same_keys_as_the_cache() {
    for (name, affordance) in registry().all_commands() {
        assert!(
            help(name).contains(&affordance.name),
            "cached help for `{name}` must be non-empty"
        );
    }
}

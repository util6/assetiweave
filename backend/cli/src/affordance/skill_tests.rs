//! `skill` 域 Affordance 注册表与命令树的同构校验（#467）。
//!
//! 目标：clap 里新增 skill 子命令却忘了写 Affordance 时，这里立刻变红。

use super::{help, registry};
use crate::args::CliArgs;
use clap::{Command, CommandFactory};

fn find<'a>(root: &'a Command, path: &[&str]) -> &'a Command {
    let mut current = root;
    for segment in path {
        current = current
            .get_subcommands()
            .find(|sub| sub.get_name() == *segment)
            .unwrap_or_else(|| panic!("missing subcommand `{segment}`"));
    }
    current
}

#[test]
fn root_affordance_is_rendered() {
    let rendered = help("skill");
    assert!(rendered.contains("Use this when"), "{rendered}");
    assert!(rendered.contains("aiwc skill list"), "{rendered}");
    assert!(rendered.contains("Output:"), "{rendered}");
    assert!(rendered.contains("Risk:"), "{rendered}");
}

#[test]
fn every_skill_node_has_affordance() {
    let root = CliArgs::command();
    let skill = find(&root, &["skill"]);

    // 域内全部节点（容器 + 叶子）都必须有专属 Affordance 条目。
    let mut checked = 0;
    for sub in skill
        .get_subcommands()
        .filter(|sub| sub.get_name() != "help")
    {
        check_node(sub, "", &mut checked);
    }
    assert!(
        checked >= 24,
        "expected every skill node to be checked, got {checked}"
    );
}

fn check_node(command: &Command, prefix: &str, checked: &mut usize) {
    let name = command.get_name();
    let key = if prefix.is_empty() {
        name.to_string()
    } else {
        format!("{prefix} {name}")
    };
    let rendered = help(&key);
    assert!(
        !rendered.is_empty(),
        "`aiwc skill {key}` is missing an affordance entry"
    );
    assert!(
        rendered.contains("Use this when"),
        "`aiwc skill {key}` affordance must explain when to use it"
    );
    assert!(
        rendered.contains("Avoid when"),
        "`aiwc skill {key}` affordance must explain when to avoid it"
    );
    assert!(
        rendered.contains("Examples"),
        "`aiwc skill {key}` affordance must list examples"
    );
    assert!(
        rendered.contains("Related skills"),
        "`aiwc skill {key}` affordance must list related skills"
    );
    assert!(
        rendered.contains("Risk:"),
        "`aiwc skill {key}` affordance must document risk"
    );
    assert!(
        rendered.contains("Output:"),
        "`aiwc skill {key}` affordance must document output notes"
    );
    *checked += 1;

    for sub in command.get_subcommands() {
        if sub.get_name() == "help" {
            continue;
        }
        check_node(sub, &key, checked);
    }
}

#[test]
fn nested_paths_resolve_for_routing_and_risk() {
    for key in [
        "list",
        "mounts",
        "mount",
        "unmount",
        "backup",
        "delete",
        "group",
        "group switch",
        "group delete",
        "group member",
        "group member list",
        "group member add",
        "group member remove",
        "group member set",
        "builtin",
        "builtin list",
        "builtin read",
        "read",
        "import",
        "search",
        "acquire",
        "remote",
        "remote list",
        "remote check",
        "reconcile",
        "doctor",
        "rehydrate",
    ] {
        let rendered = help(key);
        assert!(
            rendered.contains("Examples"),
            "`skill {key}` must list examples"
        );
        assert!(
            rendered.contains("Risk:"),
            "`skill {key}` must document risk"
        );
    }
}

#[test]
fn dot_separator_alias_resolves_like_space() {
    assert_eq!(help("group.member.add"), help("group member add"));
    assert_eq!(help("GROUP SWITCH"), help("group switch"));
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

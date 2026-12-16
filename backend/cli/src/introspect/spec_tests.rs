//! 语法事实层的守卫测试：命令树遍历、别名、参数分栏与派生风险画像。

use clap::{Command, CommandFactory};

use super::spec::{collect, CommandSpec};
use crate::affordance;
use crate::args::CliArgs;

fn root_command() -> Command {
    CliArgs::command()
}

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

fn collect_domain(domain: &str) -> CommandSpec {
    let root = root_command();
    let registry = affordance::domain_registry(domain);
    let command = find(&root, &[domain]);
    collect(command, &[domain.to_string()], registry, None)
}

#[test]
fn test_collect_subtree_paths_aliases_and_flags() {
    let domain = collect_domain("conversation");
    assert_eq!(domain.path, "conversation");
    assert!(domain.aliases.contains(&"c".to_string()));
    assert!(domain.aliases.contains(&"conv".to_string()));

    let paths = domain
        .flatten()
        .iter()
        .map(|node| node.path.clone())
        .collect::<Vec<_>>();
    for expected in [
        "conversation adapter",
        "conversation adapter upgrade",
        "conversation adapter unregister",
        "conversation data candidates",
        "conversation card get",
    ] {
        assert!(
            paths.contains(&expected.to_string()),
            "missing path `{expected}` in collected tree: {paths:?}"
        );
    }

    let upgrade = domain
        .flatten()
        .into_iter()
        .find(|node| node.path == "conversation adapter upgrade")
        .expect("adapter upgrade node");
    assert!(upgrade.aliases.contains(&"up".to_string()));
    assert_eq!(upgrade.positionals.len(), 1);
    assert_eq!(upgrade.positionals[0].id, "package_dir");
    assert_eq!(upgrade.positionals[0].label(), "[PACKAGE_DIR]");
    assert!(!upgrade.positionals[0].required);

    let developer = upgrade
        .options
        .iter()
        .find(|arg| arg.long.as_deref() == Some("--developer"))
        .expect("--developer option");
    assert_eq!(developer.short.as_deref(), Some("-d"));
    assert!(!developer.help.as_deref().unwrap_or_default().is_empty());
}

#[test]
fn test_collect_derives_risk_profile() {
    let domain = collect_domain("conversation");
    let by_path = |path: &str| {
        domain
            .flatten()
            .into_iter()
            .find(|node| node.path == path)
            .unwrap_or_else(|| panic!("missing {path}"))
    };

    let upgrade = by_path("conversation adapter upgrade");
    assert!(upgrade.risk.supports_dry_run);
    // #325：`upgrade` 收口了首次导入新适配器的路径，因此新增 `--yes`，
    // 风险画像随之从「无需确认」变为「需要确认」。
    assert!(upgrade.risk.requires_confirmation);
    assert!(upgrade.risk.mutates_state);

    let unregister = by_path("conversation adapter unregister");
    assert!(unregister.risk.requires_confirmation);
    assert!(unregister.risk.mutates_state);

    let candidates = by_path("conversation data candidates");
    assert!(!candidates.risk.supports_dry_run);
    assert!(!candidates.risk.requires_confirmation);
    assert!(!candidates.risk.mutates_state);

    // #422：`list` 默认先做一次轻量增量同步（写本地 SQLite 状态），因此不再是纯只读。
    let list = by_path("conversation list");
    assert!(list.risk.mutates_state);

    // 其余会话检索/下钻命令保持纯读，不得被 `list` 的特判波及。
    for path in [
        "conversation search",
        "conversation outline",
        "conversation card",
        "conversation card get",
        "conversation data candidates",
        "conversation data audit",
    ] {
        assert!(
            !by_path(path).risk.mutates_state,
            "`{path}` 必须保持只读（mutates_state=false）"
        );
    }
}

#[test]
fn test_other_domain_lists_stay_read_only() {
    // #422 只翻转 `conversation list` 的完整路径，其他域的 `list` 仍是纯只读。
    for domain in ["account", "source", "skill", "profile"] {
        let subtree = collect_domain(domain);
        let list = subtree
            .flatten()
            .into_iter()
            .find(|node| node.path == format!("{domain} list"))
            .unwrap_or_else(|| panic!("missing `{domain} list`"));
        assert!(
            !list.risk.mutates_state,
            "`{domain} list` 必须保持只读（mutates_state=false）"
        );
    }
}

#[test]
fn test_skill_domain_risk_profiles() {
    let domain = collect_domain("skill");
    let by_path = |path: &str| {
        domain
            .flatten()
            .into_iter()
            .find(|node| node.path == path)
            .unwrap_or_else(|| panic!("missing {path}"))
    };

    // 写叶子：mutates_state 必须为 true。
    for path in [
        "skill mount",
        "skill unmount",
        "skill mounts",
        "skill backup",
        "skill delete",
        "skill import",
        "skill acquire",
        "skill group create",
        "skill group update",
        "skill group delete",
        "skill group mount",
        "skill group unmount",
        "skill group switch",
        "skill group member add",
        "skill group member remove",
        "skill group member set",
    ] {
        assert!(
            by_path(path).risk.mutates_state,
            "`{path}` 必须标记为 mutates_state=true"
        );
    }

    // 纯读叶子：不得被新增写动词或 `skill mounts` 路径特判波及。
    for path in [
        "skill list",
        "skill builtin list",
        "skill builtin read",
        "skill read",
        "skill search",
        "skill remote list",
        "skill remote check",
        "skill group list",
        "skill group show",
        "skill group member list",
    ] {
        assert!(
            !by_path(path).risk.mutates_state,
            "`{path}` 必须保持只读（mutates_state=false）"
        );
    }

    // 支持 dry-run 的叶子。
    for path in [
        "skill mount",
        "skill unmount",
        "skill delete",
        "skill import",
        "skill acquire",
        "skill group delete",
        "skill group mount",
        "skill group unmount",
        "skill group switch",
    ] {
        assert!(
            by_path(path).risk.supports_dry_run,
            "`{path}` 必须声明 supports_dry_run=true"
        );
    }
    for path in [
        "skill list",
        "skill mounts",
        "skill backup",
        "skill group create",
        "skill group member add",
        "skill group member set",
        "skill group member list",
    ] {
        assert!(
            !by_path(path).risk.supports_dry_run,
            "`{path}` 不得被误判为 supports_dry_run=true"
        );
    }

    // 带 --yes 的叶子。
    for path in [
        "skill unmount",
        "skill delete",
        "skill acquire",
        "skill group delete",
        "skill group unmount",
        "skill group switch",
    ] {
        assert!(
            by_path(path).risk.requires_confirmation,
            "`{path}` 必须声明 requires_confirmation=true"
        );
    }
    for path in [
        "skill mount",
        "skill mounts",
        "skill backup",
        "skill group mount",
        "skill group create",
        "skill group member add",
        "skill group member list",
    ] {
        assert!(
            !by_path(path).risk.requires_confirmation,
            "`{path}` 不得被误判为 requires_confirmation=true"
        );
    }

    // `skill mounts` 仅因 `--refresh` 归类为写叶子（与 `account quota` 同先例）。
    let mounts = by_path("skill mounts");
    assert!(mounts.options.iter().any(|arg| arg.id == "refresh"));
    assert!(!mounts.risk.supports_dry_run);
    assert!(!mounts.risk.requires_confirmation);
}

#[test]
fn test_collect_classifies_hidden_and_conflicting_args() {
    // 可见参数 + 互斥关系：`memory recent get` 的 `--all` 与共享 `--time` 互斥。
    let domain = collect_domain("memory");
    let recent_get = domain
        .flatten()
        .into_iter()
        .find(|node| node.path == "memory recent get")
        .expect("memory recent get node");

    // 统一时间契约后，`--window` / `--since` / `--until` / 隐藏 `--date` 均已移除。
    for removed in ["window", "since", "until", "date"] {
        assert!(
            !recent_get.options.iter().any(|arg| arg.id == removed),
            "`--{removed}` 必须已从 memory recent get 移除"
        );
        assert!(
            !recent_get
                .hidden_options
                .iter()
                .any(|arg| arg.id == removed),
            "`--{removed}` 不得残留在隐藏分栏"
        );
    }
    assert!(
        recent_get.options.iter().any(|arg| arg.id == "time"),
        "共享 `--time` 必须出现在可见选项"
    );

    let all = recent_get
        .options
        .iter()
        .find(|arg| arg.long.as_deref() == Some("--all"))
        .expect("--all option");
    assert!(all.conflicts_with.contains(&"--time".to_string()));

    // JSON 扩展层：`conversation list` 的 `--offset` 必须隐藏且归入 json_only 分栏。
    let conversation = collect_domain("conversation");
    let list = conversation
        .flatten()
        .into_iter()
        .find(|node| node.path == "conversation list")
        .expect("conversation list node");
    assert!(
        list.json_only_options
            .iter()
            .any(|arg| arg.id == "offset" && arg.hidden),
        "`--offset` must land in the json-only bucket and stay hidden"
    );
    assert!(
        !list.options.iter().any(|arg| arg.id == "offset"),
        "hidden `--offset` must not leak into visible options"
    );
}

#[test]
fn test_collect_reads_defaults_possible_values_and_multiple() {
    let root = root_command();
    let root_spec = collect(&root, &[], None, Some(1));
    let format = root_spec
        .options
        .iter()
        .find(|arg| arg.long.as_deref() == Some("--format"))
        .expect("global --format option");
    assert_eq!(
        format.possible_values,
        vec!["table".to_string(), "json".to_string()]
    );
    assert_eq!(format.defaults, vec!["table".to_string()]);
    assert!(!format.multiple);

    let memory = collect_domain("memory");
    let by_path = |path: &str| {
        memory
            .flatten()
            .into_iter()
            .find(|node| node.path == path)
            .unwrap_or_else(|| panic!("missing {path}"))
    };

    let commit = by_path("memory commit");
    let status = commit
        .options
        .iter()
        .find(|arg| arg.long.as_deref() == Some("--status"))
        .expect("--status option");
    assert_eq!(status.defaults, vec!["completed".to_string()]);

    let unexplored = commit
        .options
        .iter()
        .find(|arg| arg.long.as_deref() == Some("--unexplored"))
        .expect("--unexplored option");
    assert!(unexplored.multiple, "Vec<String> option must be multiple");

    // 布尔默认值 `false` 不进入事实层，避免噪声。
    let state_get = by_path("memory state get");
    let raw = state_get
        .options
        .iter()
        .find(|arg| arg.long.as_deref() == Some("--raw"))
        .expect("--raw option");
    assert!(raw.defaults.is_empty());
}

#[test]
fn test_json_only_registry_drives_bucket_classification() {
    let root = root_command();
    let list = find(&root, &["conversation", "list"]);
    let spec = collect(
        list,
        &["conversation".to_string(), "list".to_string()],
        None,
        None,
    );

    let json_only_ids = spec
        .json_only_options
        .iter()
        .map(|arg| arg.id.as_str())
        .collect::<Vec<_>>();
    for expected in [
        "offset",
        "unprocessed",
        "parent",
        "adapter",
        "current_project",
    ] {
        assert!(
            json_only_ids.contains(&expected),
            "`{expected}` 必须落入 JSON 扩展分栏，实际：{json_only_ids:?}"
        );
    }
    assert!(spec.json_only_options.iter().all(|arg| arg.json_only));
    assert!(spec.json_only_options.iter().all(|arg| arg.hidden));

    // 高频人模式参数不得被误标。
    for visible in ["limit", "project", "query", "time"] {
        let arg = spec
            .options
            .iter()
            .find(|arg| arg.id == visible)
            .unwrap_or_else(|| panic!("`{visible}` 必须留在人模式可见分栏"));
        assert!(!arg.json_only, "`{visible}` 不得被标记 json_only");
    }
    assert!(spec.hidden_options.is_empty(), "隐藏但未登记的参数不应出现");
}

#[test]
fn test_collect_merges_domain_affordance() {
    let domain = collect_domain("conversation");
    let root_node = domain.clone();
    assert!(root_node.affordance.is_some());

    let card_get = domain
        .flatten()
        .into_iter()
        .find(|node| node.path == "conversation card get")
        .expect("card get node");
    let affordance = card_get.affordance.as_ref().expect("card get affordance");
    assert!(affordance.use_this_when.contains("card"));
    assert!(!affordance.related_skills.is_empty());

    let memory = collect_domain("memory");
    let recent_get = memory
        .flatten()
        .into_iter()
        .find(|node| node.path == "memory recent get")
        .expect("memory recent get node");
    let affordance = recent_get.affordance.as_ref().expect("memory affordance");
    assert!(
        !affordance.output.trim().is_empty(),
        "memory.md 必须为 recent get 声明 ### Output 契约"
    );
}

#[test]
fn test_collect_depth_semantics() {
    let root = root_command();

    let shallow = collect(&root, &[], None, Some(0));
    assert!(shallow.options.is_empty());
    assert!(shallow.subcommands.is_empty());

    let one_level = collect(&root, &[], None, Some(1));
    assert!(!one_level.options.is_empty(), "根节点参数必须被提取");
    assert!(!one_level.subcommands.is_empty(), "顶层域必须出现");
    assert!(
        one_level
            .subcommands
            .iter()
            .all(|domain| domain.subcommands.is_empty() && domain.options.is_empty()),
        "Some(1) 下子命令只保留名称 / 别名 / 简介"
    );

    let two_levels = collect(&root, &[], None, Some(2));
    let conversation = two_levels
        .subcommands
        .iter()
        .find(|domain| domain.name == "conversation")
        .expect("conversation domain");
    assert!(!conversation.subcommands.is_empty());
    assert!(conversation
        .subcommands
        .iter()
        .all(|sub| sub.subcommands.is_empty()));
}

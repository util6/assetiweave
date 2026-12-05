use clap::{Command, CommandFactory};

use crate::args::{CliArgs, OutputFormat};

use super::{enforce, find_json_only, is_json_only, json_only_args, JSON_ONLY_ARGS};

fn subcommand<'a>(parent: &'a Command, name: &str) -> &'a Command {
    parent
        .get_subcommands()
        .find(|cmd| cmd.get_name() == name || cmd.get_all_aliases().any(|alias| alias == name))
        .unwrap_or_else(|| {
            panic!(
                "subcommand '{name}' not found under '{}'",
                parent.get_name()
            )
        })
}

fn resolve_leaf(path: &[&str]) -> Command {
    let root = CliArgs::command();
    let mut node = &root;
    for segment in path {
        node = subcommand(node, segment);
    }
    node.clone()
}

#[test]
fn registry_entries_exist_in_command_tree_and_are_hidden() {
    for entry in json_only_args() {
        let leaf = resolve_leaf(entry.command_path);
        let arg = leaf
            .get_arguments()
            .find(|arg| arg.get_id() == entry.arg_id)
            .unwrap_or_else(|| {
                panic!(
                    "'{}' registered at '{}' does not exist in CliArgs::command()",
                    entry.arg_id,
                    entry.command_path_str()
                )
            });

        assert!(
            arg.is_hide_set(),
            "'{}' at '{}' must be hidden from human help (add `hide = true`)",
            entry.arg_id,
            entry.command_path_str()
        );
        assert_eq!(
            arg.get_long(),
            Some(entry.flag_name),
            "registry flag name for '{}' at '{}' drifted from the clap definition",
            entry.arg_id,
            entry.command_path_str()
        );
    }
}

#[test]
fn human_mode_core_args_stay_visible() {
    let leaf = resolve_leaf(&["conversation", "list"]);
    for arg_id in ["limit", "project", "query"] {
        let arg = leaf
            .get_arguments()
            .find(|arg| arg.get_id() == arg_id)
            .unwrap_or_else(|| panic!("core arg '{arg_id}' missing from conversation list"));
        assert!(
            !arg.is_hide_set(),
            "core arg '{arg_id}' must remain visible in human help"
        );
    }
}

#[test]
fn registry_has_no_duplicate_entries() {
    for (index, entry) in JSON_ONLY_ARGS.iter().enumerate() {
        for other in &JSON_ONLY_ARGS[index + 1..] {
            assert!(
                !(entry.command_path == other.command_path && entry.arg_id == other.arg_id),
                "duplicated registry entry: {} {}",
                entry.command_path_str(),
                entry.arg_id
            );
        }
    }
}

#[test]
fn metadata_lookup_is_scoped_by_command_path() {
    assert!(is_json_only(&["conversation", "list"], "unprocessed"));
    assert!(is_json_only(&["conversation", "list"], "offset"));
    assert!(!is_json_only(&["conversation", "list"], "limit"));
    // 同名参数在不同命令下默认不是 JSON 扩展层参数。
    assert!(!is_json_only(&["conversation", "search"], "offset"));
    let entry = find_json_only(&["conversation", "list"], "current_project")
        .expect("current_project is registered");
    assert_eq!(entry.flag_name, "current-project");
    assert_eq!(
        entry.example_command(),
        "aiwc conversation list --format json --current-project"
    );
    assert_eq!(json_only_args().count(), JSON_ONLY_ARGS.len());
}

fn parse(argv: &[&str]) -> clap::ArgMatches {
    CliArgs::command()
        .try_get_matches_from(argv)
        .unwrap_or_else(|error| panic!("argv {argv:?} must parse: {error}"))
}

#[test]
fn gate_rejects_json_only_flag_without_json_format() {
    let matches = parse(&["aiwc", "conversation", "list", "--unprocessed"]);
    let err = enforce(&matches).expect_err("human mode must reject --unprocessed");
    assert_eq!(err.code, "JSON_MODE_REQUIRED");
    assert_eq!(err.message, "flag '--unprocessed' requires '--format json'");
    let hint = err.hint.expect("gate must provide a copy-pasteable hint");
    assert!(
        hint.contains("aiwc conversation list --format json --unprocessed"),
        "unexpected hint: {hint}"
    );
}

#[test]
fn gate_reports_value_taking_json_only_flags() {
    for (argv, flag) in [
        (
            vec!["aiwc", "conversation", "list", "--offset", "5"],
            "--offset",
        ),
        (
            vec!["aiwc", "conversation", "list", "--adapter", "codex"],
            "--adapter",
        ),
        (
            vec!["aiwc", "conversation", "list", "--parent", "8f3a1c2b"],
            "--parent",
        ),
        (
            vec!["aiwc", "conversation", "list", "--current-project"],
            "--current-project",
        ),
    ] {
        let matches = parse(&argv);
        let err = enforce(&matches).expect_err("human mode must reject registered flag");
        assert_eq!(
            err.message,
            format!("flag '{flag}' requires '--format json'"),
            "argv: {argv:?}"
        );
    }
}

#[test]
fn gate_accepts_json_format_declared_at_leaf() {
    let matches = parse(&[
        "aiwc",
        "conversation",
        "list",
        "--unprocessed",
        "--format",
        "json",
    ]);
    assert_eq!(
        enforce(&matches).expect("json mode passes"),
        OutputFormat::Json
    );
}

#[test]
fn gate_accepts_json_format_declared_at_root() {
    let matches = parse(&[
        "aiwc",
        "--format",
        "json",
        "conversation",
        "list",
        "--offset",
        "3",
    ]);
    assert_eq!(
        enforce(&matches).expect("json mode passes"),
        OutputFormat::Json
    );
}

#[test]
fn gate_keeps_human_mode_with_core_args_and_defaults() {
    // `--offset` 带默认值，只要不来自命令行就不得拦截。
    let matches = parse(&["aiwc", "conversation", "list", "--limit", "5"]);
    assert_eq!(
        enforce(&matches).expect("human mode passes"),
        OutputFormat::Table
    );
}

#[test]
fn gate_is_scoped_to_the_registered_command_path() {
    // `conversation search --offset` 未登记，不受门禁约束。
    let matches = parse(&["aiwc", "conversation", "search", "--offset", "1"]);
    assert_eq!(
        enforce(&matches).expect("unregistered path passes"),
        OutputFormat::Table
    );
}

#[test]
fn gate_walks_aliases_and_rejects_nested_flags() {
    let err = enforce(&parse(&["aiwc", "c", "ls", "--unprocessed"]))
        .expect_err("alias path must still be gated");
    assert_eq!(err.code, "JSON_MODE_REQUIRED");

    let matches = parse(&["aiwc", "c", "ls", "--unprocessed", "--format", "json"]);
    assert_eq!(
        enforce(&matches).expect("json mode passes"),
        OutputFormat::Json
    );
}

#[test]
fn gate_ignores_invocations_without_subcommands() {
    let matches = parse(&["aiwc"]);
    assert_eq!(
        enforce(&matches).expect("no subcommand"),
        OutputFormat::Table
    );
}

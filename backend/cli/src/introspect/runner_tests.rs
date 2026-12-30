//! `--help-all` 引擎的守卫测试：入口识别、别名解析、二态渲染与 Affordance 路径守卫。

use std::collections::HashSet;

use clap::{Command, CommandFactory};
use serde_json::Value;

use super::super::spec::collect;
use super::{build_report, extract_format, head_args, path_tokens, resolve, HelpAllReport};
use crate::affordance;
use crate::args::{CliArgs, OutputFormat};
use crate::render::core::{CommandOutput, OutputContext, OutputRenderer, Renderable};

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

fn report_for(head: &[&str]) -> HelpAllReport {
    let root = root_command();
    build_report(&root, head).unwrap_or_else(|err| panic!("report failed: {err}"))
}

fn render_human(report: &HelpAllReport) -> String {
    let ctx = OutputContext::new(OutputFormat::Table, false, false);
    let mut buf = Vec::new();
    report
        .render_human(&mut buf, &ctx)
        .expect("markdown rendering");
    String::from_utf8(buf).expect("utf8 markdown")
}

fn render_json(report: &HelpAllReport) -> Value {
    let renderer = OutputRenderer::new(OutputContext::new(OutputFormat::Json, false, false));
    let mut buf = Vec::new();
    renderer
        .emit_to(CommandOutput::structured(report.clone()), &mut buf)
        .expect("json rendering");
    serde_json::from_slice(&buf).expect("json envelope")
}

#[test]
fn test_help_all_is_only_detected_before_double_dash() {
    let plain = vec!["conversation".to_string(), "list".to_string()];
    assert!(super::run_from_args(&plain).is_none());

    let with_flag = vec!["conversation".to_string(), "--help-all".to_string()];
    assert!(head_args(&with_flag).contains(&"--help-all"));

    let after_separator = vec![
        "conversation".to_string(),
        "--".to_string(),
        "--help-all".to_string(),
    ];
    assert!(
        !head_args(&after_separator).contains(&"--help-all"),
        "`--` 之后的 `--help-all` 属于业务参数，不得触发自省"
    );
}

#[test]
fn test_path_tokens_skip_flags_and_flag_values() {
    let head = ["c", "ad", "up", "--format", "json", "--help-all"];
    assert_eq!(path_tokens(&head), vec!["c", "ad", "up"]);

    // 命令路径之后的选项取值不得被当成子命令。
    let head = ["conversation", "list", "--limit", "5", "--help-all"];
    assert_eq!(path_tokens(&head), vec!["conversation", "list"]);

    let head = ["--format=json", "memory", "--help-all"];
    assert_eq!(path_tokens(&head), vec!["memory"]);
}

#[test]
fn test_format_extraction_and_validation() {
    assert_eq!(extract_format(&["--help-all"]), Ok(OutputFormat::Table));
    assert_eq!(
        extract_format(&["conversation", "--format", "json", "--help-all"]),
        Ok(OutputFormat::Json)
    );
    assert_eq!(
        extract_format(&["--format=json", "--help-all"]),
        Ok(OutputFormat::Json)
    );

    let err = extract_format(&["--format", "yaml", "--help-all"]).expect_err("invalid format");
    assert_eq!(err.code, "INVALID_FORMAT");
    assert!(err.message.contains("yaml"));
}

#[test]
fn test_alias_path_resolves_to_canonical_names() {
    let root = root_command();
    let tokens = path_tokens(&["c", "ad", "up", "--help-all"]);
    let (node, path) = resolve(&root, &tokens).expect("alias path resolves");
    assert_eq!(path, vec!["conversation", "adapter", "upgrade"]);
    assert_eq!(node.get_name(), "upgrade");

    let canonical = path_tokens(&["conversation", "adapter", "upgrade", "--help-all"]);
    let (_, canonical_path) = resolve(&root, &canonical).expect("canonical path resolves");
    assert_eq!(canonical_path, path);
}

#[test]
fn test_unknown_path_reports_clear_error() {
    let root = root_command();

    let err = resolve(&root, &["conversation".to_string(), "nope".to_string()])
        .expect_err("unknown subcommand must fail");
    assert_eq!(err.code, "UNKNOWN_COMMAND_PATH");
    assert!(err.message.contains("'nope'"));
    assert!(err.message.contains("aiwc conversation"));
    assert!(err
        .hint
        .as_deref()
        .unwrap_or_default()
        .contains("available"));

    let err = resolve(&root, &["overview".to_string(), "extra".to_string()])
        .expect_err("leaf command must fail on extra segment");
    assert!(err.message.contains("takes no subcommand"));
    assert!(err
        .hint
        .as_deref()
        .unwrap_or_default()
        .contains("overview --help-all"));
}

#[test]
fn test_root_report_is_l0_navigation() {
    let report = report_for(&["--help-all"]);
    assert!(report.target.is_none());
    assert_eq!(report.root.subcommands.len(), 18);
    let names = report
        .root
        .subcommands
        .iter()
        .map(|domain| domain.name.as_str())
        .collect::<HashSet<_>>();
    assert!(names.contains("ai"));
    assert!(names.contains("conversation"));
    assert!(names.contains("memory"));
    // #381：ACP 运行时/市场是独立业务域，与对话 Adapter 树平级；#382 已拔除旧 `agent` 命令。
    assert!(names.contains("provider"));
    assert!(!names.contains("agent"));
    assert!(!names.contains("tenant"));

    let markdown = render_human(&report);
    assert!(markdown.contains("command map"));
    assert!(markdown.contains("| Domain | Aliases | Summary | Subcommands |"));
    assert!(markdown.contains("`conversation`"));
    assert!(markdown.contains("`memory`"));
    assert!(markdown.contains("--help-all"));
    // L0 不得把叶子命令的参数表倒出来。
    assert!(!markdown.contains("Human options:"));

    let json = render_json(&report);
    assert_eq!(json["ok"], true);
    assert_eq!(json["data"]["scope"], "root");
    assert_eq!(
        json["data"]["root"]["subcommands"]
            .as_array()
            .expect("domains array")
            .len(),
        18
    );
}

#[test]
fn test_subtree_report_expands_leaves_with_parameters() {
    let report = report_for(&["conversation", "adapter", "--help-all"]);
    let target = report.target.as_ref().expect("subtree target");
    assert_eq!(target.path, "conversation adapter");

    let markdown = render_human(&report);
    assert!(markdown.starts_with("# aiwc conversation adapter"));
    assert!(markdown.contains("## `aiwc conversation adapter upgrade`"));
    assert!(markdown.contains("Positionals:"));
    assert!(markdown.contains("Human options:"));
    assert!(markdown.contains("`-d, --developer`"));
    assert!(markdown.contains("Derived: mutates_state=yes"));
    assert!(markdown.contains("supports_dry_run=yes"));
    // 语义增强层生效：adapter 域声明了 affordance。
    assert!(markdown.contains("Affordance:"));
    assert!(markdown.contains("Use this when:"));

    let json = render_json(&report);
    assert_eq!(json["data"]["scope"], "subtree");
    assert_eq!(json["data"]["path"], "conversation adapter");
    let command = &json["data"]["command"];
    assert_eq!(command["path"], "conversation adapter");
    assert!(command["derived"]["mutates_state"].is_boolean());
    assert!(command["json_only_options"].is_array());
    assert!(command["hidden_options"].is_array());
    let upgrade = command["subcommands"]
        .as_array()
        .expect("subcommands")
        .iter()
        .find(|sub| sub["path"] == "conversation adapter upgrade")
        .expect("upgrade node in json");
    assert_eq!(upgrade["derived"]["supports_dry_run"], true);
    assert!(!upgrade["positionals"].as_array().unwrap().is_empty());
}

#[test]
fn test_json_only_bucket_renders_in_dedicated_section() {
    let root = root_command();
    let node = find(&root, &["conversation", "list"]);
    let path = vec!["conversation".to_string(), "list".to_string()];
    let target = collect(node, &path, None, None);
    let report = HelpAllReport {
        root: collect(&root, &[], None, Some(0)),
        target: Some(target),
    };

    let markdown = render_human(&report);
    assert!(markdown.contains("JSON-mode Options (requires `--format json`):"));

    // JSON 分栏：5 个登记参数全部落在其中，且逐条标注需要 --format json。
    let (human_section, json_section) = markdown
        .split_once("JSON-mode Options (requires `--format json`):")
        .expect("JSON-mode section");
    for flag in [
        "--offset",
        "--unprocessed",
        "--parent",
        "--adapter",
        "--current-project",
    ] {
        assert!(
            json_section.contains(flag),
            "`{flag}` 必须出现在 JSON-mode 分栏"
        );
        assert!(!human_section.contains(flag), "`{flag}` 不得出现在人类分栏");
    }
    assert_eq!(
        json_section.matches("requires `--format json`").count(),
        5,
        "5 个 JSON 扩展参数各标注一次"
    );
    for flag in ["--limit", "--project", "--query", "--time"] {
        assert!(human_section.contains(flag), "`{flag}` 必须留在人类分栏");
    }

    let json = render_json(&report);
    let json_options = json["data"]["command"]["json_only_options"]
        .as_array()
        .expect("json options");
    assert_eq!(json_options.len(), 5);
    assert!(json_options.iter().all(|arg| arg["json_only"] == true));

    let human_options = json["data"]["command"]["human_options"]
        .as_array()
        .expect("human options");
    assert!(human_options.iter().all(|arg| arg["json_only"] == false));
    for visible in ["limit", "project", "query", "time"] {
        assert!(
            human_options.iter().any(|arg| arg["id"] == visible),
            "`{visible}` 必须留在 human_options"
        );
    }
}

/// 守卫：Affordance Markdown 中声明的每个命令路径与示例路径都必须真实存在。
#[test]
fn test_affordance_documents_match_command_tree() {
    let root = root_command();

    for domain in ["conversation", "memory", "provider", "skill"] {
        let registry = affordance::domain_registry(domain).expect("domain registry");
        let domain_command = find(&root, &[domain]);
        let spec = collect(domain_command, &[domain.to_string()], Some(registry), None);
        let paths = spec
            .flatten()
            .iter()
            .map(|node| node.path.clone())
            .collect::<HashSet<_>>();

        assert!(
            !registry.all_commands().is_empty(),
            "{domain}.md 必须至少声明一条命令"
        );

        for (key, affordance) in registry.all_commands() {
            let full_path = if key == domain {
                domain.to_string()
            } else {
                format!("{domain} {key}")
            };
            assert!(
                paths.contains(&full_path),
                "`{full_path}` 在 {domain}.md 中声明，但命令树中不存在"
            );

            assert!(
                !affordance.use_this_when.trim().is_empty(),
                "{full_path}: use_this_when 不能为空"
            );
            assert!(
                !affordance.avoid_when.trim().is_empty(),
                "{full_path}: avoid_when 不能为空"
            );
            assert!(
                !affordance.examples.is_empty(),
                "{full_path}: examples 不能为空"
            );
            assert!(
                !affordance.related_skills.is_empty(),
                "{full_path}: related_skills 不能为空"
            );
            assert!(
                !affordance.risk.trim().is_empty(),
                "{full_path}: risk 不能为空"
            );

            for example in &affordance.examples {
                assert_example_path_exists(&root, domain, example);
            }
        }
    }
}

#[test]
fn test_memory_affordance_declares_output_contract() {
    let registry = affordance::domain_registry("memory").expect("memory registry");
    for key in ["recent get", "state get", "project get", "commit"] {
        let affordance = registry
            .get(key)
            .unwrap_or_else(|| panic!("memory.md 缺少 `{key}`"));
        assert!(
            !affordance.output.trim().is_empty(),
            "memory.md `{key}` 必须声明 ### Output 小节"
        );
    }
    let rendered = registry
        .get("recent get")
        .expect("recent get")
        .render_after_long_help();
    assert!(rendered.contains("Output:"));
}

/// 示例路径校验：贪心消费 `aiwc` 之后能解析为子命令的 token，
/// 若停在「仍期望子命令」的位置，说明示例引用了不存在的子命令。
fn assert_example_path_exists(root: &Command, domain: &str, example: &str) {
    let cleaned = example.trim();
    // Examples 小节按 Markdown 列表原样保存，先剥掉项目符号与包裹反引号。
    let cleaned = cleaned
        .strip_prefix("- ")
        .or_else(|| cleaned.strip_prefix("* "))
        .unwrap_or(cleaned);
    let example = cleaned.trim().trim_matches('`').trim();
    let tokens = example.split_whitespace().collect::<Vec<_>>();

    assert_eq!(
        tokens.first().copied(),
        Some("aiwc"),
        "{domain}.md 示例必须以 `aiwc` 开头：{example}"
    );

    let mut current = root;
    let mut path: Vec<String> = Vec::new();
    let mut index = 1;
    while let Some(token) = tokens.get(index).copied() {
        if token.starts_with('-') || token.starts_with('<') || token.starts_with('"') {
            break;
        }
        let next = current.get_subcommands().find(|sub| {
            sub.get_name() != "help"
                && (sub.get_name() == token || sub.get_all_aliases().any(|alias| alias == token))
        });
        match next {
            Some(sub) => {
                path.push(sub.get_name().to_string());
                current = sub;
                index += 1;
            }
            None => break,
        }
    }

    assert!(!path.is_empty(), "{domain}.md 示例缺少命令路径：{example}");
    assert_eq!(path[0], domain, "{domain}.md 示例跨域：{example}");

    if let Some(token) = tokens.get(index) {
        let is_value_like =
            token.starts_with('-') || token.starts_with('<') || token.starts_with('"');
        assert!(
            is_value_like || current.get_subcommands().next().is_none(),
            "{domain}.md 示例在仍需子命令的位置给出了 `{token}`：{example}"
        );
    }
}

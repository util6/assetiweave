//! `--help-all` 一跳自省引擎。
//!
//! 设计要点：
//! - **前置拦截**：在 `CliArgs::parse()` 与 `CliService::bootstrap()` 之前识别
//!   `--help-all`（只看 `--` 之前的参数），因此绝不会初始化 SQLite、不会校验
//!   业务必填参数，执行完以退出码 0 结束；
//! - **零副作用**：只读 `clap` 编译期命令树 + 内嵌 Affordance Markdown；
//! - **两层合并**：`spec`（语法事实层）+ `affordance`（语义增强层）；
//! - **分级展开**：顶层 L0 全景导航，域 / 子树递归展开全部叶子。

mod render;
mod spec;

pub use render::HelpAllReport;

use clap::{Command, CommandFactory};

use crate::affordance;
use crate::args::{CliArgs, OutputFormat};
use crate::error::CliError;
use crate::render::core::CommandOutput;
use crate::render::OutputRenderer;

/// 全局自省开关。
pub const HELP_ALL_FLAG: &str = "--help-all";

/// 自省引擎的错误一律装箱，避免 `CliError`（~144 字节）撑大 `Result`。
type IntrospectResult<T> = Result<T, Box<CliError>>;

/// 主入口前置分支：返回 `Some(exit_code)` 表示 `--help-all` 已被处理。
///
/// 未出现 `--help-all` 时返回 `None`，调用方继续常规解析流程。
pub fn maybe_run() -> Option<i32> {
    let raw = std::env::args_os()
        .skip(1)
        .map(|arg| arg.to_string_lossy().to_string())
        .collect::<Vec<_>>();
    run_from_args(&raw)
}

/// 以显式参数驱动自省引擎（供 `main` 与单测共用）。
pub fn run_from_args(raw: &[String]) -> Option<i32> {
    let head = head_args(raw);
    if !head.contains(&HELP_ALL_FLAG) {
        return None;
    }
    Some(execute(&head))
}

/// 只输出 L0 全景导航的兜底入口（常规解析已消费掉命令路径时使用）。
pub fn run_root(format: OutputFormat) -> i32 {
    let root = CliArgs::command();
    let report = build_root_report(&root);
    emit_report(report, format)
}

fn emit_report(report: HelpAllReport, format: OutputFormat) -> i32 {
    let renderer = OutputRenderer::from_env(format);
    match renderer.emit(CommandOutput::structured(report)) {
        Ok(()) => 0,
        Err(_) => 1,
    }
}

fn execute(head: &[&str]) -> i32 {
    let format = match extract_format(head) {
        Ok(format) => format,
        Err(err) => {
            let renderer = OutputRenderer::from_env(OutputFormat::Table);
            let _ = renderer.emit_error(&err);
            return 1;
        }
    };
    let renderer = OutputRenderer::from_env(format);
    let root = CliArgs::command();
    match build_report(&root, head) {
        Ok(report) => match renderer.emit(CommandOutput::structured(report)) {
            Ok(()) => 0,
            Err(_) => 1,
        },
        Err(err) => {
            let _ = renderer.emit_error(&err);
            1
        }
    }
}

/// 只取 `--` 之前的参数：`--` 之后一律视为业务参数，不参与自省判定。
fn head_args(raw: &[String]) -> Vec<&str> {
    raw.iter()
        .map(String::as_str)
        .take_while(|arg| *arg != "--")
        .collect()
}

/// 解析 `--format <table|json>` / `--format=<table|json>`（缺省为 `table`）。
fn extract_format(head: &[&str]) -> IntrospectResult<OutputFormat> {
    let mut format = OutputFormat::Table;
    let mut iter = head.iter().peekable();
    while let Some(token) = iter.next() {
        let value = if *token == "--format" {
            match iter.peek() {
                Some(next) => Some(**next),
                None => {
                    return Err(Box::new(CliError::new_with_hint(
                        "INVALID_FORMAT",
                        "'--format' requires a value",
                        "supported values: table, json",
                    )))
                }
            }
        } else {
            token.strip_prefix("--format=")
        };
        if let Some(value) = value {
            format = match value {
                "json" => OutputFormat::Json,
                "table" => OutputFormat::Table,
                other => {
                    return Err(Box::new(CliError::new_with_hint(
                        "INVALID_FORMAT",
                        format!("unsupported output format '{other}'"),
                        "supported values: table, json",
                    )))
                }
            };
        }
    }
    Ok(format)
}

/// 从原始参数中提取命令路径 token。
///
/// 规则（与 `clap` 的位置语义一致）：命令路径位于所有选项之前；
/// `--help-all` 自身跳过，`--format <v>` 连同取值跳过，
/// 遇到其它 `-` 开头的选项即停止收集（其后的取值不属于命令路径）。
fn path_tokens(head: &[&str]) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut iter = head.iter().peekable();
    while let Some(token) = iter.next() {
        if *token == HELP_ALL_FLAG {
            continue;
        }
        if *token == "--format" {
            let _ = iter.next();
            continue;
        }
        if token.starts_with("--format=") {
            continue;
        }
        if token.starts_with('-') {
            break;
        }
        tokens.push((*token).to_string());
    }
    tokens
}

fn matches_name(command: &Command, token: &str) -> bool {
    command.get_name() == token || command.get_all_aliases().any(|alias| alias == token)
}

/// 顺真实子命令名与全部别名向下定位目标节点。
fn resolve<'a>(
    root: &'a Command,
    tokens: &[String],
) -> IntrospectResult<(&'a Command, Vec<String>)> {
    let mut current = root;
    let mut path: Vec<String> = Vec::new();

    for token in tokens {
        let next = current
            .get_subcommands()
            .find(|sub| sub.get_name() != "help" && matches_name(sub, token));
        match next {
            Some(sub) => {
                path.push(sub.get_name().to_string());
                current = sub;
            }
            None => return Err(unknown_path_error(current, &path, token)),
        }
    }

    Ok((current, path))
}

fn unknown_path_error(command: &Command, path: &[String], token: &str) -> Box<CliError> {
    let owner = if path.is_empty() {
        "aiwc".to_string()
    } else {
        format!("aiwc {}", path.join(" "))
    };
    let mut available = command
        .get_subcommands()
        .filter(|sub| sub.get_name() != "help")
        .flat_map(|sub| {
            let mut names = vec![sub.get_name().to_string()];
            names.extend(sub.get_all_aliases().map(str::to_string));
            names
        })
        .collect::<Vec<_>>();

    if available.is_empty() {
        return Box::new(CliError::new_with_hint(
            "UNKNOWN_COMMAND_PATH",
            format!("'{owner}' takes no subcommand, but '{token}' was given"),
            format!("run '{owner} --help-all' for its full signature"),
        ));
    }

    available.sort();
    available.dedup();
    Box::new(CliError::new_with_hint(
        "UNKNOWN_COMMAND_PATH",
        format!("unknown subcommand '{token}' under '{owner}'"),
        format!(
            "run '{owner} --help-all' to inspect its subcommands; available: {}",
            available.join(", ")
        ),
    ))
}

fn build_root_report(root: &Command) -> HelpAllReport {
    HelpAllReport {
        root: spec::collect(root, &[], None, spec::json_only_flags(), Some(2)),
        target: None,
    }
}

fn build_report(root: &Command, head: &[&str]) -> IntrospectResult<HelpAllReport> {
    let tokens = path_tokens(head);
    let json_only = spec::json_only_flags();
    let (node, path) = resolve(root, &tokens)?;

    if path.is_empty() {
        return Ok(build_root_report(root));
    }

    // 子树模式不需要根命令的参数细节，`Some(0)` 让根保持轻量。
    let root_spec = spec::collect(root, &[], None, json_only, Some(0));
    let registry = affordance::domain_registry(&path[0]);
    Ok(HelpAllReport {
        root: root_spec,
        target: Some(spec::collect(node, &path, registry, json_only, None)),
    })
}

#[cfg(test)]
#[path = "spec_tests.rs"]
mod spec_tests;

#[cfg(test)]
#[path = "introspect_tests.rs"]
mod introspect_tests;

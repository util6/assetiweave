//! JSON 扩展参数分级门禁（顶层通用机制，非单命令特例）。
//!
//! 「人模式极简」要求每条命令默认只暴露少量高频参数；面向 AI / 脚本的低频精密
//! 参数在 clap 定义上 `hide = true`（普通 `--help` 不可见），并在运行期强制要求
//! 显式传入 `--format json` 才允许使用。
//!
//! 本模块提供两层能力：
//!
//! - **声明式注册表** [`JSON_ONLY_ARGS`]：唯一定义「哪些参数属于 JSON 扩展层」。
//!   新增命令只需登记即可自动获得隐藏标记校验与运行期门禁，无需改动门禁逻辑。
//! - **运行期硬校验** [`enforce`]：在解析出 [`ArgMatches`] 之后、构造成强类型参数
//!   之前，遍历命中的子命令链路，对每条登记项按 `value_source` 判定是否来自命令行。
//!
//! `--help-all` 自省引擎（另一 ticket）通过 [`json_only_args`] / [`find_json_only`]
//! 读取本注册表，把这些隐藏参数单独归类为 `json_only: true` 渲染。

// 注册表同时是 `--help-all` 的元数据来源：部分查询 API 在自省引擎接入前只有
// 单测消费，因此本模块统一放宽 dead_code 检查。
#![allow(dead_code)]

use crate::args::{CliArgs, OutputFormat};
use crate::error::CliError;
use clap::parser::ValueSource;
use clap::{ArgMatches, Command, CommandFactory};

/// 一条「JSON 扩展层」参数登记项。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct JsonOnlyArg {
    /// 命令规范路径（从顶层域开始，使用 clap 主名而非别名）。
    pub command_path: &'static [&'static str],
    /// clap 参数 id；derive 模式下即结构体字段名。
    pub arg_id: &'static str,
    /// 面向人类的 flag 名（不含前导 `--`）。
    pub flag_name: &'static str,
    /// 可直接照抄的 flag 片段（取值参数附带占位值），用于拼装 Hint 示例。
    pub usage: &'static str,
}

impl JsonOnlyArg {
    /// 该登记项是否属于给定的命令规范路径。
    pub fn matches_path(&self, path: &[&str]) -> bool {
        self.command_path.len() == path.len()
            && self
                .command_path
                .iter()
                .zip(path.iter())
                .all(|(registered, actual)| registered == actual)
    }

    /// `--<flag>` 形式的完整 flag 名。
    pub fn flag(&self) -> String {
        format!("--{}", self.flag_name)
    }

    /// 命令规范路径的空格拼接形式，例如 `conversation list`。
    pub fn command_path_str(&self) -> String {
        self.command_path.join(" ")
    }

    /// 可直接照抄的示例命令，例如 `aiwc conversation list --format json --unprocessed`。
    pub fn example_command(&self) -> String {
        format!(
            "aiwc {} --format json {}",
            self.command_path_str(),
            self.usage
        )
    }
}

/// 全仓 JSON 扩展层参数注册表：唯一定义哪些参数属于 JSON 扩展层。
///
/// 新增登记项时，必须同时在对应的 clap 参数上加 `hide = true`；`json_only_tests`
/// 会枚举本表逐条校验 `(command_path, arg_id)` 真实存在于 `CliArgs::command()`
/// 生成的命令树中且已隐藏，防止登记表与命令定义腐化。
pub const JSON_ONLY_ARGS: &[JsonOnlyArg] = &[
    JsonOnlyArg {
        command_path: &["conversation", "list"],
        arg_id: "offset",
        flag_name: "offset",
        usage: "--offset 20",
    },
    JsonOnlyArg {
        command_path: &["conversation", "list"],
        arg_id: "unprocessed",
        flag_name: "unprocessed",
        usage: "--unprocessed",
    },
    JsonOnlyArg {
        command_path: &["conversation", "list"],
        arg_id: "parent",
        flag_name: "parent",
        usage: "--parent <SESSION_ID>",
    },
    JsonOnlyArg {
        command_path: &["conversation", "list"],
        arg_id: "adapter",
        flag_name: "adapter",
        usage: "--adapter <ADAPTER_ID>",
    },
    JsonOnlyArg {
        command_path: &["conversation", "list"],
        arg_id: "current_project",
        flag_name: "current-project",
        usage: "--current-project",
    },
];

/// 遍历全部登记项（供 `--help-all` 等外部消费者读取元数据）。
pub fn json_only_args() -> impl Iterator<Item = &'static JsonOnlyArg> {
    JSON_ONLY_ARGS.iter()
}

/// 按 `(命令规范路径, 参数 id)` 查找登记项。
pub fn find_json_only(command_path: &[&str], arg_id: &str) -> Option<&'static JsonOnlyArg> {
    JSON_ONLY_ARGS
        .iter()
        .find(|entry| entry.matches_path(command_path) && entry.arg_id == arg_id)
}

/// 判断某个参数是否被登记为 JSON 扩展层参数。
pub fn is_json_only(command_path: &[&str], arg_id: &str) -> bool {
    find_json_only(command_path, arg_id).is_some()
}

/// 门禁错误码：该参数只允许在 `--format json` 模式下使用。
pub const JSON_MODE_REQUIRED: &str = "JSON_MODE_REQUIRED";

/// 从 `ArgMatches` 读取有效输出格式。
///
/// `--format` 是 clap 的 global 参数，可能出现在命令行任意层级；clap 会把它
/// 向整条子命令链路传播，因此在顶层 `ArgMatches` 上取值即得到最终有效格式。
pub fn effective_format(matches: &ArgMatches) -> OutputFormat {
    matches
        .get_one::<OutputFormat>("format")
        .copied()
        .unwrap_or(OutputFormat::Table)
}

/// 运行期硬门禁：人类模式下禁止使用任何已登记的 JSON 扩展参数。
///
/// 通过时返回有效输出格式（供调用方复用，避免二次解析）；命中违规时返回
/// [`JSON_MODE_REQUIRED`] 错误，消息指明该 flag 需要 `--format json`，Hint 给出
/// 可直接照抄的示例命令。
pub fn enforce(matches: &ArgMatches) -> Result<OutputFormat, Box<CliError>> {
    let format = effective_format(matches);
    if format == OutputFormat::Json {
        return Ok(format);
    }
    if let Some(err) = JSON_ONLY_ARGS
        .iter()
        .find_map(|entry| violation(matches, entry))
        .map(Box::new)
    {
        return Err(err);
    }
    Ok(format)
}

fn violation(matches: &ArgMatches, entry: &JsonOnlyArg) -> Option<CliError> {
    let node = descend(matches, entry.command_path)?;
    if node.value_source(entry.arg_id) != Some(ValueSource::CommandLine) {
        return None;
    }
    Some(CliError::new_with_hint(
        JSON_MODE_REQUIRED,
        format!("flag '{}' requires '--format json'", entry.flag()),
        format!("run '{}'", entry.example_command()),
    ))
}

/// 沿着实际命中的子命令链路向下定位到登记项所属的叶子命令。
///
/// 命令树中任意一层缺失（例如用户只敲到 `conversation`）即视为该登记项未被
/// 命中；路径段同时匹配主名与别名，避免别名调用绕过门禁。
fn descend<'a>(matches: &'a ArgMatches, path: &[&str]) -> Option<&'a ArgMatches> {
    let root = CliArgs::command();
    let mut command: &Command = &root;
    let mut node: &ArgMatches = matches;
    for segment in path {
        let expected = command.get_subcommands().find(|candidate| {
            candidate.get_name() == *segment
                || candidate.get_all_aliases().any(|alias| alias == *segment)
        })?;
        let (used_name, sub) = node.subcommand()?;
        if used_name != expected.get_name()
            && !expected.get_all_aliases().any(|alias| alias == used_name)
        {
            return None;
        }
        command = expected;
        node = sub;
    }
    Some(node)
}

#[cfg(test)]
#[path = "json_only_tests.rs"]
mod tests;

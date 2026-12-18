//! 语法事实层：纯安全遍历 `clap::Command` 编译期命令子树，产出机器可读的命令元数据。
//!
//! 本模块只读 `clap` 的 builder 数据结构，不解析用户输入、不触碰数据库、
//! 不初始化任何业务服务，是 `--help-all` 零副作用保证的基石。

use std::collections::BTreeSet;

use clap::{Arg, ArgAction, Command};
use serde_json::{json, Value};

use crate::affordance::{AffordanceRegistry, CommandAffordance};
use crate::args::json_only;

/// 会改变持久状态的动词（末段命令名）。
const MUTATING_VERBS: &[&str] = &[
    "acquire",
    "add",
    "advance",
    "backup",
    "cleanup",
    "compact",
    "commit",
    "create",
    "delete",
    "import",
    "install",
    "migrate",
    "mount",
    "prune",
    "reconcile",
    "refresh",
    "register",
    "rehydrate",
    "remove",
    "repair",
    "reset",
    "rollback",
    "scan",
    "set",
    "status",
    "switch",
    "sync",
    "uninstall",
    "unmount",
    "unregister",
    "update",
    "upgrade",
    "write",
];

/// 需要显式确认的开关名。
const CONFIRMATION_FLAGS: &[&str] = &["--yes", "--confirm", "--force"];

/// 动词本身只读、但因编排而写状态的完整命令路径。
///
/// 只按 `join(" ")` 后的完整路径精确匹配：绝不能把 `"list"` 塞进
/// [`MUTATING_VERBS`]，那会把所有域的 `list` 一律误判为写命令。
const MUTATING_PATHS: &[&str] = &[
    // #422：list 默认先做轻量增量同步，会写本地状态。
    "conversation list",
    // #420：单账号零会话握手会把能力快照写回 `provider_status_cache`。
    "account probe",
    // #420：只有 `quota --refresh` 会读上游并落库，但该叶子整体按写命令分级，
    // 因为自省层无法区分「带不带 --refresh」。
    "account quota",
    // #462 / #467：`skill mounts` 默认只读巡检，但 `--refresh` 会持久化物理挂载快照；
    // 自省层按叶子整体分级，因此与 `account quota` 同一先例。
    "skill mounts",
];

/// 单个参数（选项或位置参数）的语法事实。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArgSpec {
    pub id: String,
    /// 长参数名（含 `--`），位置参数为 `None`。
    pub long: Option<String>,
    /// 短参数名（含 `-`）。
    pub short: Option<String>,
    /// 长/短参数别名（均带前缀）。
    pub aliases: Vec<String>,
    pub value_name: Option<String>,
    pub index: Option<usize>,
    pub required: bool,
    pub multiple: bool,
    pub defaults: Vec<String>,
    pub possible_values: Vec<String>,
    pub conflicts_with: Vec<String>,
    pub help: Option<String>,
    pub hidden: bool,
    pub json_only: bool,
}

impl ArgSpec {
    /// 人类可读标签：`--developer`、`-d, --developer <ID>`、`[package_dir]`。
    pub fn label(&self) -> String {
        let mut parts = Vec::new();
        if let Some(short) = &self.short {
            parts.push(short.clone());
        }
        if let Some(long) = &self.long {
            parts.push(long.clone());
        }
        let mut label = if parts.is_empty() {
            let name = self
                .value_name
                .clone()
                .unwrap_or_else(|| self.id.to_uppercase());
            if self.required {
                format!("<{name}>")
            } else {
                format!("[{name}]")
            }
        } else {
            parts.join(", ")
        };
        if let (Some(value), true) = (&self.value_name, self.long.is_some()) {
            label.push(' ');
            label.push_str(&format!("<{value}>"));
        }
        if self.multiple {
            label.push('…');
        }
        label
    }

    pub fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "long": self.long,
            "short": self.short,
            "aliases": self.aliases,
            "value_name": self.value_name,
            "required": self.required,
            "multiple": self.multiple,
            "defaults": self.defaults,
            "possible_values": self.possible_values,
            "conflicts_with": self.conflicts_with,
            "help": self.help,
            "hidden": self.hidden,
            "json_only": self.json_only,
        })
    }
}

/// 由语法事实派生出的风险画像。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RiskProfile {
    pub supports_dry_run: bool,
    pub requires_confirmation: bool,
    pub mutates_state: bool,
}

impl RiskProfile {
    pub fn to_json(self) -> Value {
        json!({
            "supports_dry_run": self.supports_dry_run,
            "requires_confirmation": self.requires_confirmation,
            "mutates_state": self.mutates_state,
        })
    }

    /// 紧凑单行渲染，供 Markdown 模式使用。
    pub fn summary(&self) -> String {
        format!(
            "mutates_state={} · supports_dry_run={} · requires_confirmation={}",
            yes_no(self.mutates_state),
            yes_no(self.supports_dry_run),
            yes_no(self.requires_confirmation)
        )
    }
}

fn yes_no(value: bool) -> &'static str {
    if value {
        "yes"
    } else {
        "no"
    }
}

/// clap 对 `bool` 字段挂载 `{true, false}` 值解析器；命中即按纯开关处理。
fn is_boolean_switch(possible_values: &[String]) -> bool {
    possible_values.len() == 2
        && possible_values.iter().any(|value| value == "true")
        && possible_values.iter().any(|value| value == "false")
}

/// 规范化 Markdown 列表项：去掉项目符号与包裹的反引号。
pub fn clean_list_item(text: &str) -> String {
    let trimmed = text.trim();
    let stripped = trimmed
        .strip_prefix("- ")
        .or_else(|| trimmed.strip_prefix("* "))
        .unwrap_or(trimmed);
    stripped.trim().trim_matches('`').trim().to_string()
}

/// 一个命令节点的完整语法事实（含子命令递归）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandSpec {
    /// 完整路径（空格分隔，根节点为空串），如 `conversation adapter upgrade`。
    pub path: String,
    pub name: String,
    /// 子命令别名（不含真实名）。
    pub aliases: Vec<String>,
    pub about: Option<String>,
    pub risk: RiskProfile,
    pub positionals: Vec<ArgSpec>,
    /// 人模式可见选项。
    pub options: Vec<ArgSpec>,
    /// JSON 扩展选项（需要 `--format json`）。
    pub json_only_options: Vec<ArgSpec>,
    /// 隐藏选项（普通 `--help` 不可见）。
    pub hidden_options: Vec<ArgSpec>,
    pub affordance: Option<CommandAffordance>,
    pub subcommands: Vec<CommandSpec>,
}

impl CommandSpec {
    /// 递归收集本子树内全部节点（前序）。
    pub fn flatten(&self) -> Vec<&CommandSpec> {
        let mut out = vec![self];
        for sub in &self.subcommands {
            out.extend(sub.flatten());
        }
        out
    }

    pub fn to_json(&self) -> Value {
        json!({
            "path": self.path,
            "name": self.name,
            "aliases": self.aliases,
            "about": self.about,
            "positionals": self.positionals.iter().map(ArgSpec::to_json).collect::<Vec<_>>(),
            "human_options": self.options.iter().map(ArgSpec::to_json).collect::<Vec<_>>(),
            "json_only_options": self.json_only_options.iter().map(ArgSpec::to_json).collect::<Vec<_>>(),
            "hidden_options": self.hidden_options.iter().map(ArgSpec::to_json).collect::<Vec<_>>(),
            "derived": self.risk.to_json(),
            "affordance": self.affordance.as_ref().map(affordance_json),
            "subcommands": self.subcommands.iter().map(CommandSpec::to_json).collect::<Vec<_>>(),
        })
    }
}

fn affordance_json(affordance: &CommandAffordance) -> Value {
    json!({
        "use_this_when": affordance.use_this_when,
        "avoid_when": affordance.avoid_when,
        "examples": affordance
            .examples
            .iter()
            .map(|example| clean_list_item(example))
            .collect::<Vec<_>>(),
        "risk": affordance.risk,
        "output": affordance.output,
        "related_skills": affordance
            .related_skills
            .iter()
            .map(|skill| clean_list_item(skill))
            .collect::<Vec<_>>(),
    })
}

/// 摘取单个 `clap` 命令节点的语法事实。
///
/// `depth` 语义：
/// - `None`：递归展开整棵子树；
/// - `Some(1)`：本节点完整（含参数），子命令只保留名称 / 别名 / 简介；
/// - `Some(0)`：本节点只保留名称 / 别名 / 简介。
pub fn collect(
    cmd: &Command,
    path: &[String],
    registry: Option<&AffordanceRegistry>,
    depth: Option<usize>,
) -> CommandSpec {
    let full = depth != Some(0);
    let path_string = path.join(" ");
    let path_segments = path.iter().map(String::as_str).collect::<Vec<_>>();

    let (positionals, options, json_only_options, hidden_options) = if full {
        classify_args(cmd, &path_segments)
    } else {
        (Vec::new(), Vec::new(), Vec::new(), Vec::new())
    };

    let risk = derive_risk(
        &path_string,
        cmd.get_name(),
        options
            .iter()
            .chain(json_only_options.iter())
            .map(|arg| arg.long.clone()),
    );

    let subcommands = if full {
        let child_depth = depth.map(|d| d.saturating_sub(1));
        cmd.get_subcommands()
            .filter(|sub| sub.get_name() != "help")
            .map(|sub| {
                let mut child_path = path.to_vec();
                child_path.push(sub.get_name().to_string());
                collect(sub, &child_path, registry, child_depth)
            })
            .collect()
    } else {
        Vec::new()
    };

    CommandSpec {
        path: path_string,
        name: cmd.get_name().to_string(),
        aliases: cmd.get_aliases().map(str::to_string).collect(),
        about: cmd.get_about().map(|about| about.to_string()),
        risk,
        positionals,
        options,
        json_only_options,
        hidden_options,
        affordance: lookup_affordance(registry, path),
        subcommands,
    }
}

/// 域内短名查找：`conversation adapter upgrade` → `adapter upgrade`。
fn lookup_affordance(
    registry: Option<&AffordanceRegistry>,
    path: &[String],
) -> Option<CommandAffordance> {
    let registry = registry?;
    let key = match path {
        [] => return None,
        [domain] => domain.clone(),
        [_, rest @ ..] => rest.join(" "),
    };
    registry.get(&key).cloned()
}

type ClassifiedArgs = (Vec<ArgSpec>, Vec<ArgSpec>, Vec<ArgSpec>, Vec<ArgSpec>);

fn classify_args(cmd: &Command, path_segments: &[&str]) -> ClassifiedArgs {
    let mut positionals = Vec::new();
    let mut options = Vec::new();
    let mut json_only_options = Vec::new();
    let mut hidden_options = Vec::new();

    for arg in cmd.get_arguments() {
        // clap 自动注入的 help / version 参数不进入事实层；业务显式声明的
        // `--version`（ArgAction::Set 等，如 provider install/upgrade）必须保留。
        if matches!(
            arg.get_action(),
            clap::ArgAction::Help
                | clap::ArgAction::HelpShort
                | clap::ArgAction::HelpLong
                | clap::ArgAction::Version
        ) {
            continue;
        }
        let spec = arg_spec(cmd, arg, path_segments);
        // 位置参数没有长/短名；未 `build()` 的 clap 命令树不会预先填充 index，
        // 因此这里按声明顺序补上序号。
        if spec.index.is_some() || (spec.long.is_none() && spec.short.is_none()) {
            let mut spec = spec;
            spec.index = Some(positionals.len());
            positionals.push(spec);
        } else if spec.json_only {
            json_only_options.push(spec);
        } else if spec.hidden {
            hidden_options.push(spec);
        } else {
            options.push(spec);
        }
    }

    positionals.sort_by_key(|arg| arg.index);
    for (index, arg) in positionals.iter_mut().enumerate() {
        arg.index = Some(index);
    }
    (positionals, options, json_only_options, hidden_options)
}

fn arg_spec(cmd: &Command, arg: &Arg, path_segments: &[&str]) -> ArgSpec {
    let id = arg.get_id().to_string();
    let mut aliases = Vec::new();
    for alias in arg.get_all_aliases().unwrap_or_default() {
        aliases.push(format!("--{alias}"));
    }
    for alias in arg.get_all_short_aliases().unwrap_or_default() {
        aliases.push(format!("-{alias}"));
    }

    let conflicts = cmd
        .get_arg_conflicts_with(arg)
        .into_iter()
        .map(|other| {
            other
                .get_long()
                .map(|long| format!("--{long}"))
                .unwrap_or_else(|| other.get_id().to_string())
        })
        .collect::<BTreeSet<_>>();

    let defaults = arg
        .get_default_values()
        .iter()
        .map(|value| value.to_string_lossy().to_string())
        .filter(|value| value != "false")
        .collect::<Vec<_>>();

    let raw_possible_values = arg
        .get_possible_values()
        .into_iter()
        .filter(|value| !value.is_hide_set())
        .map(|value| value.get_name().to_string())
        .collect::<Vec<_>>();

    // clap 对 `bool` 字段会挂上 `{true, false}` 值解析器；文档层把它规范成
    // 纯开关（无取值、无枚举、无默认值），避免 `--developer <DEVELOPER>` 噪声。
    let boolean_switch = is_boolean_switch(&raw_possible_values);
    let possible_values = if boolean_switch {
        Vec::new()
    } else {
        raw_possible_values
    };
    let defaults = if boolean_switch {
        defaults
            .into_iter()
            .filter(|value| value == "true")
            .collect::<Vec<_>>()
    } else {
        defaults
    };

    let num_args = arg.get_num_args();
    let multiple = !boolean_switch
        && (num_args
            .map(|range| range.max_values() > 1)
            .unwrap_or(false)
            || matches!(arg.get_action(), ArgAction::Append | ArgAction::Count));

    let long = arg.get_long().map(|long| format!("--{long}"));
    // JSON 扩展层判定统一走 #323 的声明式注册表，路径使用主名（非别名）。
    let is_json_only = json_only::is_json_only(path_segments, &id);

    ArgSpec {
        id,
        long,
        short: arg.get_short().map(|short| format!("-{short}")),
        aliases,
        value_name: if boolean_switch {
            None
        } else {
            arg.get_value_names()
                .and_then(|names| names.first())
                .map(|name| name.to_string())
        },
        index: arg.get_index(),
        required: arg.is_required_set(),
        multiple,
        defaults,
        possible_values,
        conflicts_with: conflicts.into_iter().collect(),
        help: arg
            .get_help()
            .or_else(|| arg.get_long_help())
            .map(|help| help.to_string()),
        hidden: arg.is_hide_set(),
        json_only: is_json_only,
    }
}

fn derive_risk(
    path: &str,
    name: &str,
    long_flags: impl Iterator<Item = Option<String>>,
) -> RiskProfile {
    let flags = long_flags.flatten().collect::<BTreeSet<_>>();
    let supports_dry_run = flags.contains("--dry-run");
    let requires_confirmation = CONFIRMATION_FLAGS.iter().any(|flag| flags.contains(*flag));
    let verb = path
        .rsplit(' ')
        .next()
        .filter(|segment| !segment.is_empty())
        .unwrap_or(name);
    // #422：`conversation list` 默认先做一次轻量增量同步，会写本地 SQLite 状态。
    let mutates_state = MUTATING_VERBS.contains(&verb)
        || supports_dry_run
        || requires_confirmation
        || MUTATING_PATHS.contains(&path);

    RiskProfile {
        supports_dry_run,
        requires_confirmation,
        mutates_state,
    }
}

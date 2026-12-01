//! 语义增强层的二态渲染：紧凑 Markdown（人模式）与结构化命令树（JSON 模式）。

use std::io;

use serde_json::{json, Value};

use crate::render::core::{OutputContext, Renderable};

use super::spec::{clean_list_item, ArgSpec, CommandSpec};

/// `--help-all` 的渲染载体。
#[derive(Debug, Clone)]
pub struct HelpAllReport {
    /// 根命令 `aiwc`：L0 全景导航的数据源。
    pub root: CommandSpec,
    /// 被定位的域 / 子树；`None` 表示 L0。
    pub target: Option<CommandSpec>,
}

impl HelpAllReport {
    fn scope(&self) -> &'static str {
        if self.target.is_some() {
            "subtree"
        } else {
            "root"
        }
    }
}

impl Renderable for HelpAllReport {
    fn render_human(&self, w: &mut dyn io::Write, _ctx: &OutputContext) -> io::Result<()> {
        match &self.target {
            Some(target) => w.write_all(render_subtree(self, target).as_bytes()),
            None => w.write_all(render_root(self).as_bytes()),
        }
    }

    fn to_json_data(&self) -> Value {
        match &self.target {
            Some(target) => json!({
                "schema_version": 1,
                "scope": self.scope(),
                "path": target.path,
                "command": target.to_json(),
            }),
            None => json!({
                "schema_version": 1,
                "scope": self.scope(),
                "root": self.root.to_json(),
            }),
        }
    }
}

fn binary_name(root: &CommandSpec) -> String {
    root.name.clone()
}

/// L0 全景导航：全部顶层域、别名、简介与核心子命令概览。
fn render_root(report: &HelpAllReport) -> String {
    let root = &report.root;
    let mut out = String::new();

    out.push_str(&format!("# {} — command map\n\n", binary_name(root)));
    if let Some(about) = &root.about {
        out.push_str(about);
        out.push_str("\n\n");
    }

    out.push_str("Global options:\n");
    for arg in &root.options {
        out.push_str(&format!(
            "  `{}` — {}{}{}\n",
            arg.label(),
            help_of(arg),
            values_suffix(arg),
            defaults_suffix(arg)
        ));
    }
    for arg in &root.positionals {
        out.push_str(&format!("  `{}` — {}\n", arg.label(), help_of(arg)));
    }
    out.push('\n');

    out.push_str("Next:\n");
    let base = binary_name(root);
    out.push_str(&format!(
        "  `{base} <domain> --help-all` — expand a whole domain (compact Markdown)\n"
    ));
    out.push_str(&format!(
        "  `{base} <domain> --help-all --format json` — structured command tree metadata\n\n"
    ));

    out.push_str("| Domain | Aliases | Summary | Subcommands |\n");
    out.push_str("| --- | --- | --- | --- |\n");
    for domain in &root.subcommands {
        let aliases = if domain.aliases.is_empty() {
            "-".to_string()
        } else {
            domain
                .aliases
                .iter()
                .map(|alias| format!("`{alias}`"))
                .collect::<Vec<_>>()
                .join(", ")
        };
        let subs = if domain.subcommands.is_empty() {
            "(leaf)".to_string()
        } else {
            domain
                .subcommands
                .iter()
                .map(|sub| format!("`{}`", sub.name))
                .collect::<Vec<_>>()
                .join(", ")
        };
        out.push_str(&format!(
            "| `{}` | {} | {} | {} |\n",
            domain.name,
            aliases,
            escape_cell(domain.about.as_deref().unwrap_or("-")),
            subs
        ));
    }
    out.push('\n');
    out.push_str(&format!(
        "Total: {} domain(s). Expand a leaf command with `{} <domain> <sub> --help-all`.\n",
        root.subcommands.len(),
        binary_name(root)
    ));

    out
}

/// 域级 / 子树：递归展开该节点下全部叶子命令与参数细节（前序）。
fn render_subtree(report: &HelpAllReport, target: &CommandSpec) -> String {
    let mut out = String::new();
    out.push_str(&format!(
        "# {} {}\n\n",
        binary_name(&report.root),
        target.path
    ));

    if let Some(about) = &target.about {
        out.push_str(about);
        out.push_str("\n\n");
    }
    let aliases = if target.aliases.is_empty() {
        "none".to_string()
    } else {
        target
            .aliases
            .iter()
            .map(|alias| format!("`{alias}`"))
            .collect::<Vec<_>>()
            .join(", ")
    };
    out.push_str(&format!("Aliases: {aliases}\n"));
    out.push_str(&format!("Derived: {}\n", target.risk.summary()));
    out.push_str(&format!(
        "Scope: {} command(s) under this node.\n\n",
        target.flatten().len()
    ));

    for node in target.flatten() {
        push_node(&mut out, node, &report.root);
    }

    out
}

fn push_node(out: &mut String, node: &CommandSpec, root: &CommandSpec) {
    let label = if node.path.is_empty() {
        binary_name(root)
    } else {
        format!("{} {}", binary_name(root), node.path)
    };
    out.push_str(&format!("---\n\n## `{label}`\n\n"));
    if !node.aliases.is_empty() {
        out.push_str(&format!(
            "Aliases: {}\n",
            node.aliases
                .iter()
                .map(|alias| format!("`{alias}`"))
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    if let Some(about) = &node.about {
        out.push_str(&format!("{about}\n"));
    }
    out.push_str(&format!("Derived: {}\n", node.risk.summary()));

    if !node.positionals.is_empty() {
        out.push_str("\nPositionals:\n");
        for arg in &node.positionals {
            out.push_str(&format!(
                "  `{}{}` — {}\n",
                arg.label(),
                if arg.multiple { " (repeatable)" } else { "" },
                help_of(arg)
            ));
        }
    }

    if !node.options.is_empty() {
        out.push_str("\nHuman options:\n");
        for arg in &node.options {
            out.push_str(&format!("  `{}` — {}\n", arg.label(), help_of(arg)));
        }
    }

    if !node.json_only_options.is_empty() {
        out.push_str("\nJSON-mode Options (requires `--format json`):\n");
        for arg in &node.json_only_options {
            out.push_str(&format!(
                "  `{}` — {} · requires `--format json`\n",
                arg.label(),
                help_of(arg)
            ));
        }
    }

    if !node.hidden_options.is_empty() {
        out.push_str("\nHidden options (advanced, not in `--help`):\n");
        for arg in &node.hidden_options {
            out.push_str(&format!("  `{}` — {}\n", arg.label(), help_of(arg)));
        }
    }

    let all_args = node
        .positionals
        .iter()
        .chain(node.options.iter())
        .chain(node.json_only_options.iter())
        .chain(node.hidden_options.iter())
        .collect::<Vec<_>>();

    let defaults = all_args
        .iter()
        .filter(|arg| !arg.defaults.is_empty())
        .map(|arg| {
            format!(
                "`{}={}`",
                arg.long
                    .clone()
                    .or_else(|| arg.value_name.clone())
                    .unwrap_or_else(|| arg.id.clone()),
                arg.defaults.join("|")
            )
        })
        .collect::<Vec<_>>();
    if !defaults.is_empty() {
        out.push_str(&format!("\nDefaults: {}\n", defaults.join(" · ")));
    }

    let values = all_args
        .iter()
        .filter(|arg| !arg.possible_values.is_empty())
        .map(|arg| {
            format!(
                "`{}` ∈ {{{}}}",
                arg.long.clone().unwrap_or_else(|| arg.id.clone()),
                arg.possible_values.join(" | ")
            )
        })
        .collect::<Vec<_>>();
    if !values.is_empty() {
        out.push_str(&format!("\nValues: {}\n", values.join(" · ")));
    }

    let conflicts = all_args
        .iter()
        .filter(|arg| !arg.conflicts_with.is_empty())
        .map(|arg| {
            format!(
                "`{}` ⨯ {}",
                arg.long
                    .clone()
                    .unwrap_or_else(|| arg.value_name.clone().unwrap_or_default()),
                arg.conflicts_with
                    .iter()
                    .map(|other| format!("`{other}`"))
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        })
        .collect::<Vec<_>>();
    if !conflicts.is_empty() {
        out.push_str(&format!("\nConflicts: {}\n", conflicts.join(" · ")));
    }

    if let Some(affordance) = &node.affordance {
        out.push_str("\nAffordance:\n");
        push_indented(out, "Use this when", &affordance.use_this_when);
        push_indented(out, "Avoid when", &affordance.avoid_when);
        if !affordance.examples.is_empty() {
            out.push_str(&format!(
                "  Examples: {}\n",
                affordance
                    .examples
                    .iter()
                    .map(|example| format!("`{}`", clean_list_item(example)))
                    .collect::<Vec<_>>()
                    .join(" · ")
            ));
        }
        push_indented(out, "Risk", &affordance.risk);
        push_indented(out, "Output", &affordance.output);
        if !affordance.related_skills.is_empty() {
            out.push_str(&format!(
                "  Related skills: {}\n",
                affordance
                    .related_skills
                    .iter()
                    .map(|skill| format!("`{}`", clean_list_item(skill)))
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
    }

    if !node.subcommands.is_empty() {
        out.push_str(&format!(
            "\nSubcommands: {}\n",
            node.subcommands
                .iter()
                .map(|sub| format!("`{}`", sub.name))
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }

    out.push('\n');
}

fn push_indented(out: &mut String, title: &str, content: &str) {
    let trimmed = content.trim();
    if trimmed.is_empty() {
        return;
    }
    out.push_str(&format!("  {title}:\n"));
    for line in trimmed.lines() {
        let line = line.trim();
        if !line.is_empty() {
            out.push_str(&format!("    {line}\n"));
        }
    }
}

fn help_of(arg: &ArgSpec) -> String {
    arg.help
        .clone()
        .unwrap_or_else(|| "(undocumented)".to_string())
}

fn values_suffix(arg: &ArgSpec) -> String {
    if arg.possible_values.is_empty() {
        String::new()
    } else {
        format!(" (values: {})", arg.possible_values.join("|"))
    }
}

fn defaults_suffix(arg: &ArgSpec) -> String {
    if arg.defaults.is_empty() {
        String::new()
    } else {
        format!(" (default: {})", arg.defaults.join("|"))
    }
}

fn escape_cell(text: &str) -> String {
    text.replace('|', "\\|").replace('\n', " ")
}

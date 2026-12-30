use std::collections::{BTreeMap, BTreeSet};
use std::fs;

use syn::{Item, UseTree, Visibility};

use crate::violation::{RuleReport, RuleViolation};
use crate::workspace::{cfg_mentions_test, WorkspaceSnapshot};

pub const RULE_NAME: &str = "backend_root_layout";

const ASSET_CORE_LIB_REL: &str = "backend/asset_core/src/lib.rs";

pub const REQUIRED_KERNEL_MODULES: &[&str] = &[
    "contracts",
    "db",
    "events",
    "extensions",
    "host",
    "maintenance",
    "runtime",
    "tasks",
];

fn find_forbidden_backend_alias(tree: &UseTree, prefix: Option<&str>) -> Option<&'static str> {
    match tree {
        UseTree::Rename(rename) if rename.rename == "backend" => {
            if rename.ident == "self" && prefix.is_none() {
                Some("asset_core/src/lib.rs must not declare `pub use self as backend;`")
            } else if rename.ident == "asset_core" && prefix.is_none() {
                Some("asset_core/src/lib.rs must not alias `asset_core` as `backend`")
            } else {
                None
            }
        }
        UseTree::Group(group) => group
            .items
            .iter()
            .find_map(|item| find_forbidden_backend_alias(item, prefix)),
        UseTree::Path(path) => {
            let next_prefix = Some("path");
            find_forbidden_backend_alias(&path.tree, next_prefix)
        }
        _ => None,
    }
}

pub fn check_backend_root_layout(snapshot: &WorkspaceSnapshot) -> RuleReport {
    let mut violations = Vec::new();
    let Some(lib_file) = snapshot.get(ASSET_CORE_LIB_REL) else {
        violations.push(RuleViolation {
            rule: "backend-root-layout",
            file: ASSET_CORE_LIB_REL.to_string(),
            line: 1,
            message: format!("missing {ASSET_CORE_LIB_REL}"),
        });
        return RuleReport {
            scanned_files: 0,
            detail: Some(format!(
                "expected {} kernel modules",
                REQUIRED_KERNEL_MODULES.len()
            )),
            violations,
        };
    };

    let syntax = match lib_file.ast() {
        Ok(ast) => ast,
        Err(err) => {
            violations.push(RuleViolation {
                rule: "parse-error",
                file: ASSET_CORE_LIB_REL.to_string(),
                line: err.line,
                message: format!("failed to parse Rust file via syn: {}", err.message),
            });
            return RuleReport {
                scanned_files: 1,
                detail: None,
                violations,
            };
        }
    };

    let required: BTreeSet<&str> = REQUIRED_KERNEL_MODULES.iter().copied().collect();
    let mut declarations: Vec<(String, usize, bool)> = Vec::new();
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();

    for item in &syntax.items {
        match item {
            Item::Mod(module) => {
                let name = module.ident.to_string();
                let line = module.mod_token.span.start().line;
                let gated_by_test = cfg_mentions_test(&module.attrs);
                *counts.entry(name.clone()).or_insert(0) += 1;
                declarations.push((name, line, gated_by_test));
            }
            Item::Use(use_item) if matches!(use_item.vis, Visibility::Public(_)) => {
                if let Some(msg) = find_forbidden_backend_alias(&use_item.tree, None) {
                    violations.push(RuleViolation {
                        rule: "backend-root-layout",
                        file: ASSET_CORE_LIB_REL.to_string(),
                        line: use_item.use_token.span.start().line,
                        message: msg.to_string(),
                    });
                }
            }
            _ => {}
        }
    }

    for &module_name in REQUIRED_KERNEL_MODULES {
        let count = counts.get(module_name).copied().unwrap_or(0);
        if count != 1 {
            violations.push(RuleViolation {
                rule: "backend-root-layout",
                file: ASSET_CORE_LIB_REL.to_string(),
                line: 1,
                message: format!(
                    "asset_core/src/lib.rs must declare kernel module {module_name} exactly once (found {count})"
                ),
            });
            continue;
        }
        if let Some((_, line, true)) = declarations.iter().find(|(n, _, _)| n == module_name) {
            violations.push(RuleViolation {
                rule: "backend-root-layout",
                file: ASSET_CORE_LIB_REL.to_string(),
                line: *line,
                message: format!("kernel module {module_name} must not be gated by #[cfg(test)]"),
            });
        }
    }

    for (module_name, count) in &counts {
        if !required.contains(module_name.as_str()) {
            let line = declarations
                .iter()
                .find(|(n, _, _)| n == module_name)
                .map(|(_, line, _)| *line)
                .unwrap_or(1);
            violations.push(RuleViolation {
                rule: "backend-root-layout",
                file: ASSET_CORE_LIB_REL.to_string(),
                line,
                message: format!(
                    "unexpected asset_core root module declaration {module_name} ({count} occurrence(s))"
                ),
            });
        }
    }

    let asset_core_src = snapshot.repo_root.join("backend/asset_core/src");
    match fs::read_dir(&asset_core_src) {
        Ok(entries) => {
            let mut dir_names: Vec<String> = entries
                .filter_map(Result::ok)
                .filter(|entry| entry.path().is_dir())
                .map(|entry| entry.file_name().to_string_lossy().into_owned())
                .collect();
            dir_names.sort();
            let expected: Vec<String> = REQUIRED_KERNEL_MODULES
                .iter()
                .map(|s| (*s).to_string())
                .collect();
            if dir_names != expected {
                violations.push(RuleViolation {
                    rule: "backend-root-layout",
                    file: "backend/asset_core/src".to_string(),
                    line: 1,
                    message: format!(
                        "asset_core/src top-level directories must be exactly [{}], found [{}]",
                        expected.join(", "),
                        dir_names.join(", ")
                    ),
                });
            }
        }
        Err(err) => {
            violations.push(RuleViolation {
                rule: "backend-root-layout",
                file: "backend/asset_core/src".to_string(),
                line: 1,
                message: format!("cannot inspect backend/asset_core/src: {err}"),
            });
        }
    }

    RuleReport {
        scanned_files: 1,
        detail: Some(format!("{} kernel modules", REQUIRED_KERNEL_MODULES.len())),
        violations,
    }
}

#[cfg(test)]
#[path = "backend_root_layout_tests.rs"]
mod tests;

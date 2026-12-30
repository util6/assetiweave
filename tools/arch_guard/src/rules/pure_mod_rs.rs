use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use syn::spanned::Spanned;
use syn::{Item, Visibility};

use crate::violation::RuleViolation;
use crate::workspace::collect_mod_rs_files;

pub const RULE_NAME: &str = "pure_mod_rs";

/// Legacy `mod.rs` files that still contain item definitions (`fn`, `struct`,
/// `enum`, `trait`, `impl`, `const`, `static`, `type`, `macro_rules!`, or
/// inline `mod { ... }`). Ratchet: only shrink this list, never add entries.
pub const LEGACY_ITEM_MOD_RS_ALLOWLIST: &[&str] = &[
    "backend/agent_providers/src/account_import/adapters/cockpit_tools/mod.rs",
    "backend/agent_providers/src/account_import/mod.rs",
    "backend/ai_orchestration/src/capabilities/memory_cognition/mod.rs",
    "backend/ai_orchestration/src/cli_policy/mod.rs",
    "backend/asset_core/src/events/mod.rs",
    "backend/asset_core/src/extensions/mod.rs",
    "backend/asset_core/src/maintenance/backup/mod.rs",
    "backend/cli/src/args/mod.rs",
    "backend/cli/src/introspect/mod.rs",
    "backend/cli/src/render/mod.rs",
    "backend/cli/src/service/mod.rs",
    "backend/cli/src/view_models/mod.rs",
    "backend/conversations/src/adapters/runner/embedded_js/mod.rs",
    "backend/conversations/src/model/mod.rs",
    "backend/conversations/src/storage/three_tier/mod.rs",
    "backend/memory/src/model/mod.rs",
    "backend/skills/src/mounting/drivers/mod.rs",
    "desktop/src/adapters/cli_tools/mod.rs",
    "desktop/src/adapters/tauri/background_tasks/mod.rs",
];

/// Legacy `mod.rs` files that have no item definitions yet still hold private
/// `use` imports forwarded to submodules via `use super::*;`. Ratchet: only
/// shrink this list, never add entries.
pub const LEGACY_PRIVATE_USE_MOD_RS_ALLOWLIST: &[&str] = &[
    "backend/conversations/src/storage/conversation_repo/mod.rs",
    "backend/conversations/src/storage/web_record_repo/mod.rs",
];

#[derive(Debug, Default)]
pub struct PureModRsReport {
    pub scanned_files: usize,
    pub allowlisted_item_files: usize,
    pub allowlisted_private_use_files: usize,
    pub violations: Vec<RuleViolation>,
}

fn item_kind_name(item: &Item) -> &'static str {
    match item {
        Item::Const(_) => "const",
        Item::Enum(_) => "enum",
        Item::ExternCrate(_) => "extern crate",
        Item::Fn(_) => "fn",
        Item::ForeignMod(_) => "extern block",
        Item::Impl(_) => "impl",
        Item::Macro(_) => "macro",
        Item::Mod(m) if m.content.is_some() => "inline mod { ... }",
        Item::Mod(_) => "mod",
        Item::Static(_) => "static",
        Item::Struct(_) => "struct",
        Item::Trait(_) => "trait",
        Item::TraitAlias(_) => "trait alias",
        Item::Type(_) => "type",
        Item::Union(_) => "union",
        Item::Use(_) => "use",
        _ => "item",
    }
}

#[derive(Debug, Default)]
struct FileFindings {
    item_violations: Vec<(usize, &'static str)>,
    private_use_lines: Vec<usize>,
}

fn scan_mod_rs_source(source: &str) -> Result<FileFindings, syn::Error> {
    let syntax = syn::parse_file(source)?;
    let mut findings = FileFindings::default();

    for item in &syntax.items {
        match item {
            Item::Mod(module) if module.content.is_none() => {}
            Item::Use(use_item) => {
                if matches!(use_item.vis, Visibility::Inherited) {
                    findings
                        .private_use_lines
                        .push(use_item.span().start().line);
                }
            }
            other => {
                findings
                    .item_violations
                    .push((other.span().start().line, item_kind_name(other)));
            }
        }
    }

    Ok(findings)
}

pub fn check_pure_mod_rs_with_allowlists(
    repo_root: &Path,
    item_allowlist: &[&str],
    private_use_allowlist: &[&str],
    require_allowlist_tight: bool,
) -> PureModRsReport {
    let item_allow: BTreeSet<&str> = item_allowlist.iter().copied().collect();
    let private_use_allow: BTreeSet<&str> = private_use_allowlist.iter().copied().collect();

    let files = collect_mod_rs_files(repo_root);
    let mut seen_item_violations: BTreeSet<String> = BTreeSet::new();
    let mut seen_private_use_only: BTreeSet<String> = BTreeSet::new();
    let mut existing_files: BTreeSet<String> = BTreeSet::new();
    let mut report = PureModRsReport {
        scanned_files: files.len(),
        allowlisted_item_files: item_allow.len(),
        allowlisted_private_use_files: private_use_allow.len(),
        violations: Vec::new(),
    };

    for (rel_path, abs_path) in &files {
        existing_files.insert(rel_path.clone());
        let source = match fs::read_to_string(abs_path) {
            Ok(content) => content,
            Err(err) => {
                report.violations.push(RuleViolation {
                    rule: "parse-error",
                    file: rel_path.clone(),
                    line: 1,
                    message: format!("failed to read `{rel_path}`: {err}"),
                });
                continue;
            }
        };

        let findings = match scan_mod_rs_source(&source) {
            Ok(parsed) => parsed,
            Err(err) => {
                report.violations.push(RuleViolation {
                    rule: "parse-error",
                    file: rel_path.clone(),
                    line: err.span().start().line,
                    message: format!("failed to parse Rust file via syn: {err}"),
                });
                continue;
            }
        };

        let has_item_violation = !findings.item_violations.is_empty();
        let has_private_use = !findings.private_use_lines.is_empty();

        if has_item_violation {
            seen_item_violations.insert(rel_path.clone());
            if !item_allow.contains(rel_path.as_str()) {
                for (line, kind) in findings.item_violations {
                    report.violations.push(RuleViolation {
                        rule: "no-item-in-mod-rs",
                        file: rel_path.clone(),
                        line,
                        message: format!(
                            "`mod.rs` must be a pure barrel (only external `mod` declarations and `pub* use` re-exports), found `{kind}`; extract it into a semantic sibling `.rs` file and re-export via `pub use`"
                        ),
                    });
                }
            }
        } else if has_private_use {
            seen_private_use_only.insert(rel_path.clone());
            if !item_allow.contains(rel_path.as_str())
                && !private_use_allow.contains(rel_path.as_str())
            {
                for line in findings.private_use_lines {
                    report.violations.push(RuleViolation {
                        rule: "no-private-use-in-mod-rs",
                        file: rel_path.clone(),
                        line,
                        message: "private `use` is forbidden in `mod.rs`; move imports into the consuming submodule instead of forwarding them via `use super::*`".to_string(),
                    });
                }
            }
        }
    }

    if require_allowlist_tight {
        for entry in &item_allow {
            if !existing_files.contains(*entry) {
                report.violations.push(RuleViolation {
                    rule: "stale-mod-rs-allowlist",
                    file: (*entry).to_string(),
                    line: 1,
                    message: "allowlisted file no longer exists; remove it from LEGACY_ITEM_MOD_RS_ALLOWLIST in tools/arch_guard/src/rules/pure_mod_rs.rs".to_string(),
                });
            } else if !seen_item_violations.contains(*entry) {
                report.violations.push(RuleViolation {
                    rule: "stale-mod-rs-allowlist",
                    file: (*entry).to_string(),
                    line: 1,
                    message: "allowlisted file no longer has item definitions; remove it from LEGACY_ITEM_MOD_RS_ALLOWLIST in tools/arch_guard/src/rules/pure_mod_rs.rs".to_string(),
                });
            }
        }

        for entry in &private_use_allow {
            if item_allow.contains(*entry) {
                report.violations.push(RuleViolation {
                    rule: "stale-private-use-allowlist",
                    file: (*entry).to_string(),
                    line: 1,
                    message: "entry overlaps LEGACY_ITEM_MOD_RS_ALLOWLIST; keep it only in LEGACY_ITEM_MOD_RS_ALLOWLIST until items are extracted".to_string(),
                });
            } else if !existing_files.contains(*entry) {
                report.violations.push(RuleViolation {
                    rule: "stale-private-use-allowlist",
                    file: (*entry).to_string(),
                    line: 1,
                    message: "allowlisted file no longer exists; remove it from LEGACY_PRIVATE_USE_MOD_RS_ALLOWLIST in tools/arch_guard/src/rules/pure_mod_rs.rs".to_string(),
                });
            } else if !seen_private_use_only.contains(*entry) {
                report.violations.push(RuleViolation {
                    rule: "stale-private-use-allowlist",
                    file: (*entry).to_string(),
                    line: 1,
                    message: "allowlisted file no longer has private `use` statements; remove it from LEGACY_PRIVATE_USE_MOD_RS_ALLOWLIST in tools/arch_guard/src/rules/pure_mod_rs.rs".to_string(),
                });
            }
        }
    }

    report
}

pub fn check_pure_mod_rs(repo_root: &Path) -> PureModRsReport {
    check_pure_mod_rs_with_allowlists(
        repo_root,
        LEGACY_ITEM_MOD_RS_ALLOWLIST,
        LEGACY_PRIVATE_USE_MOD_RS_ALLOWLIST,
        true,
    )
}

#[cfg(test)]
#[path = "pure_mod_rs_tests.rs"]
mod tests;

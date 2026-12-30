use std::collections::BTreeSet;
use std::path::Path;

use syn::visit::{self, Visit};
use syn::{Attribute, Item, ItemMod, ItemUse, UseTree, Visibility};
use walkdir::WalkDir;

use crate::violation::{RuleReport, RuleViolation};
use crate::workspace::{has_exact_cfg_test_attr, to_posix_rel_path, WorkspaceSnapshot};

pub const RULE_NAME: &str = "crate_export_policy";

pub const SLICE_CRATES: &[&str] = &[
    "brand_icons",
    "skills",
    "accounts",
    "conversations",
    "conversation_search",
    "memory",
    "web_bridge",
    "ai_orchestration",
    "agent_engine",
    "agent_providers",
];

pub const RESERVED_TOP_LEVEL_MODULE_NAMES: &[&str] =
    &["core", "std", "alloc", "proc_macro", "test"];

pub const ALLOWED_ASSET_SERVICE_PUB_MODS: &[&str] = &[
    "agents",
    "workbench",
    "web_bridge",
    "ai_orchestration",
    "kernel",
    "memory",
    "brand_icons",
    "skills",
    "accounts",
    "conversations",
    "conversation_search",
];

pub const LEGACY_PRELUDE_ALLOWLIST: &[&str] = &[];

pub const HORIZONTAL_LAYER_DIR_NAMES: &[&str] = &[
    "application",
    "domain",
    "infrastructure",
    "infra",
    "store",
    "service",
];

fn use_tree_has_glob(tree: &UseTree) -> bool {
    match tree {
        UseTree::Glob(_) => true,
        UseTree::Path(path) => use_tree_has_glob(&path.tree),
        UseTree::Group(group) => group.items.iter().any(use_tree_has_glob),
        UseTree::Name(_) | UseTree::Rename(_) => false,
    }
}

fn is_cfg_any_test_and_test_support(attrs: &[Attribute]) -> bool {
    attrs.iter().any(|attr| {
        if !attr.path().is_ident("cfg") {
            return false;
        }
        let mut is_any = false;
        let mut has_test = false;
        let mut has_test_support = false;
        let parsed = attr.parse_nested_meta(|meta| {
            if meta.path.is_ident("any") {
                is_any = true;
                meta.parse_nested_meta(|inner| {
                    if inner.path.is_ident("test") {
                        has_test = true;
                    } else if inner.path.is_ident("feature") {
                        let value: syn::LitStr = inner.value()?.parse()?;
                        if value.value() == "test-support" {
                            has_test_support = true;
                        }
                    }
                    Ok(())
                })?;
            }
            Ok(())
        });
        parsed.is_ok() && is_any && has_test && has_test_support
    })
}

struct WildcardReexportVisitor<'a> {
    rel_path: &'a str,
    raw_lines: Vec<&'a str>,
    violations: &'a mut Vec<RuleViolation>,
}

impl<'ast> Visit<'ast> for WildcardReexportVisitor<'_> {
    fn visit_item_mod(&mut self, node: &'ast ItemMod) {
        if has_exact_cfg_test_attr(&node.attrs) {
            return;
        }
        visit::visit_item_mod(self, node);
    }

    fn visit_item_use(&mut self, node: &'ast ItemUse) {
        if matches!(node.vis, Visibility::Inherited) || !use_tree_has_glob(&node.tree) {
            return;
        }
        let line = node.use_token.span.start().line;
        let snippet = self
            .raw_lines
            .get(line.saturating_sub(1))
            .map(|s| s.trim())
            .unwrap_or("pub use ...::*;");
        self.violations.push(RuleViolation {
            rule: "no-root-wildcard-reexport",
            file: self.rel_path.to_string(),
            line,
            message: format!(
                "{}:{}: wildcard re-export `{snippet}` is forbidden; use explicit curated `pub use` items instead (ADR-0029 §3)",
                self.rel_path, line
            ),
        });
    }
}

fn check_wildcard_reexports(
    syntax: &syn::File,
    raw: &str,
    rel_path: &str,
    violations: &mut Vec<RuleViolation>,
) {
    let mut visitor = WildcardReexportVisitor {
        rel_path,
        raw_lines: raw.lines().collect(),
        violations,
    };
    visitor.visit_file(syntax);
}

fn check_top_level_pub_mods(
    syntax: &syn::File,
    rel_path: &str,
    allowed_names: &BTreeSet<&str>,
    allow_gated_test_support: bool,
    violations: &mut Vec<RuleViolation>,
) {
    for item in &syntax.items {
        let Item::Mod(module) = item else {
            continue;
        };
        if !matches!(module.vis, Visibility::Public(_)) {
            continue;
        }
        let mod_name = module.ident.to_string();
        if allowed_names.contains(mod_name.as_str()) {
            continue;
        }
        if allow_gated_test_support
            && mod_name == "test_support"
            && is_cfg_any_test_and_test_support(&module.attrs)
        {
            continue;
        }
        let line = module.mod_token.span.start().line;
        let allowed_hint = if allowed_names.is_empty() {
            "keep submodules private (`mod ...;`) and re-export curated symbols via explicit `pub use`".to_string()
        } else {
            let mut sorted: Vec<&str> = allowed_names.iter().copied().collect();
            sorted.sort();
            format!(
                "only allowlisted namespaces [{}] may be `pub mod`",
                sorted.join(", ")
            )
        };
        violations.push(RuleViolation {
            rule: "no-public-slice-submodule",
            file: rel_path.to_string(),
            line,
            message: format!(
                "{rel_path}:{line}: public submodule `pub mod {mod_name}` is forbidden; {allowed_hint} (ADR-0029 §3)"
            ),
        });
    }
}

fn check_horizontal_layer_dirs(repo_root: &Path, violations: &mut Vec<RuleViolation>) {
    let layer_set: BTreeSet<&str> = HORIZONTAL_LAYER_DIR_NAMES.iter().copied().collect();
    let mut hits: Vec<(String, String, String)> = Vec::new();

    for &slice_name in SLICE_CRATES {
        let src_dir = repo_root.join("backend").join(slice_name).join("src");
        if !src_dir.is_dir() {
            continue;
        }
        let mut iter = WalkDir::new(&src_dir).into_iter();
        while let Some(entry_res) = iter.next() {
            let Ok(entry) = entry_res else {
                continue;
            };
            if entry.depth() == 0 || !entry.file_type().is_dir() {
                continue;
            }
            let dir_name = entry.file_name().to_string_lossy();
            if layer_set.contains(dir_name.as_ref()) {
                let rel_path = to_posix_rel_path(repo_root, entry.path());
                hits.push((rel_path, slice_name.to_string(), dir_name.into_owned()));
                // Match legacy guard: stop descending into a flagged horizontal layer directory.
                iter.skip_current_dir();
            }
        }
    }

    hits.sort_by(|left, right| left.0.cmp(&right.0));
    for (rel_path, slice_name, layer) in hits {
        violations.push(RuleViolation {
            rule: "no-horizontal-layer-dirs",
            file: rel_path.clone(),
            line: 1,
            message: format!(
                "{rel_path}: vertical slice `{slice_name}` must not rebuild horizontal `{layer}/` layer directory (keep capability submodules and `service.rs` single files instead; ADR-0029)"
            ),
        });
    }
}

fn is_crate_root_prelude(rel_path: &str) -> bool {
    let parts: Vec<&str> = rel_path.split('/').collect();
    parts.len() == 4 && parts[0] == "backend" && parts[2] == "src" && parts[3] == "prelude.rs"
}

fn is_entry_file_for_reserved_mod_check(rel_path: &str) -> bool {
    let parts: Vec<&str> = rel_path.split('/').collect();
    matches!(
        parts.as_slice(),
        ["backend", _, "src", "lib.rs" | "main.rs"] | ["desktop", "src", "lib.rs" | "main.rs"]
    )
}

pub fn check_crate_export_policy_in_snapshot(
    snapshot: &WorkspaceSnapshot,
    prelude_allowlist: &[&str],
    require_legacy_allowlist_exists: bool,
) -> RuleReport {
    let mut violations = Vec::new();
    let mut scanned_files = 0;
    let empty_allowed: BTreeSet<&str> = BTreeSet::new();
    let asset_service_allowed: BTreeSet<&str> =
        ALLOWED_ASSET_SERVICE_PUB_MODS.iter().copied().collect();
    let reserved_names: BTreeSet<&str> = RESERVED_TOP_LEVEL_MODULE_NAMES.iter().copied().collect();

    // 1. Slice crates `src/lib.rs`
    for &crate_name in SLICE_CRATES {
        let rel_path = format!("backend/{crate_name}/src/lib.rs");
        let Some(file) = snapshot.get(&rel_path) else {
            continue;
        };
        scanned_files += 1;
        match file.ast() {
            Ok(syntax) => {
                check_wildcard_reexports(syntax, &file.raw, &file.rel_path, &mut violations);
                check_top_level_pub_mods(
                    syntax,
                    &file.rel_path,
                    &empty_allowed,
                    true,
                    &mut violations,
                );
            }
            Err(err) => violations.push(RuleViolation {
                rule: "parse-error",
                file: file.rel_path.clone(),
                line: err.line,
                message: format!("failed to parse Rust file via syn: {}", err.message),
            }),
        }
    }

    // 1b. Slice crates must not rebuild horizontal layer directories
    check_horizontal_layer_dirs(&snapshot.repo_root, &mut violations);

    // 2. asset_service composition root
    let asset_service_checks: [(&str, &BTreeSet<&str>); 3] = [
        ("backend/asset_service/src/lib.rs", &asset_service_allowed),
        ("backend/asset_service/src/agents/mod.rs", &empty_allowed),
        ("backend/asset_service/src/workbench/mod.rs", &empty_allowed),
    ];
    for (rel_path, allowed_names) in asset_service_checks {
        let Some(file) = snapshot.get(rel_path) else {
            continue;
        };
        scanned_files += 1;
        match file.ast() {
            Ok(syntax) => {
                check_wildcard_reexports(syntax, &file.raw, &file.rel_path, &mut violations);
                check_top_level_pub_mods(
                    syntax,
                    &file.rel_path,
                    allowed_names,
                    false,
                    &mut violations,
                );
            }
            Err(err) => violations.push(RuleViolation {
                rule: "parse-error",
                file: file.rel_path.clone(),
                line: err.line,
                message: format!("failed to parse Rust file via syn: {}", err.message),
            }),
        }
    }

    // 3. prelude.rs ratchet across backend crates (excluding `target` and `tests` dirs)
    let prelude_allow: BTreeSet<&str> = prelude_allowlist.iter().copied().collect();
    for file in &snapshot.rust_files {
        if !file.rel_path.starts_with("backend/") || file.file_name() != "prelude.rs" {
            continue;
        }
        let segments: Vec<&str> = file.rel_path.split('/').collect();
        if segments.contains(&"tests") || segments.contains(&"target") {
            continue;
        }
        if is_crate_root_prelude(&file.rel_path) || !prelude_allow.contains(file.rel_path.as_str())
        {
            violations.push(RuleViolation {
                rule: "no-new-prelude-file",
                file: file.rel_path.clone(),
                line: 1,
                message: format!(
                    "{}: new `prelude.rs` is forbidden (ADR-0029 §3); import required symbols explicitly instead",
                    file.rel_path
                ),
            });
        }
    }
    if require_legacy_allowlist_exists {
        for &rel_path in prelude_allowlist {
            if !snapshot.repo_root.join(rel_path).exists() {
                violations.push(RuleViolation {
                    rule: "stale-prelude-allowlist",
                    file: rel_path.to_string(),
                    line: 1,
                    message: format!(
                        "{rel_path}: legacy prelude allowlist entry no longer exists; tighten LEGACY_PRELUDE_ALLOWLIST in tools/arch_guard/src/rules/crate_export_policy.rs"
                    ),
                });
            }
        }
    }

    // 4. Reserved top-level module names across backend/*/src/{lib,main}.rs and desktop/src/{lib,main}.rs
    for file in &snapshot.rust_files {
        if !is_entry_file_for_reserved_mod_check(&file.rel_path) {
            continue;
        }
        scanned_files += 1;
        let syntax = match file.ast() {
            Ok(ast) => ast,
            Err(err) => {
                violations.push(RuleViolation {
                    rule: "parse-error",
                    file: file.rel_path.clone(),
                    line: err.line,
                    message: format!("failed to parse Rust file via syn: {}", err.message),
                });
                continue;
            }
        };
        for item in &syntax.items {
            let Item::Mod(module) = item else {
                continue;
            };
            let mod_name = module.ident.to_string();
            if !reserved_names.contains(mod_name.as_str()) {
                continue;
            }
            let line = module.mod_token.span.start().line;
            violations.push(RuleViolation {
                rule: "no-reserved-top-level-module",
                file: file.rel_path.clone(),
                line,
                message: format!(
                    "{}:{}: top-level module `mod {mod_name}` uses a reserved Rust name [{}] (ADR-0029 §2)",
                    file.rel_path,
                    line,
                    RESERVED_TOP_LEVEL_MODULE_NAMES.join(", ")
                ),
            });
        }
    }

    RuleReport {
        scanned_files,
        detail: Some(format!(
            "{} slice crates, prelude allowlist: {}",
            SLICE_CRATES.len(),
            prelude_allowlist.len()
        )),
        violations,
    }
}

pub fn check_crate_export_policy(snapshot: &WorkspaceSnapshot) -> RuleReport {
    check_crate_export_policy_in_snapshot(snapshot, LEGACY_PRELUDE_ALLOWLIST, true)
}

#[cfg(test)]
#[path = "crate_export_policy_tests.rs"]
mod tests;

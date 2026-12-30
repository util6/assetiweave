use std::collections::BTreeSet;

use syn::visit::{self, Visit};
use syn::{Attribute, ItemFn, ItemMod};

use crate::violation::{RuleReport, RuleViolation};
use crate::workspace::{has_exact_cfg_test_attr, WorkspaceSnapshot};

pub const RULE_NAME: &str = "rust_test_org";

/// Ratchet locked at zero: no unmirrored `tests.rs` allowed anywhere under
/// `backend/*/src/**`, `desktop/src/**`, or `tools/*/src/**`.
pub const LEGACY_UNMIRRORED_TESTS_RS_ALLOWLIST: &[&str] = &[];

fn is_test_fn_attr(attr: &Attribute) -> bool {
    let path = attr.path();
    if path.is_ident("test") {
        return true;
    }
    let segments: Vec<String> = path
        .segments
        .iter()
        .map(|seg| seg.ident.to_string())
        .collect();
    matches!(
        segments.as_slice(),
        [prefix, last] if prefix == "tokio" && last == "test"
    )
}

struct ContainsTestFnVisitor {
    found: bool,
}

impl<'ast> Visit<'ast> for ContainsTestFnVisitor {
    fn visit_item_fn(&mut self, node: &'ast ItemFn) {
        if self.found {
            return;
        }
        if node.attrs.iter().any(is_test_fn_attr) {
            self.found = true;
            return;
        }
        visit::visit_item_fn(self, node);
    }
}

fn mod_body_contains_test_fn(items: &[syn::Item]) -> bool {
    let mut visitor = ContainsTestFnVisitor { found: false };
    for item in items {
        visitor.visit_item(item);
        if visitor.found {
            return true;
        }
    }
    false
}

fn suggested_mirrored_test_file(rel_path: &str) -> String {
    let file_name = rel_path.rsplit('/').next().unwrap_or(rel_path);
    let stem = file_name.strip_suffix(".rs").unwrap_or(file_name);
    if stem == "mod" {
        let dir_name = rel_path.rsplit('/').nth(1).unwrap_or("module");
        format!("{dir_name}_tests.rs")
    } else {
        format!("{stem}_tests.rs")
    }
}

fn is_skipped_test_support_path(rel_path: &str) -> bool {
    if rel_path.ends_with("_tests.rs") {
        return true;
    }
    let file_name = rel_path.rsplit('/').next().unwrap_or(rel_path);
    (file_name.starts_with("test_support") || file_name.starts_with("test_harness"))
        && file_name.ends_with(".rs")
}

struct InlineUnitTestVisitor<'a> {
    rel_path: &'a str,
    violations: &'a mut Vec<RuleViolation>,
}

impl<'ast> Visit<'ast> for InlineUnitTestVisitor<'_> {
    fn visit_item_mod(&mut self, node: &'ast ItemMod) {
        if let Some((_, items)) = &node.content {
            if has_exact_cfg_test_attr(&node.attrs) {
                if mod_body_contains_test_fn(items) {
                    let line = node
                        .attrs
                        .iter()
                        .find(|attr| attr.path().is_ident("cfg"))
                        .map(|attr| attr.pound_token.span.start().line)
                        .unwrap_or_else(|| node.mod_token.span.start().line);
                    let target_file = suggested_mirrored_test_file(self.rel_path);
                    let mod_name = &node.ident;
                    self.violations.push(RuleViolation {
                        rule: "no-inline-unit-tests",
                        file: self.rel_path.to_string(),
                        line,
                        message: format!(
                            "{}:{}: inline `#[cfg(test)] mod {mod_name} {{ ... }}` with test functions is forbidden; extract it to sibling `{target_file}` and mount via `#[cfg(test)] #[path = \"{target_file}\"] mod tests;` (AGENTS.md §4)",
                            self.rel_path, line
                        ),
                    });
                }
                return;
            }
        }
        visit::visit_item_mod(self, node);
    }
}

pub fn scan_inline_unit_tests_in_ast(syntax: &syn::File, rel_path: &str) -> Vec<RuleViolation> {
    let mut violations = Vec::new();
    let mut visitor = InlineUnitTestVisitor {
        rel_path,
        violations: &mut violations,
    };
    visitor.visit_file(syntax);
    violations
}

pub fn check_rust_test_org_in_snapshot(
    snapshot: &WorkspaceSnapshot,
    unmirrored_allowlist: &[&str],
    require_allowlist_exists: bool,
) -> RuleReport {
    let allow_set: BTreeSet<&str> = unmirrored_allowlist.iter().copied().collect();
    let mut violations = Vec::new();
    let mut scanned_files = 0;

    for file in &snapshot.rust_files {
        if file.file_name() == "tests.rs" {
            if !allow_set.contains(file.rel_path.as_str()) {
                let dir_name = file.rel_path.rsplit('/').nth(1).unwrap_or("module");
                violations.push(RuleViolation {
                    rule: "no-new-unmirrored-tests-rs",
                    file: file.rel_path.clone(),
                    line: 1,
                    message: format!(
                        "{}: new `tests.rs` is forbidden; rename to `{dir_name}_tests.rs` to mirror its directory module (AGENTS.md §4)",
                        file.rel_path
                    ),
                });
            }
            continue;
        }

        if is_skipped_test_support_path(&file.rel_path) || file.is_test_only {
            continue;
        }

        scanned_files += 1;
        match file.ast() {
            Ok(syntax) => violations.extend(scan_inline_unit_tests_in_ast(syntax, &file.rel_path)),
            Err(err) => violations.push(RuleViolation {
                rule: "parse-error",
                file: file.rel_path.clone(),
                line: err.line,
                message: format!("failed to parse Rust file via syn: {}", err.message),
            }),
        }
    }

    if require_allowlist_exists {
        for &rel_path in unmirrored_allowlist {
            if !snapshot.repo_root.join(rel_path).exists() {
                violations.push(RuleViolation {
                    rule: "stale-unmirrored-tests-allowlist",
                    file: rel_path.to_string(),
                    line: 1,
                    message: format!(
                        "{rel_path}: legacy `tests.rs` allowlist entry no longer exists; tighten LEGACY_UNMIRRORED_TESTS_RS_ALLOWLIST in tools/arch_guard/src/rules/rust_test_org.rs"
                    ),
                });
            }
        }
    }

    RuleReport {
        scanned_files,
        detail: Some(format!(
            "unmirrored tests.rs allowlist: {}",
            unmirrored_allowlist.len()
        )),
        violations,
    }
}

pub fn check_rust_test_org(snapshot: &WorkspaceSnapshot) -> RuleReport {
    check_rust_test_org_in_snapshot(snapshot, LEGACY_UNMIRRORED_TESTS_RS_ALLOWLIST, true)
}

#[cfg(test)]
#[path = "rust_test_org_tests.rs"]
mod tests;

use syn::visit::{self, Visit};
use syn::{Expr, ExprBlock, ExprCall, ImplItemFn, ItemFn, ItemImpl, ItemMod, TraitItemFn};

use crate::violation::{RuleReport, RuleViolation};
use crate::workspace::{has_exact_cfg_test_attr, WorkspaceSnapshot};

pub const RULE_NAME: &str = "host_fs_guard";

pub const HOST_FS_GUARD_SCOPES: &[&str] = &[
    "backend/asset_core/src/host/",
    "backend/skills/src/mounting/",
];

const FS_MUTATION_OPS: &[&str] = &[
    "write",
    "create_dir",
    "create_dir_all",
    "remove_file",
    "remove_dir",
    "remove_dir_all",
    "rename",
    "hard_link",
    "copy",
];

fn is_in_scope(rel_path: &str) -> bool {
    HOST_FS_GUARD_SCOPES
        .iter()
        .any(|prefix| rel_path.starts_with(prefix))
}

fn is_non_production_path(rel_path: &str) -> bool {
    if rel_path.contains("/tests/")
        || rel_path.ends_with("_tests.rs")
        || rel_path.ends_with("/tests.rs")
    {
        return true;
    }
    let file_name = rel_path.rsplit('/').next().unwrap_or(rel_path);
    file_name.ends_with(".rs")
        && (file_name.contains("test_support") || file_name.contains("test_harness"))
}

fn unwrap_expr_parens(mut expr: &Expr) -> &Expr {
    loop {
        match expr {
            Expr::Paren(inner) => expr = &inner.expr,
            Expr::Group(inner) => expr = &inner.expr,
            _ => return expr,
        }
    }
}

fn classify_fs_mutation_call(path: &syn::Path) -> Option<String> {
    let segs: Vec<String> = path
        .segments
        .iter()
        .map(|seg| seg.ident.to_string())
        .collect();
    let refs: Vec<&str> = segs.iter().map(String::as_str).collect();
    match refs.as_slice() {
        ["fs", op] if FS_MUTATION_OPS.contains(op) => Some(format!("fs::{op}(")),
        ["std" | "tokio", "fs", op] if FS_MUTATION_OPS.contains(op) => {
            Some(format!("{}::fs::{op}(", refs[0]))
        }
        ["OpenOptions", "new"]
        | ["fs", "OpenOptions", "new"]
        | ["std" | "tokio", "fs", "OpenOptions", "new"] => Some(format!("{}(", segs.join("::"))),
        ["File", "create"]
        | ["fs", "File", "create"]
        | ["std" | "tokio", "fs", "File", "create"] => Some(format!("{}(", segs.join("::"))),
        _ => None,
    }
}

struct HostFsGuardVisitor {
    mutations: Vec<(usize, String)>,
    has_isolation_guard: bool,
}

impl<'ast> Visit<'ast> for HostFsGuardVisitor {
    fn visit_item_mod(&mut self, node: &'ast ItemMod) {
        if has_exact_cfg_test_attr(&node.attrs) {
            return;
        }
        visit::visit_item_mod(self, node);
    }

    fn visit_item_impl(&mut self, node: &'ast ItemImpl) {
        if has_exact_cfg_test_attr(&node.attrs) {
            return;
        }
        visit::visit_item_impl(self, node);
    }

    fn visit_item_fn(&mut self, node: &'ast ItemFn) {
        if has_exact_cfg_test_attr(&node.attrs) {
            return;
        }
        visit::visit_item_fn(self, node);
    }

    fn visit_impl_item_fn(&mut self, node: &'ast ImplItemFn) {
        if has_exact_cfg_test_attr(&node.attrs) {
            return;
        }
        visit::visit_impl_item_fn(self, node);
    }

    fn visit_trait_item_fn(&mut self, node: &'ast TraitItemFn) {
        if has_exact_cfg_test_attr(&node.attrs) {
            return;
        }
        visit::visit_trait_item_fn(self, node);
    }

    fn visit_expr_block(&mut self, node: &'ast ExprBlock) {
        if has_exact_cfg_test_attr(&node.attrs) {
            return;
        }
        visit::visit_expr_block(self, node);
    }

    fn visit_expr_call(&mut self, node: &'ast ExprCall) {
        if let Expr::Path(expr_path) = unwrap_expr_parens(&node.func) {
            if expr_path
                .path
                .segments
                .last()
                .is_some_and(|seg| seg.ident == "ensure_test_filesystem_mutation_isolated")
            {
                self.has_isolation_guard = true;
            } else if let Some(snippet) = classify_fs_mutation_call(&expr_path.path) {
                let line = expr_path
                    .path
                    .segments
                    .last()
                    .map(|seg| seg.ident.span().start().line)
                    .unwrap_or(1);
                self.mutations.push((line, snippet));
            }
        }
        visit::visit_expr_call(self, node);
    }
}

pub fn scan_host_fs_guard_in_ast(syntax: &syn::File, rel_path: &str) -> Vec<RuleViolation> {
    let mut visitor = HostFsGuardVisitor {
        mutations: Vec::new(),
        has_isolation_guard: false,
    };
    visitor.visit_file(syntax);

    if visitor.mutations.is_empty() || visitor.has_isolation_guard {
        return Vec::new();
    }

    let (first_line, first_snippet) = &visitor.mutations[0];
    let count = visitor.mutations.len();
    vec![RuleViolation {
        rule: "host-fs-mutation-guard",
        file: rel_path.to_string(),
        line: *first_line,
        message: format!(
            "{rel_path}:{first_line}: found {count} filesystem mutation call(s) (first: `{first_snippet}`) without `ensure_test_filesystem_mutation_isolated`. Call asset_core::runtime::config::ensure_test_filesystem_mutation_isolated(path, \"<op>\") before mutating the host filesystem (agent-docs/governance/testing.md §4)"
        ),
    }]
}

pub fn check_host_fs_guard(snapshot: &WorkspaceSnapshot) -> RuleReport {
    let mut violations = Vec::new();
    let mut scanned_files = 0;

    for file in &snapshot.rust_files {
        if !is_in_scope(&file.rel_path)
            || is_non_production_path(&file.rel_path)
            || file.is_test_only
        {
            continue;
        }
        scanned_files += 1;
        match file.ast() {
            Ok(syntax) => violations.extend(scan_host_fs_guard_in_ast(syntax, &file.rel_path)),
            Err(err) => violations.push(RuleViolation {
                rule: "parse-error",
                file: file.rel_path.clone(),
                line: err.line,
                message: format!("failed to parse Rust file via syn: {}", err.message),
            }),
        }
    }

    RuleReport {
        scanned_files,
        detail: None,
        violations,
    }
}

#[cfg(test)]
#[path = "host_fs_guard_tests.rs"]
mod tests;

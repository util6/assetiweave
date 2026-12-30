use syn::visit::{self, Visit};
use syn::{
    Expr, ExprAsync, ExprBlock, ExprCall, ExprClosure, ExprMethodCall, ImplItemFn, ItemFn,
    ItemImpl, ItemMod, TraitItemFn,
};

use crate::violation::{RuleReport, RuleViolation};
use crate::workspace::{has_exact_cfg_test_attr, WorkspaceSnapshot};

pub const RULE_NAME: &str = "no_async_blocking_fs";

const TARGET_FILES: &[&str] = &["backend/skills/src/ports.rs"];
const TARGET_DIR_PREFIXES: &[&str] = &[
    "backend/conversations/src/records/",
    "backend/conversations/src/storage/",
];

fn is_target_path(rel_path: &str) -> bool {
    if TARGET_FILES.contains(&rel_path) {
        return true;
    }
    TARGET_DIR_PREFIXES
        .iter()
        .any(|prefix| rel_path.starts_with(prefix))
}

fn is_ignored_rust_path(rel_path: &str) -> bool {
    if rel_path.ends_with("_tests.rs") || rel_path.contains("/tests/") {
        return true;
    }
    let file_name = rel_path.rsplit('/').next().unwrap_or(rel_path);
    (file_name.starts_with("test_support") || file_name.starts_with("test_harness"))
        && file_name.ends_with(".rs")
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

fn path_segments(path: &syn::Path) -> Vec<String> {
    path.segments
        .iter()
        .map(|seg| seg.ident.to_string())
        .collect()
}

fn classify_blocking_fs_path(path: &syn::Path) -> Option<String> {
    let segs = path_segments(path);
    if let Some(last) = segs.last() {
        if last == "resolve_real_path_lossy" || last == "resolve_skill_invocation" {
            return Some(last.clone());
        }
    }
    match segs.as_slice() {
        [fs_mod, func] if fs_mod == "fs" && func == "canonicalize" => {
            Some("fs::canonicalize".to_string())
        }
        [prefix @ .., fs_mod, func]
            if fs_mod == "fs"
                && func == "canonicalize"
                && prefix.last().map(String::as_str) != Some("tokio") =>
        {
            Some(segs.join("::"))
        }
        _ => None,
    }
}

struct AsyncBlockingFsVisitor<'a> {
    rel_path: &'a str,
    async_depth: usize,
    spawn_blocking_depth: usize,
    violations: &'a mut Vec<RuleViolation>,
}

impl AsyncBlockingFsVisitor<'_> {
    fn in_forbidden_async_context(&self) -> bool {
        self.async_depth > 0 && self.spawn_blocking_depth == 0
    }

    fn record_violation(&mut self, line: usize, call_label: &str) {
        self.violations.push(RuleViolation {
            rule: "async-blocking-fs",
            file: self.rel_path.to_string(),
            line,
            message: format!(
                "{}:{}: blocking call `{call_label}` inside async context; move path canonicalization/resolution into `tokio::task::spawn_blocking` (e.g. `resolve_unique_raw_paths_blocking` + `resolve_skill_invocation_with_path`)",
                self.rel_path, line
            ),
        });
    }

    fn visit_spawn_blocking_args(
        &mut self,
        args: &syn::punctuated::Punctuated<Expr, syn::token::Comma>,
    ) {
        for arg in args {
            if let Expr::Closure(closure) = unwrap_expr_parens(arg) {
                self.spawn_blocking_depth += 1;
                self.visit_expr(&closure.body);
                self.spawn_blocking_depth -= 1;
            } else {
                self.visit_expr(arg);
            }
        }
    }
}

impl<'ast> Visit<'ast> for AsyncBlockingFsVisitor<'_> {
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
        if node.sig.asyncness.is_some() {
            self.async_depth += 1;
            self.visit_block(&node.block);
            self.async_depth -= 1;
        } else {
            self.visit_block(&node.block);
        }
    }

    fn visit_impl_item_fn(&mut self, node: &'ast ImplItemFn) {
        if has_exact_cfg_test_attr(&node.attrs) {
            return;
        }
        if node.sig.asyncness.is_some() {
            self.async_depth += 1;
            self.visit_block(&node.block);
            self.async_depth -= 1;
        } else {
            self.visit_block(&node.block);
        }
    }

    fn visit_trait_item_fn(&mut self, node: &'ast TraitItemFn) {
        if has_exact_cfg_test_attr(&node.attrs) {
            return;
        }
        if let Some(default_block) = &node.default {
            if node.sig.asyncness.is_some() {
                self.async_depth += 1;
                self.visit_block(default_block);
                self.async_depth -= 1;
            } else {
                self.visit_block(default_block);
            }
        }
    }

    fn visit_expr_block(&mut self, node: &'ast ExprBlock) {
        if has_exact_cfg_test_attr(&node.attrs) {
            return;
        }
        visit::visit_expr_block(self, node);
    }

    fn visit_expr_async(&mut self, node: &'ast ExprAsync) {
        self.async_depth += 1;
        visit::visit_expr_async(self, node);
        self.async_depth -= 1;
    }

    fn visit_expr_closure(&mut self, node: &'ast ExprClosure) {
        if node.asyncness.is_some() {
            self.async_depth += 1;
            self.visit_expr(&node.body);
            self.async_depth -= 1;
        } else {
            self.visit_expr(&node.body);
        }
    }

    fn visit_expr_call(&mut self, node: &'ast ExprCall) {
        if let Expr::Path(expr_path) = unwrap_expr_parens(&node.func) {
            if expr_path
                .path
                .segments
                .last()
                .is_some_and(|seg| seg.ident == "spawn_blocking")
            {
                self.visit_spawn_blocking_args(&node.args);
                return;
            }
            if self.in_forbidden_async_context() {
                if let Some(label) = classify_blocking_fs_path(&expr_path.path) {
                    let line = expr_path
                        .path
                        .segments
                        .last()
                        .map(|seg| seg.ident.span().start().line)
                        .unwrap_or(1);
                    self.record_violation(line, &label);
                }
            }
        }
        visit::visit_expr_call(self, node);
    }

    fn visit_expr_method_call(&mut self, node: &'ast ExprMethodCall) {
        self.visit_expr(&node.receiver);
        let method_name = node.method.to_string();
        if method_name == "spawn_blocking" {
            self.visit_spawn_blocking_args(&node.args);
            return;
        }
        if self.in_forbidden_async_context()
            && (method_name == "resolve_skill_invocation"
                || method_name == "resolve_real_path_lossy")
        {
            self.record_violation(node.method.span().start().line, &method_name);
        }
        for arg in &node.args {
            self.visit_expr(arg);
        }
    }
}

pub fn scan_async_blocking_fs_in_ast(syntax: &syn::File, rel_path: &str) -> Vec<RuleViolation> {
    let mut violations = Vec::new();
    let mut visitor = AsyncBlockingFsVisitor {
        rel_path,
        async_depth: 0,
        spawn_blocking_depth: 0,
        violations: &mut violations,
    };
    visitor.visit_file(syntax);
    violations
}

pub fn check_no_async_blocking_fs(snapshot: &WorkspaceSnapshot) -> RuleReport {
    let mut violations = Vec::new();
    let mut scanned_files = 0;

    for file in &snapshot.rust_files {
        if !is_target_path(&file.rel_path)
            || is_ignored_rust_path(&file.rel_path)
            || file.is_test_only
        {
            continue;
        }
        scanned_files += 1;
        match file.ast() {
            Ok(syntax) => violations.extend(scan_async_blocking_fs_in_ast(syntax, &file.rel_path)),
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
#[path = "no_async_blocking_fs_tests.rs"]
mod tests;

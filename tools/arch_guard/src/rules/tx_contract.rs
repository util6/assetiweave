use syn::visit::{self, Visit};
use syn::{
    Expr, ExprBlock, ExprCall, FnArg, ImplItemFn, ItemFn, ItemImpl, ItemMod, PathArguments,
    Signature, TraitItemFn, Type, TypeParamBound,
};

use crate::violation::{RuleReport, RuleViolation};
use crate::workspace::{has_exact_cfg_test_attr, WorkspaceSnapshot};

pub const RULE_NAME: &str = "tx_contract";

fn is_non_production_path(rel_path: &str) -> bool {
    if rel_path.contains("/tests/")
        || rel_path.ends_with("_tests.rs")
        || rel_path.ends_with("/tests.rs")
    {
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

fn type_contains_generic_transaction(ty: &Type) -> bool {
    match ty {
        Type::Path(type_path) => {
            if let Some(last) = type_path.path.segments.last() {
                if last.ident == "Transaction"
                    && matches!(last.arguments, PathArguments::AngleBracketed(_))
                {
                    return true;
                }
            }
            type_path
                .path
                .segments
                .iter()
                .any(|seg| match &seg.arguments {
                    PathArguments::AngleBracketed(args) => args.args.iter().any(|arg| match arg {
                        syn::GenericArgument::Type(inner) => {
                            type_contains_generic_transaction(inner)
                        }
                        syn::GenericArgument::AssocType(assoc) => {
                            type_contains_generic_transaction(&assoc.ty)
                        }
                        _ => false,
                    }),
                    PathArguments::Parenthesized(args) => {
                        args.inputs.iter().any(type_contains_generic_transaction)
                            || match &args.output {
                                syn::ReturnType::Type(_, ret) => {
                                    type_contains_generic_transaction(ret)
                                }
                                syn::ReturnType::Default => false,
                            }
                    }
                    PathArguments::None => false,
                })
        }
        Type::Reference(reference) => type_contains_generic_transaction(&reference.elem),
        Type::Ptr(ptr) => type_contains_generic_transaction(&ptr.elem),
        Type::Paren(paren) => type_contains_generic_transaction(&paren.elem),
        Type::Group(group) => type_contains_generic_transaction(&group.elem),
        Type::Slice(slice) => type_contains_generic_transaction(&slice.elem),
        Type::Array(array) => type_contains_generic_transaction(&array.elem),
        Type::Tuple(tuple) => tuple.elems.iter().any(type_contains_generic_transaction),
        Type::TraitObject(trait_obj) => trait_obj.bounds.iter().any(bound_contains_transaction),
        Type::ImplTrait(impl_trait) => impl_trait.bounds.iter().any(bound_contains_transaction),
        _ => false,
    }
}

fn bound_contains_transaction(bound: &TypeParamBound) -> bool {
    match bound {
        TypeParamBound::Trait(trait_bound) => {
            trait_bound
                .path
                .segments
                .iter()
                .any(|seg| match &seg.arguments {
                    PathArguments::AngleBracketed(args) => args.args.iter().any(|arg| match arg {
                        syn::GenericArgument::Type(inner) => {
                            type_contains_generic_transaction(inner)
                        }
                        syn::GenericArgument::AssocType(assoc) => {
                            type_contains_generic_transaction(&assoc.ty)
                        }
                        _ => false,
                    }),
                    _ => false,
                })
        }
        _ => false,
    }
}

struct BumpRevisionCallVisitor {
    call_lines: Vec<usize>,
}

impl<'ast> Visit<'ast> for BumpRevisionCallVisitor {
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

    fn visit_expr_block(&mut self, node: &'ast ExprBlock) {
        if has_exact_cfg_test_attr(&node.attrs) {
            return;
        }
        visit::visit_expr_block(self, node);
    }

    fn visit_expr_call(&mut self, node: &'ast ExprCall) {
        if let Expr::Path(expr_path) = unwrap_expr_parens(&node.func) {
            if let Some(last) = expr_path.path.segments.last() {
                if last.ident == "bump_state_revision_sqlx" {
                    self.call_lines.push(last.ident.span().start().line);
                }
            }
        }
        visit::visit_expr_call(self, node);
    }
}

struct TxContractVisitor<'a> {
    rel_path: &'a str,
    violations: &'a mut Vec<RuleViolation>,
}

impl TxContractVisitor<'_> {
    fn check_fn(&mut self, sig: &Signature, body: Option<&syn::Block>) {
        let fn_name = sig.ident.to_string();
        if !fn_name.ends_with("_tx") {
            return;
        }

        let fn_line = sig.fn_token.span.start().line;
        for input in &sig.inputs {
            if let FnArg::Typed(pat_type) = input {
                if type_contains_generic_transaction(&pat_type.ty) {
                    self.violations.push(RuleViolation {
                        rule: "tx-fn-takes-transaction",
                        file: self.rel_path.to_string(),
                        line: fn_line,
                        message: format!(
                            "{}:{}: {fn_name} accepts Transaction<...>; use `conn: &mut sqlx::SqliteConnection` so bare `*_tx` primitives compose across transactions/savepoints (ADR-0029 §4)",
                            self.rel_path, fn_line
                        ),
                    });
                    break;
                }
            }
        }

        if let Some(block) = body {
            let mut bump_visitor = BumpRevisionCallVisitor {
                call_lines: Vec::new(),
            };
            bump_visitor.visit_block(block);
            for bump_line in bump_visitor.call_lines {
                self.violations.push(RuleViolation {
                    rule: "tx-fn-bumps-revision",
                    file: self.rel_path.to_string(),
                    line: bump_line,
                    message: format!(
                        "{}:{}: {fn_name} calls bump_state_revision_sqlx inside a `*_tx` helper; move the bump to the orchestrator that owns `begin_immediate` right before `tx.commit()` (ADR-0025 / ADR-0029 §4)",
                        self.rel_path, bump_line
                    ),
                });
            }
        }
    }
}

impl<'ast> Visit<'ast> for TxContractVisitor<'_> {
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
        self.check_fn(&node.sig, Some(&node.block));
        visit::visit_item_fn(self, node);
    }

    fn visit_impl_item_fn(&mut self, node: &'ast ImplItemFn) {
        if has_exact_cfg_test_attr(&node.attrs) {
            return;
        }
        self.check_fn(&node.sig, Some(&node.block));
        visit::visit_impl_item_fn(self, node);
    }

    fn visit_trait_item_fn(&mut self, node: &'ast TraitItemFn) {
        if has_exact_cfg_test_attr(&node.attrs) {
            return;
        }
        self.check_fn(&node.sig, node.default.as_ref());
        visit::visit_trait_item_fn(self, node);
    }
}

pub fn scan_tx_contract_in_ast(syntax: &syn::File, rel_path: &str) -> Vec<RuleViolation> {
    let mut violations = Vec::new();
    let mut visitor = TxContractVisitor {
        rel_path,
        violations: &mut violations,
    };
    visitor.visit_file(syntax);
    violations
}

pub fn check_tx_contract(snapshot: &WorkspaceSnapshot) -> RuleReport {
    let mut violations = Vec::new();
    let mut scanned_files = 0;

    for file in &snapshot.rust_files {
        if is_non_production_path(&file.rel_path) || file.is_test_only {
            continue;
        }
        scanned_files += 1;
        match file.ast() {
            Ok(syntax) => violations.extend(scan_tx_contract_in_ast(syntax, &file.rel_path)),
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
#[path = "tx_contract_tests.rs"]
mod tests;

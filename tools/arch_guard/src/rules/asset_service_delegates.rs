use syn::spanned::Spanned;
use syn::visit::{self, Visit};
use syn::{
    Attribute, Expr, ImplItem, ImplItemFn, Item, ItemImpl, ItemMod, Member, Stmt, TraitItem, Type,
};

use crate::violation::{RuleReport, RuleViolation};
use crate::workspace::{has_exact_cfg_test_attr, WorkspaceSnapshot};

pub const RULE_NAME: &str = "asset_service_delegates";
pub const MAX_DELEGATES_PRODUCTION_LINES: usize = 400;

const SERVICE_SRC_PREFIX: &str = "backend/asset_service/src/";
const DELEGATES_DIR_PREFIX: &str = "backend/asset_service/src/delegates/";

const SLICE_FIELDS: &[&str] = &[
    "accounts",
    "ai_orchestration",
    "brand_icons",
    "conversations",
    "conversation_search",
    "memory",
    "skills",
    "web_bridge",
];

fn unwrap_type(mut ty: &Type) -> &Type {
    loop {
        match ty {
            Type::Group(group) => ty = &group.elem,
            Type::Paren(paren) => ty = &paren.elem,
            _ => return ty,
        }
    }
}

fn is_app_service_type(ty: &Type) -> bool {
    let Type::Path(type_path) = unwrap_type(ty) else {
        return false;
    };
    if type_path.qself.is_some() {
        return false;
    }
    type_path
        .path
        .segments
        .last()
        .is_some_and(|seg| seg.ident == "AppService")
}

fn unwrap_expr_passthrough(mut expr: &Expr) -> &Expr {
    loop {
        match expr {
            Expr::Paren(paren) => expr = &paren.expr,
            Expr::Group(group) => expr = &group.expr,
            Expr::Await(await_expr) => expr = &await_expr.base,
            Expr::Return(ret_expr) => {
                if let Some(inner) = &ret_expr.expr {
                    expr = inner;
                } else {
                    return expr;
                }
            }
            _ => return expr,
        }
    }
}

fn unwrap_expr_parens(mut expr: &Expr) -> &Expr {
    loop {
        match expr {
            Expr::Paren(paren) => expr = &paren.expr,
            Expr::Group(group) => expr = &group.expr,
            _ => return expr,
        }
    }
}

fn is_slice_receiver(expr: &Expr) -> bool {
    match unwrap_expr_parens(expr) {
        Expr::Field(field_expr) => {
            let base_is_self = matches!(
                unwrap_expr_parens(&field_expr.base),
                Expr::Path(path) if path.qself.is_none() && path.path.is_ident("self")
            );
            if !base_is_self {
                return false;
            }
            matches!(
                &field_expr.member,
                Member::Named(ident) if SLICE_FIELDS.contains(&ident.to_string().as_str())
            )
        }
        Expr::MethodCall(method_call) => {
            let receiver_is_self = matches!(
                unwrap_expr_parens(&method_call.receiver),
                Expr::Path(path) if path.qself.is_none() && path.path.is_ident("self")
            );
            receiver_is_self
                && method_call.args.is_empty()
                && SLICE_FIELDS.contains(&method_call.method.to_string().as_str())
        }
        _ => false,
    }
}

fn is_single_expression_slice_passthrough(block: &syn::Block) -> bool {
    if block.stmts.len() != 1 {
        return false;
    }
    let Stmt::Expr(expr, _) = &block.stmts[0] else {
        return false;
    };
    let Expr::MethodCall(outer_call) = unwrap_expr_passthrough(expr) else {
        return false;
    };
    is_slice_receiver(&outer_call.receiver)
}

struct PassthroughVisitor<'a> {
    rel_path: &'a str,
    violations: &'a mut Vec<RuleViolation>,
}

impl<'ast> Visit<'ast> for PassthroughVisitor<'_> {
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
        if !is_app_service_type(&node.self_ty) {
            return;
        }
        for item in &node.items {
            if let ImplItem::Fn(method) = item {
                self.check_method(method);
            }
        }
    }
}

impl PassthroughVisitor<'_> {
    fn check_method(&mut self, method: &ImplItemFn) {
        if has_exact_cfg_test_attr(&method.attrs) {
            return;
        }
        if is_single_expression_slice_passthrough(&method.block) {
            let line = method.sig.fn_token.span.start().line;
            let method_name = &method.sig.ident;
            self.violations.push(RuleViolation {
                rule: "no-passthrough-delegate",
                file: self.rel_path.to_string(),
                line,
                message: format!(
                    "AppService::{method_name} is a pure single-expression pass-through to a slice field"
                ),
            });
        }
    }
}

struct CfgTestLineCollector {
    total_lines: usize,
    test_lines: Vec<bool>,
}

impl CfgTestLineCollector {
    fn new(total_lines: usize) -> Self {
        Self {
            total_lines,
            test_lines: vec![false; total_lines + 1],
        }
    }

    fn mark_item(&mut self, attrs: &[Attribute], item_end_line: usize) {
        let start_line = attrs
            .first()
            .map(|attr| attr.pound_token.span.start().line)
            .unwrap_or(item_end_line);
        let from = start_line.max(1).min(self.total_lines);
        let to = item_end_line.max(from).min(self.total_lines);
        for line in from..=to {
            self.test_lines[line] = true;
        }
    }

    fn production_line_count(&self) -> usize {
        if self.total_lines == 0 {
            return 0;
        }
        (1..=self.total_lines)
            .filter(|&line| !self.test_lines[line])
            .count()
    }
}

impl<'ast> Visit<'ast> for CfgTestLineCollector {
    fn visit_item(&mut self, node: &'ast Item) {
        let attrs = item_attrs(node);
        if has_exact_cfg_test_attr(attrs) {
            self.mark_item(attrs, node.span().end().line);
            return;
        }
        visit::visit_item(self, node);
    }

    fn visit_impl_item(&mut self, node: &'ast ImplItem) {
        let attrs = impl_item_attrs(node);
        if has_exact_cfg_test_attr(attrs) {
            self.mark_item(attrs, node.span().end().line);
            return;
        }
        visit::visit_impl_item(self, node);
    }

    fn visit_trait_item(&mut self, node: &'ast TraitItem) {
        let attrs = trait_item_attrs(node);
        if has_exact_cfg_test_attr(attrs) {
            self.mark_item(attrs, node.span().end().line);
            return;
        }
        visit::visit_trait_item(self, node);
    }
}

fn item_attrs(item: &Item) -> &[Attribute] {
    match item {
        Item::Const(i) => &i.attrs,
        Item::Enum(i) => &i.attrs,
        Item::ExternCrate(i) => &i.attrs,
        Item::Fn(i) => &i.attrs,
        Item::ForeignMod(i) => &i.attrs,
        Item::Impl(i) => &i.attrs,
        Item::Macro(i) => &i.attrs,
        Item::Mod(i) => &i.attrs,
        Item::Static(i) => &i.attrs,
        Item::Struct(i) => &i.attrs,
        Item::Trait(i) => &i.attrs,
        Item::TraitAlias(i) => &i.attrs,
        Item::Type(i) => &i.attrs,
        Item::Union(i) => &i.attrs,
        Item::Use(i) => &i.attrs,
        _ => &[],
    }
}

fn impl_item_attrs(item: &ImplItem) -> &[Attribute] {
    match item {
        ImplItem::Const(i) => &i.attrs,
        ImplItem::Fn(i) => &i.attrs,
        ImplItem::Type(i) => &i.attrs,
        ImplItem::Macro(i) => &i.attrs,
        _ => &[],
    }
}

fn trait_item_attrs(item: &TraitItem) -> &[Attribute] {
    match item {
        TraitItem::Const(i) => &i.attrs,
        TraitItem::Fn(i) => &i.attrs,
        TraitItem::Type(i) => &i.attrs,
        TraitItem::Macro(i) => &i.attrs,
        _ => &[],
    }
}

pub fn count_production_lines(raw: &str, syntax: &syn::File) -> usize {
    if raw.is_empty() {
        return 0;
    }
    let trimmed = raw
        .strip_suffix("\r\n")
        .or_else(|| raw.strip_suffix('\n'))
        .unwrap_or(raw);
    let total_lines = trimmed.split('\n').count();
    let mut collector = CfgTestLineCollector::new(total_lines);
    collector.visit_file(syntax);
    collector.production_line_count()
}

pub fn scan_passthrough_delegates_in_ast(syntax: &syn::File, rel_path: &str) -> Vec<RuleViolation> {
    let mut violations = Vec::new();
    let mut visitor = PassthroughVisitor {
        rel_path,
        violations: &mut violations,
    };
    visitor.visit_file(syntax);
    violations
}

pub fn check_asset_service_delegates(snapshot: &WorkspaceSnapshot) -> RuleReport {
    let mut violations = Vec::new();
    let mut scanned_files = 0;
    let mut delegates_production_lines = 0;

    for file in &snapshot.rust_files {
        if !file.rel_path.starts_with(SERVICE_SRC_PREFIX) || file.is_test_only {
            continue;
        }
        scanned_files += 1;
        match file.ast() {
            Ok(syntax) => {
                if file.rel_path.starts_with(DELEGATES_DIR_PREFIX) {
                    delegates_production_lines += count_production_lines(&file.raw, syntax);
                }
                violations.extend(scan_passthrough_delegates_in_ast(syntax, &file.rel_path));
            }
            Err(err) => violations.push(RuleViolation {
                rule: "parse-error",
                file: file.rel_path.clone(),
                line: err.line,
                message: format!("failed to parse Rust file via syn: {}", err.message),
            }),
        }
    }

    if delegates_production_lines > MAX_DELEGATES_PRODUCTION_LINES {
        violations.push(RuleViolation {
            rule: "delegates-line-budget-exceeded",
            file: "backend/asset_service/src/delegates".to_string(),
            line: 1,
            message: format!(
                "delegates/ production lines ({delegates_production_lines}) exceed limit ({MAX_DELEGATES_PRODUCTION_LINES})"
            ),
        });
    }

    RuleReport {
        scanned_files,
        detail: Some(format!(
            "delegates/ production lines: {delegates_production_lines}/{MAX_DELEGATES_PRODUCTION_LINES}"
        )),
        violations,
    }
}

#[cfg(test)]
#[path = "asset_service_delegates_tests.rs"]
mod tests;

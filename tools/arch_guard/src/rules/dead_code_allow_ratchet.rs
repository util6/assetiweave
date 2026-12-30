use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use syn::spanned::Spanned;
use syn::visit::{self, Visit};
use syn::{Attribute, Expr, File, ForeignItem, ImplItem, Item, ItemMod, Meta, Stmt, TraitItem};

use crate::violation::{RuleReport, RuleViolation};
use crate::workspace::{has_exact_cfg_test_attr, WorkspaceSnapshot};

pub const RULE_NAME: &str = "dead_code_allow_ratchet";
pub const BASELINE_REL_PATH: &str = "tools/arch_guard/baselines/dead-code-allow-baseline.json";

#[derive(Debug, Default)]
struct DeadCodeAllowVisitor {
    lines: Vec<usize>,
}

impl DeadCodeAllowVisitor {
    fn record_attrs(&mut self, attrs: &[Attribute]) {
        for attr in attrs {
            if attr_allows_dead_code(attr) {
                self.lines.push(attr.span().start().line);
            }
        }
    }
}

fn meta_list_contains_dead_code(meta: &Meta) -> bool {
    match meta {
        Meta::List(list) if list.path.is_ident("allow") => {
            let mut found = false;
            let _ = list.parse_nested_meta(|nested| {
                if nested.path.is_ident("dead_code") {
                    found = true;
                }
                Ok(())
            });
            found
        }
        Meta::List(list) if list.path.is_ident("cfg_attr") => {
            let mut found = false;
            let mut first = true;
            let _ = list.parse_nested_meta(|nested| {
                if first {
                    first = false;
                    return Ok(());
                }
                if nested.path.is_ident("allow") {
                    let _ = nested.parse_nested_meta(|inner| {
                        if inner.path.is_ident("dead_code") {
                            found = true;
                        }
                        Ok(())
                    });
                }
                Ok(())
            });
            found
        }
        _ => false,
    }
}

fn attr_allows_dead_code(attr: &Attribute) -> bool {
    meta_list_contains_dead_code(&attr.meta)
}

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

fn foreign_item_attrs(item: &ForeignItem) -> &[Attribute] {
    match item {
        ForeignItem::Fn(i) => &i.attrs,
        ForeignItem::Static(i) => &i.attrs,
        ForeignItem::Type(i) => &i.attrs,
        ForeignItem::Macro(i) => &i.attrs,
        _ => &[],
    }
}

impl<'ast> Visit<'ast> for DeadCodeAllowVisitor {
    fn visit_file(&mut self, node: &'ast File) {
        self.record_attrs(&node.attrs);
        visit::visit_file(self, node);
    }

    fn visit_item_mod(&mut self, node: &'ast ItemMod) {
        if has_exact_cfg_test_attr(&node.attrs) {
            return;
        }
        visit::visit_item_mod(self, node);
    }

    fn visit_item(&mut self, node: &'ast Item) {
        let attrs = item_attrs(node);
        if has_exact_cfg_test_attr(attrs) {
            return;
        }
        self.record_attrs(attrs);
        visit::visit_item(self, node);
    }

    fn visit_impl_item(&mut self, node: &'ast ImplItem) {
        let attrs = impl_item_attrs(node);
        if has_exact_cfg_test_attr(attrs) {
            return;
        }
        self.record_attrs(attrs);
        visit::visit_impl_item(self, node);
    }

    fn visit_trait_item(&mut self, node: &'ast TraitItem) {
        let attrs = trait_item_attrs(node);
        if has_exact_cfg_test_attr(attrs) {
            return;
        }
        self.record_attrs(attrs);
        visit::visit_trait_item(self, node);
    }

    fn visit_foreign_item(&mut self, node: &'ast ForeignItem) {
        let attrs = foreign_item_attrs(node);
        if has_exact_cfg_test_attr(attrs) {
            return;
        }
        self.record_attrs(attrs);
        visit::visit_foreign_item(self, node);
    }

    fn visit_field(&mut self, node: &'ast syn::Field) {
        if has_exact_cfg_test_attr(&node.attrs) {
            return;
        }
        self.record_attrs(&node.attrs);
        visit::visit_field(self, node);
    }

    fn visit_variant(&mut self, node: &'ast syn::Variant) {
        if has_exact_cfg_test_attr(&node.attrs) {
            return;
        }
        self.record_attrs(&node.attrs);
        visit::visit_variant(self, node);
    }

    fn visit_stmt(&mut self, node: &'ast Stmt) {
        if let Stmt::Local(local) = node {
            if has_exact_cfg_test_attr(&local.attrs) {
                return;
            }
            self.record_attrs(&local.attrs);
        }
        visit::visit_stmt(self, node);
    }

    fn visit_expr(&mut self, node: &'ast Expr) {
        match node {
            Expr::Block(expr) => self.record_attrs(&expr.attrs),
            Expr::Closure(expr) => self.record_attrs(&expr.attrs),
            Expr::Match(expr) => {
                self.record_attrs(&expr.attrs);
                for arm in &expr.arms {
                    self.record_attrs(&arm.attrs);
                }
            }
            _ => {}
        }
        visit::visit_expr(self, node);
    }
}

pub fn parse_baseline_json(raw: &str) -> Result<BTreeMap<String, usize>, String> {
    let trimmed = raw.trim();
    let Some(inner) = trimmed.strip_prefix('{').and_then(|s| s.strip_suffix('}')) else {
        return Err("expected top-level JSON object `{ ... }`".to_string());
    };

    let mut map = BTreeMap::new();
    let mut rest = inner.trim();
    while !rest.is_empty() {
        let Some(after_open) = rest.strip_prefix('"') else {
            return Err(format!(
                "expected quoted string key near `{}`",
                &rest[..rest.len().min(32)]
            ));
        };
        let mut key = String::new();
        let mut chars = after_open.char_indices();
        let mut key_end = None;
        while let Some((idx, ch)) = chars.next() {
            if ch == '\\' {
                let Some((_, escaped)) = chars.next() else {
                    return Err("unterminated escape sequence in key".to_string());
                };
                match escaped {
                    '"' => key.push('"'),
                    '\\' => key.push('\\'),
                    '/' => key.push('/'),
                    other => return Err(format!("unsupported escape `\\{other}` in key")),
                }
            } else if ch == '"' {
                key_end = Some(idx + 1);
                break;
            } else {
                key.push(ch);
            }
        }
        let Some(key_end) = key_end else {
            return Err("unterminated string key".to_string());
        };
        rest = after_open[key_end..].trim_start();
        let Some(after_colon) = rest.strip_prefix(':') else {
            return Err(format!("expected `:` after key `{key}`"));
        };
        rest = after_colon.trim_start();
        let digit_len = rest
            .find(|c: char| !c.is_ascii_digit())
            .unwrap_or(rest.len());
        if digit_len == 0 {
            return Err(format!(
                "expected non-negative integer value for key `{key}`"
            ));
        }
        let count: usize = rest[..digit_len]
            .parse()
            .map_err(|e| format!("invalid integer for key `{key}`: {e}"))?;
        if map.insert(key.clone(), count).is_some() {
            return Err(format!("duplicate baseline key `{key}`"));
        }
        rest = rest[digit_len..].trim_start();
        if let Some(after_comma) = rest.strip_prefix(',') {
            rest = after_comma.trim_start();
            if rest.is_empty() {
                return Err("trailing comma in baseline JSON object".to_string());
            }
        } else if !rest.is_empty() {
            return Err(format!(
                "expected `,` or `}}` after value for key `{key}`, got `{}`",
                &rest[..rest.len().min(16)]
            ));
        }
    }

    Ok(map)
}

pub fn format_baseline_json(map: &BTreeMap<String, usize>) -> String {
    if map.is_empty() {
        return "{}\n".to_string();
    }
    let mut out = String::from("{\n");
    let total = map.len();
    for (idx, (key, count)) in map.iter().enumerate() {
        let escaped = key.replace('\\', "\\\\").replace('"', "\\\"");
        let comma = if idx + 1 < total { "," } else { "" };
        out.push_str(&format!("  \"{escaped}\": {count}{comma}\n"));
    }
    out.push_str("}\n");
    out
}

pub fn collect_dead_code_allows(
    snapshot: &WorkspaceSnapshot,
) -> (usize, BTreeMap<String, Vec<usize>>, Vec<RuleViolation>) {
    let mut scanned_files = 0usize;
    let mut counts: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    let mut violations = Vec::new();

    for file in &snapshot.rust_files {
        if file.is_test_only || is_non_production_path(&file.rel_path) {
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
        let mut visitor = DeadCodeAllowVisitor::default();
        visitor.visit_file(syntax);
        if !visitor.lines.is_empty() {
            counts.insert(file.rel_path.clone(), visitor.lines);
        }
    }

    (scanned_files, counts, violations)
}

pub fn check_dead_code_allow_ratchet_in_snapshot(
    snapshot: &WorkspaceSnapshot,
    baseline: &BTreeMap<String, usize>,
) -> RuleReport {
    let (scanned_files, actual, mut violations) = collect_dead_code_allows(snapshot);
    let mut seen_keys: BTreeSet<&str> = BTreeSet::new();
    let mut actual_total = 0usize;

    for (rel_path, lines) in &actual {
        seen_keys.insert(rel_path.as_str());
        let count = lines.len();
        actual_total += count;
        match baseline.get(rel_path) {
            None => {
                let first_line = lines.first().copied().unwrap_or(1);
                violations.push(RuleViolation {
                    rule: "no-new-allow-dead-code",
                    file: rel_path.clone(),
                    line: first_line,
                    message: format!(
                        "found {count} `#[allow(dead_code)]` attribute(s) in an unlisted production file; delete dead code instead of silencing it"
                    ),
                });
            }
            Some(&ceiling) if count > ceiling => {
                let first_line = lines
                    .get(ceiling)
                    .copied()
                    .or_else(|| lines.last().copied())
                    .unwrap_or(1);
                violations.push(RuleViolation {
                    rule: "allow-dead-code-increased",
                    file: rel_path.clone(),
                    line: first_line,
                    message: format!(
                        "`#[allow(dead_code)]` count increased from baseline {ceiling} to {count}; delete dead code instead of adding `#[allow(dead_code)]`"
                    ),
                });
            }
            Some(&ceiling) if count < ceiling => {
                violations.push(RuleViolation {
                    rule: "stale-dead-code-baseline",
                    file: rel_path.clone(),
                    line: 1,
                    message: format!(
                        "`#[allow(dead_code)]` count decreased from baseline {ceiling} to {count}; tighten `{BASELINE_REL_PATH}` via `cargo run -p arch_guard -- --update-dead-code-baseline`"
                    ),
                });
            }
            Some(_) => {}
        }
    }

    for (rel_path, &ceiling) in baseline {
        if !seen_keys.contains(rel_path.as_str()) {
            violations.push(RuleViolation {
                rule: "stale-dead-code-baseline",
                file: rel_path.clone(),
                line: 1,
                message: format!(
                    "baseline entry (count {ceiling}) no longer has `#[allow(dead_code)]` or file was removed; tighten `{BASELINE_REL_PATH}` via `cargo run -p arch_guard -- --update-dead-code-baseline`"
                ),
            });
        }
    }

    let baseline_total: usize = baseline.values().sum();
    RuleReport {
        scanned_files,
        detail: Some(format!(
            "allow(dead_code): {actual_total}/{baseline_total} across {} files",
            actual.len()
        )),
        violations,
    }
}

pub fn load_baseline(repo_root: &Path) -> Result<BTreeMap<String, usize>, String> {
    let path = repo_root.join(BASELINE_REL_PATH);
    let raw = fs::read_to_string(&path)
        .map_err(|e| format!("failed to read baseline `{BASELINE_REL_PATH}`: {e}"))?;
    parse_baseline_json(&raw)
        .map_err(|e| format!("failed to parse baseline `{BASELINE_REL_PATH}`: {e}"))
}

pub fn check_dead_code_allow_ratchet(snapshot: &WorkspaceSnapshot) -> RuleReport {
    let baseline = match load_baseline(&snapshot.repo_root) {
        Ok(b) => b,
        Err(msg) => {
            return RuleReport {
                scanned_files: 0,
                detail: None,
                violations: vec![RuleViolation {
                    rule: "missing-dead-code-baseline",
                    file: BASELINE_REL_PATH.to_string(),
                    line: 1,
                    message: msg,
                }],
            };
        }
    };
    check_dead_code_allow_ratchet_in_snapshot(snapshot, &baseline)
}

/// Strictly ratchet-down baseline update: fails if any file added or increased
/// `#[allow(dead_code)]`, otherwise shrinks/removes stale entries.
pub fn update_dead_code_baseline(snapshot: &WorkspaceSnapshot) -> Result<(usize, usize), String> {
    let baseline = load_baseline(&snapshot.repo_root)?;
    let (_scanned, actual, parse_errors) = collect_dead_code_allows(snapshot);
    if !parse_errors.is_empty() {
        return Err(format!(
            "cannot update baseline while {} parse error(s) exist",
            parse_errors.len()
        ));
    }

    let mut regressions = Vec::new();
    for (rel_path, lines) in &actual {
        let count = lines.len();
        match baseline.get(rel_path) {
            None => regressions.push(format!("{rel_path}: new ({count})")),
            Some(&ceiling) if count > ceiling => {
                regressions.push(format!("{rel_path}: {ceiling} -> {count}"))
            }
            Some(_) => {}
        }
    }
    if !regressions.is_empty() {
        return Err(format!(
            "refusing to raise dead_code allow baseline (ratchet is shrink-only): {}",
            regressions.join(", ")
        ));
    }

    let mut next: BTreeMap<String, usize> = BTreeMap::new();
    for (rel_path, lines) in &actual {
        next.insert(rel_path.clone(), lines.len());
    }
    let old_total: usize = baseline.values().sum();
    let new_total: usize = next.values().sum();
    let path = snapshot.repo_root.join(BASELINE_REL_PATH);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("failed to create baseline directory: {e}"))?;
    }
    fs::write(&path, format_baseline_json(&next))
        .map_err(|e| format!("failed to write baseline `{BASELINE_REL_PATH}`: {e}"))?;
    Ok((old_total, new_total))
}

#[cfg(test)]
#[path = "dead_code_allow_ratchet_tests.rs"]
mod tests;

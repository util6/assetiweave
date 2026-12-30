use std::cell::OnceCell;
use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::path::{Component, Path, PathBuf};

use syn::visit::{self, Visit};
use syn::{Attribute, Expr, ExprLit, ItemMod, Lit, Meta, MetaNameValue};
use walkdir::{DirEntry, WalkDir};

#[derive(Debug, Clone)]
pub struct ParseErrorInfo {
    pub line: usize,
    pub message: String,
}

pub struct ParsedRustFile {
    pub rel_path: String,
    pub abs_path: PathBuf,
    pub raw: String,
    pub is_test_only: bool,
    parsed: OnceCell<Result<syn::File, ParseErrorInfo>>,
}

impl ParsedRustFile {
    pub fn new(rel_path: String, abs_path: PathBuf, raw: String) -> Self {
        Self {
            rel_path,
            abs_path,
            raw,
            is_test_only: false,
            parsed: OnceCell::new(),
        }
    }

    pub fn ast(&self) -> Result<&syn::File, &ParseErrorInfo> {
        self.parsed
            .get_or_init(|| {
                syn::parse_file(&self.raw).map_err(|err| ParseErrorInfo {
                    line: err.span().start().line,
                    message: err.to_string(),
                })
            })
            .as_ref()
    }

    pub fn file_name(&self) -> &str {
        self.rel_path
            .rsplit('/')
            .next()
            .unwrap_or(self.rel_path.as_str())
    }
}

pub struct WorkspaceSnapshot {
    pub repo_root: PathBuf,
    pub rust_files: Vec<ParsedRustFile>,
    by_rel_path: HashMap<String, usize>,
}

impl WorkspaceSnapshot {
    pub fn load(repo_root: &Path) -> Self {
        let mut raw_entries = Vec::new();
        for src_root in discover_rust_src_roots(repo_root) {
            for entry in WalkDir::new(src_root)
                .into_iter()
                .filter_entry(should_descend)
                .filter_map(Result::ok)
            {
                if entry.file_type().is_file()
                    && entry.path().extension().and_then(|s| s.to_str()) == Some("rs")
                {
                    let abs_path = entry.into_path();
                    let rel_path = to_posix_rel_path(repo_root, &abs_path);
                    raw_entries.push((rel_path, abs_path));
                }
            }
        }
        raw_entries.sort_by(|left, right| left.0.cmp(&right.0));

        let mut rust_files = Vec::with_capacity(raw_entries.len());
        let mut by_rel_path = HashMap::with_capacity(raw_entries.len());
        let mut by_norm_abs = HashMap::with_capacity(raw_entries.len());

        for (rel_path, abs_path) in raw_entries {
            let Ok(raw) = fs::read_to_string(&abs_path) else {
                continue;
            };
            let idx = rust_files.len();
            by_rel_path.insert(rel_path.clone(), idx);
            by_norm_abs.insert(normalize_lexical(&abs_path), idx);
            rust_files.push(ParsedRustFile::new(rel_path, abs_path, raw));
        }

        // Second pass: determine `is_test_only` strictly matching
        // `scripts/rust-test-files.mjs::isExplicitlyTestOnlyRustFile`:
        // a conventional test/support file is test-only ONLY when a parent module
        // explicitly mounts that exact file behind `#[cfg(test)]`.
        let mut test_only_indices = Vec::new();
        for (idx, file) in rust_files.iter().enumerate() {
            if !is_conventional_test_filename(file.file_name()) {
                continue;
            }
            let target_norm = normalize_lexical(&file.abs_path);
            let mut matched = false;
            for candidate_parent in parent_module_candidates(&file.abs_path) {
                let Some(&parent_idx) = by_norm_abs.get(&normalize_lexical(&candidate_parent))
                else {
                    continue;
                };
                if parent_idx == idx {
                    continue;
                }
                let parent_file = &rust_files[parent_idx];
                let Ok(ast) = parent_file.ast() else {
                    continue;
                };
                if file_has_cfg_test_mod_link(ast, &parent_file.abs_path, &target_norm) {
                    matched = true;
                    break;
                }
            }
            if matched {
                test_only_indices.push(idx);
            }
        }
        for idx in test_only_indices {
            rust_files[idx].is_test_only = true;
        }

        Self {
            repo_root: repo_root.to_path_buf(),
            rust_files,
            by_rel_path,
        }
    }

    pub fn get(&self, rel_path: &str) -> Option<&ParsedRustFile> {
        self.by_rel_path
            .get(rel_path)
            .map(|&idx| &self.rust_files[idx])
    }

    pub fn mod_rs_files(&self) -> impl Iterator<Item = &ParsedRustFile> {
        self.rust_files
            .iter()
            .filter(|file| file.file_name() == "mod.rs")
    }
}

pub fn discover_rust_src_roots(repo_root: &Path) -> Vec<PathBuf> {
    let mut roots = Vec::new();

    for container in ["backend", "tools"] {
        let dir = repo_root.join(container);
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        let mut children: Vec<PathBuf> = entries
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|path| path.is_dir())
            .collect();
        children.sort();
        for child in children {
            let src = child.join("src");
            if src.is_dir() {
                roots.push(src);
            }
        }
    }

    let desktop_src = repo_root.join("desktop").join("src");
    if desktop_src.is_dir() {
        roots.push(desktop_src);
    }

    roots
}

fn should_descend(entry: &DirEntry) -> bool {
    if entry.depth() == 0 {
        return true;
    }
    let name = entry.file_name().to_string_lossy();
    if entry.file_type().is_dir() && (name == "target" || name.starts_with('.')) {
        return false;
    }
    true
}

pub fn to_posix_rel_path(repo_root: &Path, path: &Path) -> String {
    let rel = path.strip_prefix(repo_root).unwrap_or(path);
    rel.components()
        .map(|component| component.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/")
}

pub fn normalize_lexical(path: &Path) -> PathBuf {
    let mut normalized = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                normalized.pop();
            }
            other => normalized.push(other.as_os_str()),
        }
    }
    normalized
}

#[allow(dead_code)]
pub fn collect_mod_rs_files(repo_root: &Path) -> Vec<(String, PathBuf)> {
    let mut files = Vec::new();
    for src_root in discover_rust_src_roots(repo_root) {
        for entry in WalkDir::new(src_root)
            .into_iter()
            .filter_entry(should_descend)
            .filter_map(Result::ok)
        {
            if entry.file_type().is_file() && entry.file_name() == "mod.rs" {
                let path = entry.into_path();
                let rel = to_posix_rel_path(repo_root, &path);
                files.push((rel, path));
            }
        }
    }
    files.sort_by(|left, right| left.0.cmp(&right.0));
    files
}

/// Returns true iff `attr` is exactly `#[cfg(test)]`.
pub fn is_exact_cfg_test_attr(attr: &Attribute) -> bool {
    if !attr.path().is_ident("cfg") {
        return false;
    }
    matches!(attr.parse_args::<syn::Ident>(), Ok(ident) if ident == "test")
}

pub fn has_exact_cfg_test_attr(attrs: &[Attribute]) -> bool {
    attrs.iter().any(is_exact_cfg_test_attr)
}

/// Returns true if any `#[cfg(...)]` attribute references `test` anywhere
/// inside its predicate (e.g. `#[cfg(test)]`, `#[cfg(any(test, ...))]`).
pub fn cfg_mentions_test(attrs: &[Attribute]) -> bool {
    attrs.iter().any(|attr| {
        if !attr.path().is_ident("cfg") {
            return false;
        }
        let Ok(meta_list) = attr.meta.require_list() else {
            return false;
        };
        meta_list
            .tokens
            .clone()
            .into_iter()
            .any(|tt| token_tree_mentions_ident(&tt, "test"))
    })
}

fn token_tree_mentions_ident(tt: &proc_macro2::TokenTree, target: &str) -> bool {
    match tt {
        proc_macro2::TokenTree::Ident(ident) => ident == target,
        proc_macro2::TokenTree::Group(group) => group
            .stream()
            .into_iter()
            .any(|inner| token_tree_mentions_ident(&inner, target)),
        _ => false,
    }
}

fn extract_path_attr(attrs: &[Attribute]) -> Option<String> {
    for attr in attrs {
        if !attr.path().is_ident("path") {
            continue;
        }
        if let Meta::NameValue(MetaNameValue {
            value:
                Expr::Lit(ExprLit {
                    lit: Lit::Str(lit_str),
                    ..
                }),
            ..
        }) = &attr.meta
        {
            return Some(lit_str.value());
        }
    }
    None
}

fn is_conventional_test_filename(file_name: &str) -> bool {
    file_name.ends_with("_tests.rs")
        || file_name == "tests.rs"
        || file_name == "test_support.rs"
        || file_name == "test_harness.rs"
}

fn parent_module_candidates(abs_path: &Path) -> BTreeSet<PathBuf> {
    let mut candidates = BTreeSet::new();
    let Some(directory) = abs_path.parent() else {
        return candidates;
    };
    let file_name = abs_path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or_default();
    let sibling_module_name = if let Some(stem) = file_name.strip_suffix("_tests.rs") {
        stem
    } else {
        file_name.strip_suffix(".rs").unwrap_or(file_name)
    };

    candidates.insert(directory.join(format!("{sibling_module_name}.rs")));
    candidates.insert(directory.join("mod.rs"));
    candidates.insert(directory.join(sibling_module_name).join("mod.rs"));
    if let (Some(parent_dir), Some(dir_name)) = (directory.parent(), directory.file_name()) {
        let mut parent_rs = dir_name.to_os_string();
        parent_rs.push(".rs");
        candidates.insert(parent_dir.join(parent_rs));
    }

    candidates
}

fn module_source_candidates(source_file: &Path, module_name: &str) -> Vec<PathBuf> {
    let Some(directory) = source_file.parent() else {
        return Vec::new();
    };
    let source_name = source_file
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or_default();
    let module_directory = if matches!(source_name, "mod.rs" | "lib.rs" | "main.rs") {
        directory.to_path_buf()
    } else {
        let stem = source_name.strip_suffix(".rs").unwrap_or(source_name);
        directory.join(stem)
    };
    vec![
        directory.join(format!("{module_name}.rs")),
        directory.join(module_name).join("mod.rs"),
        module_directory.join(format!("{module_name}.rs")),
        module_directory.join(module_name).join("mod.rs"),
    ]
    .into_iter()
    .map(|p| normalize_lexical(&p))
    .collect()
}

struct CfgTestLinkVisitor<'a> {
    source_file: &'a Path,
    target_norm: &'a Path,
    in_cfg_test: bool,
    matched: bool,
}

impl<'ast> Visit<'ast> for CfgTestLinkVisitor<'_> {
    fn visit_item_mod(&mut self, node: &'ast ItemMod) {
        if self.matched {
            return;
        }
        let gated = self.in_cfg_test || has_exact_cfg_test_attr(&node.attrs);
        if node.content.is_none() {
            if !gated {
                return;
            }
            let candidates = if let Some(path_val) = extract_path_attr(&node.attrs) {
                if let Some(dir) = self.source_file.parent() {
                    vec![normalize_lexical(&dir.join(path_val))]
                } else {
                    Vec::new()
                }
            } else {
                module_source_candidates(self.source_file, &node.ident.to_string())
            };
            if candidates.iter().any(|c| c == self.target_norm) {
                self.matched = true;
            }
            return;
        }

        let prev = self.in_cfg_test;
        self.in_cfg_test = gated;
        visit::visit_item_mod(self, node);
        self.in_cfg_test = prev;
    }
}

fn file_has_cfg_test_mod_link(ast: &syn::File, source_file: &Path, target_norm: &Path) -> bool {
    let mut visitor = CfgTestLinkVisitor {
        source_file,
        target_norm,
        in_cfg_test: false,
        matched: false,
    };
    visitor.visit_file(ast);
    visitor.matched
}

#[cfg(test)]
#[path = "workspace_tests.rs"]
mod tests;

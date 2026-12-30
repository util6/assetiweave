use std::fs;
use std::path::{Path, PathBuf};

use walkdir::{DirEntry, WalkDir};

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

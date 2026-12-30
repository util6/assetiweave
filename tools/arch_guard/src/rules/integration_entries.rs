use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use crate::violation::{RuleReport, RuleViolation};
use crate::workspace::{to_posix_rel_path, WorkspaceSnapshot};

pub const RULE_NAME: &str = "integration_entries";

pub const ALLOWED_INTEGRATION_TEST_ENTRIES: &[&str] = &[
    "backend/agent_providers/tests/real_host_probe.rs",
    "backend/asset_core/tests/integration_tests.rs",
    "backend/asset_service/tests/integration_tests.rs",
    "backend/asset_service/tests/providers_live_verify.rs",
    "backend/cli/tests/cli_tests.rs",
    "backend/conversations/tests/integration_tests.rs",
];

fn strip_toml_comment(line: &str) -> &str {
    let mut in_double = false;
    let mut in_single = false;
    let mut escaped = false;
    for (idx, ch) in line.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        match ch {
            '\\' if in_double => escaped = true,
            '"' if !in_single => in_double = !in_double,
            '\'' if !in_double => in_single = !in_single,
            '#' if !in_double && !in_single => return &line[..idx],
            _ => {}
        }
    }
    line
}

fn parse_quoted_toml_string(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if let Some(rest) = trimmed.strip_prefix('"') {
        let end = rest.find('"')?;
        return Some(rest[..end].to_string());
    }
    if let Some(rest) = trimmed.strip_prefix('\'') {
        let end = rest.find('\'')?;
        return Some(rest[..end].to_string());
    }
    None
}

fn parse_workspace_members(root_cargo_toml: &str) -> Vec<String> {
    let mut in_workspace = false;
    let mut in_members = false;
    let mut members = Vec::new();
    let mut buffer = String::new();

    for raw_line in root_cargo_toml.lines() {
        let line = strip_toml_comment(raw_line).trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') && !in_members {
            in_workspace = line == "[workspace]";
            continue;
        }
        if !in_workspace {
            continue;
        }
        if !in_members {
            if let Some(rest) = line.strip_prefix("members") {
                let rest = rest.trim_start();
                if let Some(after_eq) = rest.strip_prefix('=') {
                    let after_eq = after_eq.trim_start();
                    if let Some(inside) = after_eq.strip_prefix('[') {
                        in_members = true;
                        buffer.push_str(inside);
                    }
                }
            }
        } else {
            buffer.push(' ');
            buffer.push_str(line);
        }

        if in_members {
            if let Some(close_idx) = buffer.find(']') {
                let slice = &buffer[..close_idx];
                for item in slice.split(',') {
                    if let Some(val) = parse_quoted_toml_string(item) {
                        if !val.is_empty() {
                            members.push(val);
                        }
                    }
                }
                break;
            }
        }
    }

    members
}

fn normalize_posix_join(base: &str, rel: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    for segment in base.split('/').chain(rel.split('/')) {
        match segment {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            other => parts.push(other),
        }
    }
    parts.join("/")
}

fn parse_cargo_test_targets(member_cargo_toml: &str, member_rel: &str) -> Vec<String> {
    let mut targets = Vec::new();
    let mut in_test_block = false;
    let mut path_val: Option<String> = None;
    let mut name_val: Option<String> = None;

    let flush_block = |targets: &mut Vec<String>,
                       path_val: &mut Option<String>,
                       name_val: &mut Option<String>| {
        if let Some(path) = path_val.take() {
            targets.push(normalize_posix_join(member_rel, &path));
            *name_val = None;
        } else if let Some(name) = name_val.take() {
            targets.push(normalize_posix_join(
                member_rel,
                &format!("tests/{name}.rs"),
            ));
        }
    };

    for raw_line in member_cargo_toml.lines() {
        let line = strip_toml_comment(raw_line).trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') {
            if in_test_block {
                flush_block(&mut targets, &mut path_val, &mut name_val);
            }
            in_test_block = line == "[[test]]";
            continue;
        }
        if !in_test_block {
            continue;
        }
        if let Some((key, value)) = line.split_once('=') {
            match key.trim() {
                "path" => path_val = parse_quoted_toml_string(value),
                "name" => name_val = parse_quoted_toml_string(value),
                _ => {}
            }
        }
    }

    if in_test_block {
        flush_block(&mut targets, &mut path_val, &mut name_val);
    }

    targets
}

pub fn scan_integration_entries(
    repo_root: &Path,
    allowlist: &[&str],
    require_allowlist_exists: bool,
) -> (Vec<String>, RuleReport) {
    let allowed_set: BTreeSet<&str> = allowlist.iter().copied().collect();
    let mut entries = BTreeSet::new();
    let mut violations = Vec::new();

    let root_cargo_path = repo_root.join("Cargo.toml");
    let members = fs::read_to_string(&root_cargo_path)
        .map(|content| parse_workspace_members(&content))
        .unwrap_or_default();

    for member_rel in &members {
        let member_dir = repo_root.join(member_rel);
        let tests_dir = member_dir.join("tests");
        if tests_dir.is_dir() {
            if let Ok(read_dir) = fs::read_dir(&tests_dir) {
                for entry in read_dir.filter_map(Result::ok) {
                    let path = entry.path();
                    let candidate = if path.is_file()
                        && path.extension().and_then(|s| s.to_str()) == Some("rs")
                    {
                        Some(path)
                    } else if path.is_dir() {
                        let subdir_main = path.join("main.rs");
                        if subdir_main.is_file() {
                            Some(subdir_main)
                        } else {
                            None
                        }
                    } else {
                        None
                    };
                    let Some(candidate_path) = candidate else {
                        continue;
                    };
                    let rel_file = to_posix_rel_path(repo_root, &candidate_path);
                    entries.insert(rel_file.clone());
                    if !allowed_set.contains(rel_file.as_str()) {
                        violations.push(RuleViolation {
                            rule: "unlisted-integration-entry",
                            file: rel_file.clone(),
                            line: 1,
                            message: format!(
                                "{rel_file}: unlisted top-level Rust integration test binary; move tests as a submodule under an allowlisted suite ({})",
                                allowlist.join(", ")
                            ),
                        });
                    }
                }
            }
        }

        let member_cargo = member_dir.join("Cargo.toml");
        if let Ok(content) = fs::read_to_string(&member_cargo) {
            for declared_target in parse_cargo_test_targets(&content, member_rel) {
                entries.insert(declared_target.clone());
                if !allowed_set.contains(declared_target.as_str()) {
                    violations.push(RuleViolation {
                        rule: "unlisted-integration-entry",
                        file: declared_target.clone(),
                        line: 1,
                        message: format!(
                            "{declared_target}: unlisted [[test]] target in {member_rel}/Cargo.toml"
                        ),
                    });
                }
            }
        }
    }

    if require_allowlist_exists {
        for &allowed in allowlist {
            if !repo_root.join(allowed).is_file() {
                violations.push(RuleViolation {
                    rule: "stale-integration-entry-allowlist",
                    file: allowed.to_string(),
                    line: 1,
                    message: format!(
                        "{allowed}: allowlisted integration test entry no longer exists; update ALLOWED_INTEGRATION_TEST_ENTRIES in tools/arch_guard/src/rules/integration_entries.rs"
                    ),
                });
            }
        }
    }

    let sorted_entries: Vec<String> = entries.into_iter().collect();
    let report = RuleReport {
        scanned_files: sorted_entries.len(),
        detail: Some(format!("{} workspace crates", members.len())),
        violations,
    };
    (sorted_entries, report)
}

pub fn check_integration_entries(snapshot: &WorkspaceSnapshot) -> RuleReport {
    scan_integration_entries(&snapshot.repo_root, ALLOWED_INTEGRATION_TEST_ENTRIES, true).1
}

#[cfg(test)]
#[path = "integration_entries_tests.rs"]
mod tests;

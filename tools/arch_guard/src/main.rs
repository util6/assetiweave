mod rules;
mod violation;
mod workspace;

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::process::ExitCode;

use rules::{
    asset_service_delegates, backend_root_layout, check_asset_service_delegates,
    check_backend_root_layout, check_crate_export_policy, check_dead_code_allow_ratchet,
    check_host_fs_guard, check_integration_entries, check_no_async_blocking_fs, check_pure_mod_rs,
    check_rust_test_org, check_tx_contract, crate_export_policy, dead_code_allow_ratchet,
    host_fs_guard, integration_entries, no_async_blocking_fs, pure_mod_rs, rust_test_org,
    tx_contract,
};
use violation::RuleReport;
use workspace::WorkspaceSnapshot;

struct RuleSpec {
    name: &'static str,
    description: &'static str,
    run: fn(&WorkspaceSnapshot) -> RuleReport,
}

fn run_pure_mod_rs_rule(snapshot: &WorkspaceSnapshot) -> RuleReport {
    let report = check_pure_mod_rs(snapshot);
    RuleReport {
        scanned_files: report.scanned_files,
        detail: Some(format!(
            "legacy allowlists: {} item, {} private-use",
            report.allowlisted_item_files, report.allowlisted_private_use_files
        )),
        violations: report.violations,
    }
}

const ALL_RULES: &[RuleSpec] = &[
    RuleSpec {
        name: pure_mod_rs::RULE_NAME,
        description: "Enforce pure barrel `mod.rs` files with dual ratchets",
        run: run_pure_mod_rs_rule,
    },
    RuleSpec {
        name: crate_export_policy::RULE_NAME,
        description: "Enforce slice private exports, asset_service namespaces, prelude ratchet, no horizontal dirs, no reserved top-level mod names",
        run: check_crate_export_policy,
    },
    RuleSpec {
        name: rust_test_org::RULE_NAME,
        description: "Enforce separated unit tests (*_tests.rs) and zero unmirrored tests.rs",
        run: check_rust_test_org,
    },
    RuleSpec {
        name: backend_root_layout::RULE_NAME,
        description: "Enforce asset_core 8-module kernel layout and no `backend` alias",
        run: check_backend_root_layout,
    },
    RuleSpec {
        name: integration_entries::RULE_NAME,
        description: "Enforce allowlisted Rust integration test binary entries",
        run: check_integration_entries,
    },
    RuleSpec {
        name: tx_contract::RULE_NAME,
        description: "Enforce bare *_tx helpers take SqliteConnection and never bump state revision",
        run: check_tx_contract,
    },
    RuleSpec {
        name: no_async_blocking_fs::RULE_NAME,
        description: "Forbid inline blocking canonicalize/resolve calls inside async contexts outside spawn_blocking",
        run: check_no_async_blocking_fs,
    },
    RuleSpec {
        name: host_fs_guard::RULE_NAME,
        description: "Require ensure_test_filesystem_mutation_isolated in host/mounting files that mutate the filesystem",
        run: check_host_fs_guard,
    },
    RuleSpec {
        name: asset_service_delegates::RULE_NAME,
        description: "Enforce delegates/ production line budget (<=400) and forbid single-expression AppService pass-throughs",
        run: check_asset_service_delegates,
    },
    RuleSpec {
        name: dead_code_allow_ratchet::RULE_NAME,
        description: "Ratchet per-file #[allow(dead_code)] counts in production Rust files",
        run: check_dead_code_allow_ratchet,
    },
];

struct CliConfig {
    root: PathBuf,
    only: Option<BTreeSet<String>>,
    update_dead_code_baseline: bool,
    list: bool,
    help: bool,
}

fn available_rule_names() -> Vec<&'static str> {
    ALL_RULES.iter().map(|spec| spec.name).collect()
}

fn parse_only_list(raw: &str) -> Result<BTreeSet<String>, String> {
    let available = available_rule_names();
    let mut selected = BTreeSet::new();
    for part in raw.split(',') {
        let name = part.trim();
        if name.is_empty() {
            continue;
        }
        if !available.contains(&name) {
            return Err(format!(
                "unknown rule `{name}`; available rules: {}",
                available.join(", ")
            ));
        }
        selected.insert(name.to_string());
    }
    if selected.is_empty() {
        return Err(format!(
            "empty rule list after --only; available rules: {}",
            available.join(", ")
        ));
    }
    Ok(selected)
}

fn parse_args() -> Result<CliConfig, String> {
    let mut root = PathBuf::from(".");
    let mut only: Option<BTreeSet<String>> = None;
    let mut update_dead_code_baseline = false;
    let mut list = false;
    let mut help = false;

    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--root" => {
                let value = args
                    .next()
                    .ok_or_else(|| "missing value after --root".to_string())?;
                root = PathBuf::from(value);
            }
            "--only" => {
                let value = args
                    .next()
                    .ok_or_else(|| "missing value after --only".to_string())?;
                let parsed = parse_only_list(&value)?;
                only.get_or_insert_with(BTreeSet::new).extend(parsed);
            }
            "--update-dead-code-baseline" => update_dead_code_baseline = true,
            "--list" => list = true,
            "-h" | "--help" => help = true,
            other => return Err(format!("unknown argument `{other}`")),
        }
    }

    Ok(CliConfig {
        root,
        only,
        update_dead_code_baseline,
        list,
        help,
    })
}

fn print_usage() {
    println!("Usage: arch_guard [--root <dir>] [--only <rule1,rule2>] [--update-dead-code-baseline] [--list]\n\nRules:");
    for spec in ALL_RULES {
        println!("  - {:<22} {}", spec.name, spec.description);
    }
}

fn main() -> ExitCode {
    let config = match parse_args() {
        Ok(cfg) => cfg,
        Err(err) => {
            eprintln!("arch_guard: {err}");
            return ExitCode::from(2);
        }
    };

    if config.help {
        print_usage();
        return ExitCode::SUCCESS;
    }

    if config.list {
        for spec in ALL_RULES {
            println!("{}", spec.name);
        }
        return ExitCode::SUCCESS;
    }

    let snapshot = WorkspaceSnapshot::load(&config.root);

    if config.update_dead_code_baseline {
        return match dead_code_allow_ratchet::update_dead_code_baseline(&snapshot) {
            Ok((old_total, new_total)) => {
                println!(
                    "arch_guard updated {}: {old_total} -> {new_total}",
                    dead_code_allow_ratchet::BASELINE_REL_PATH
                );
                ExitCode::SUCCESS
            }
            Err(err) => {
                eprintln!("arch_guard: {err}");
                ExitCode::FAILURE
            }
        };
    }

    let mut total_violations = 0usize;

    for spec in ALL_RULES {
        if let Some(selected) = &config.only {
            if !selected.contains(spec.name) {
                continue;
            }
        }
        let report = (spec.run)(&snapshot);
        if !report.violations.is_empty() {
            total_violations += report.violations.len();
            eprintln!(
                "arch_guard failed: {} violation(s) in rule `{}`:",
                report.violations.len(),
                spec.name
            );
            for violation in &report.violations {
                eprintln!("  {violation}");
            }
        } else {
            let suffix = report
                .detail
                .as_deref()
                .map(|d| format!("; {d}"))
                .unwrap_or_default();
            println!(
                "arch_guard passed ({}): scanned {} files (0 violations{suffix})",
                spec.name, report.scanned_files
            );
        }
    }

    if total_violations > 0 {
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

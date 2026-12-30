mod rules;
mod violation;
mod workspace;

use std::path::PathBuf;
use std::process::ExitCode;

use rules::pure_mod_rs;

const ALL_RULES: &[&str] = &[pure_mod_rs::RULE_NAME];

struct CliConfig {
    root: PathBuf,
    only: Option<String>,
    list: bool,
    help: bool,
}

fn parse_args() -> Result<CliConfig, String> {
    let mut root = PathBuf::from(".");
    let mut only = None;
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
                if !ALL_RULES.contains(&value.as_str()) {
                    return Err(format!(
                        "unknown rule `{value}`; available rules: {}",
                        ALL_RULES.join(", ")
                    ));
                }
                only = Some(value);
            }
            "--list" => list = true,
            "-h" | "--help" => help = true,
            other => return Err(format!("unknown argument `{other}`")),
        }
    }

    Ok(CliConfig {
        root,
        only,
        list,
        help,
    })
}

fn print_usage() {
    println!(
        "Usage: arch_guard [--root <dir>] [--only <rule>] [--list]\n\n\
         Rules:\n  - pure_mod_rs  Enforce pure barrel `mod.rs` files with dual ratchets"
    );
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
        for rule in ALL_RULES {
            println!("{rule}");
        }
        return ExitCode::SUCCESS;
    }

    let run_pure_mod_rs = config
        .only
        .as_deref()
        .is_none_or(|rule| rule == pure_mod_rs::RULE_NAME);

    if run_pure_mod_rs {
        let report = rules::check_pure_mod_rs(&config.root);
        if !report.violations.is_empty() {
            eprintln!(
                "arch_guard failed: {} violation(s) in rule `{}`:",
                report.violations.len(),
                pure_mod_rs::RULE_NAME
            );
            for violation in &report.violations {
                eprintln!("  {violation}");
            }
            return ExitCode::FAILURE;
        }
        println!(
            "arch_guard passed ({}): scanned {} mod.rs files (0 violations; legacy allowlists: {} item, {} private-use)",
            pure_mod_rs::RULE_NAME,
            report.scanned_files,
            report.allowlisted_item_files,
            report.allowlisted_private_use_files
        );
    }

    ExitCode::SUCCESS
}

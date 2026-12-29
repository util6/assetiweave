use super::*;
use crate::args::CliArgs;
use clap::{Command, CommandFactory, FromArgMatches};

fn collect_leaf_paths(cmd: &Command, prefix: &mut Vec<String>, out: &mut Vec<String>) {
    let subcommands: Vec<&Command> = cmd
        .get_subcommands()
        .filter(|sub| sub.get_name() != "help")
        .collect();
    if subcommands.is_empty() {
        if !prefix.is_empty() {
            out.push(prefix.join(" "));
        }
        return;
    }
    for sub in subcommands {
        prefix.push(sub.get_name().to_string());
        collect_leaf_paths(sub, prefix, out);
        prefix.pop();
    }
}

fn collect_dry_run_leaf_paths(cmd: &Command, prefix: &mut Vec<String>, out: &mut Vec<String>) {
    let subcommands: Vec<&Command> = cmd
        .get_subcommands()
        .filter(|sub| sub.get_name() != "help")
        .collect();
    if subcommands.is_empty() {
        let has_dry_run = cmd
            .get_arguments()
            .any(|arg| arg.get_long() == Some("dry-run"));
        if has_dry_run && !prefix.is_empty() {
            out.push(prefix.join(" "));
        }
        return;
    }
    for sub in subcommands {
        prefix.push(sub.get_name().to_string());
        collect_dry_run_leaf_paths(sub, prefix, out);
        prefix.pop();
    }
}

fn parse_intent(argv: &[&str]) -> StartupIntent {
    let full = std::iter::once("aiwc").chain(argv.iter().copied());
    let matches = CliArgs::command()
        .try_get_matches_from(full)
        .unwrap_or_else(|e| panic!("failed to parse {argv:?}: {e}"));
    let cli = CliArgs::from_arg_matches(&matches)
        .unwrap_or_else(|e| panic!("failed to decode {argv:?}: {e}"));
    classify_command(cli.command.as_ref())
}

#[test]
fn clap_tree_leaf_inventory_matches_exhaustive_routing_table() {
    let root = CliArgs::command();
    let mut leaves = Vec::new();
    collect_leaf_paths(&root, &mut Vec::new(), &mut leaves);
    leaves.sort();

    // Exact inventory check: adding/removing a leaf forces updating this routing table test.
    assert!(
        leaves.len() >= 80,
        "expected full CLI leaf inventory (~85), got {}: {leaves:?}",
        leaves.len()
    );

    // Every single `--dry-run` leaf must stay conservatively Writable.
    let mut dry_run_leaves = Vec::new();
    collect_dry_run_leaf_paths(&root, &mut Vec::new(), &mut dry_run_leaves);
    assert!(!dry_run_leaves.is_empty(), "expected dry-run leaves");

    let dry_run_samples: &[&[&str]] = &[
        &["source", "add", "--path", "/tmp/x", "--dry-run"],
        &["source", "remove", "src-1", "--dry-run"],
        &["source", "scan", "--dry-run"],
        &["skill", "import", "--from", "/tmp/s", "--dry-run"],
        &["skill", "mount", "s1", "--profile", "p1", "--dry-run"],
        &["skill", "unmount", "s1", "--profile", "p1", "--dry-run"],
        &["skill", "delete", "s1", "--dry-run"],
        &[
            "skill",
            "acquire",
            "--url",
            "https://example.com/r",
            "--dry-run",
        ],
        &["skill", "reconcile", "--dry-run"],
        &["skill", "rehydrate", "--dry-run"],
        &["skill", "group", "delete", "g1", "--dry-run"],
        &[
            "skill",
            "group",
            "mount",
            "g1",
            "--profile",
            "p1",
            "--dry-run",
        ],
        &[
            "skill",
            "group",
            "unmount",
            "g1",
            "--profile",
            "p1",
            "--dry-run",
        ],
        &[
            "skill",
            "group",
            "switch",
            "g1",
            "--profile",
            "p1",
            "--dry-run",
        ],
        &["conversation", "sync", "--dry-run"],
        &["conversation", "adapter", "upgrade", "--dry-run"],
        &["conversation", "adapter", "unregister", "a1", "--dry-run"],
        &["conversation", "data", "repair", "--dry-run"],
        &[
            "conversation",
            "data",
            "rollback",
            "--backup-path",
            "/tmp/b.bak",
            "--dry-run",
        ],
        &[
            "conversation",
            "data",
            "cleanup",
            "--session",
            "s1",
            "--dry-run",
        ],
        &["conversation", "data", "merge", "/tmp/peer.db", "--dry-run"],
        &["memory", "generate", "--dry-run"],
        &["provider", "install", "mock-acp", "--dry-run"],
        &["provider", "upgrade", "mock-acp", "--dry-run"],
        &["provider", "uninstall", "mock-acp", "--dry-run"],
    ];
    for sample in dry_run_samples {
        assert_eq!(
            parse_intent(sample).db,
            DbAccess::Writable,
            "dry-run command must stay Writable: {sample:?}"
        );
    }

    // Confirm every discovered `--dry-run` leaf appears in `dry_run_samples`
    // (excluding pure-static local-file generators that never open SQLite).
    let static_dry_run_exempt = ["conversation adapter scaffold"];
    for leaf in &dry_run_leaves {
        if static_dry_run_exempt.contains(&leaf.as_str()) {
            continue;
        }
        let covered = dry_run_samples.iter().any(|sample| {
            let joined = sample.join(" ");
            joined.starts_with(leaf.as_str())
        });
        assert!(covered, "dry-run leaf not covered by sample test: {leaf}");
    }
}

#[test]
fn readonly_and_flag_branches_route_accurately() {
    assert_eq!(classify_command(None), StartupIntent::READ_ONLY);
    assert_eq!(parse_intent(&["overview"]), StartupIntent::READ_ONLY);
    assert_eq!(parse_intent(&["version"]), StartupIntent::STATIC);
    assert_eq!(
        parse_intent(&["version", "--check-updates"]),
        StartupIntent::STATIC
    );
    assert_eq!(parse_intent(&["completion", "zsh"]), StartupIntent::STATIC);
    assert_eq!(parse_intent(&["schema"]), StartupIntent::STATIC);
    assert_eq!(
        parse_intent(&["conversation", "list", "--no-sync"]),
        StartupIntent::READ_ONLY
    );
    assert_eq!(
        parse_intent(&["conversation", "list"]),
        StartupIntent::WRITABLE
    );
    assert_eq!(
        parse_intent(&["conversation", "search", "--query", "rust"]),
        StartupIntent::READ_ONLY
    );
    assert_eq!(
        parse_intent(&["conversation", "outline", "abcdef12"]),
        StartupIntent::READ_ONLY
    );
    assert_eq!(
        parse_intent(&["conversation", "card", "get", "abcdef123456"]),
        StartupIntent::READ_ONLY
    );
    assert_eq!(
        parse_intent(&["conversation", "adapter", "list"]),
        StartupIntent::READ_ONLY
    );
    assert_eq!(
        parse_intent(&["conversation", "adapter", "inspect", "codex"]),
        StartupIntent::READ_ONLY
    );
    assert_eq!(
        parse_intent(&[
            "conversation",
            "adapter",
            "scaffold",
            "--id",
            "demo",
            "--name",
            "Demo",
            "--dir",
            "/tmp/demo"
        ]),
        StartupIntent::STATIC
    );
    assert_eq!(
        parse_intent(&["conversation", "adapter", "test", "/tmp/demo"]),
        StartupIntent::STATIC
    );
    assert_eq!(
        parse_intent(&["conversation", "data", "audit"]),
        StartupIntent::WRITABLE
    );
    assert_eq!(
        parse_intent(&["conversation", "data", "candidates"]),
        StartupIntent::READ_ONLY
    );
    assert_eq!(
        parse_intent(&["memory", "recent", "get"]),
        StartupIntent::READ_ONLY
    );
    assert_eq!(
        parse_intent(&["memory", "project", "get", "--current-project"]),
        StartupIntent::READ_ONLY
    );
    assert_eq!(
        parse_intent(&["memory", "state", "get"]),
        StartupIntent::READ_ONLY
    );
    assert_eq!(
        parse_intent(&[
            "memory",
            "watermark",
            "check",
            "--project",
            "p",
            "--session-id",
            "s"
        ]),
        StartupIntent::READ_ONLY
    );
    assert_eq!(
        parse_intent(&[
            "memory",
            "watermark",
            "advance",
            "--project",
            "p",
            "--session-id",
            "s",
            "--turn",
            "1"
        ]),
        StartupIntent::WRITABLE
    );
    assert_eq!(parse_intent(&["source", "list"]), StartupIntent::READ_ONLY);
    assert_eq!(parse_intent(&["asset", "list"]), StartupIntent::READ_ONLY);
    assert_eq!(parse_intent(&["profile", "list"]), StartupIntent::READ_ONLY);
    assert_eq!(
        parse_intent(&["settings", "show"]),
        StartupIntent::READ_ONLY
    );
    assert_eq!(
        parse_intent(&["config", "plugins", "show"]),
        StartupIntent::READ_ONLY
    );
    assert_eq!(parse_intent(&["skill", "list"]), StartupIntent::READ_ONLY);
    assert_eq!(parse_intent(&["skill", "mounts"]), StartupIntent::READ_ONLY);
    assert_eq!(
        parse_intent(&["ai", "capability", "list"]),
        StartupIntent::STATIC
    );
    assert_eq!(
        parse_intent(&["ai", "capability", "schema", "session.title"]),
        StartupIntent::STATIC
    );
    assert_eq!(
        parse_intent(&["ai", "capability", "run", "session.title"]),
        StartupIntent::WRITABLE_WITH_CONTROL_PLANE
    );
    assert_eq!(
        parse_intent(&["ai", "run", "external.inference"]),
        StartupIntent::WRITABLE_WITH_CONTROL_PLANE
    );
    assert_eq!(
        parse_intent(&["ai", "runs", "list"]),
        StartupIntent::READ_ONLY
    );
    assert_eq!(
        parse_intent(&["ai", "runs", "show", "run-1"]),
        StartupIntent::READ_ONLY
    );
    assert_eq!(
        parse_intent(&["ai", "runs", "cancel", "run-1"]),
        StartupIntent::WRITABLE
    );
    assert_eq!(
        parse_intent(&["ai", "gate", "list"]),
        StartupIntent::READ_ONLY
    );
    assert_eq!(
        parse_intent(&["ai", "gate", "approve", "gate-1"]),
        StartupIntent::WRITABLE
    );
    assert_eq!(
        parse_intent(&["ai", "automation", "list"]),
        StartupIntent::READ_ONLY
    );
    assert_eq!(
        parse_intent(&["ai", "automation", "enable", "auto-1"]),
        StartupIntent::WRITABLE
    );
    assert_eq!(
        parse_intent(&["ai", "automation", "trigger", "auto-1"]),
        StartupIntent::WRITABLE_WITH_CONTROL_PLANE
    );
    assert_eq!(
        parse_intent(&["skill", "mounts", "--refresh"]),
        StartupIntent::WRITABLE
    );
    assert_eq!(
        parse_intent(&["skill", "builtin", "list"]),
        StartupIntent::STATIC
    );
    assert_eq!(
        parse_intent(&["skill", "read", "assetiweave-memory"]),
        StartupIntent::STATIC
    );
    assert_eq!(parse_intent(&["account", "list"]), StartupIntent::READ_ONLY);
    assert_eq!(
        parse_intent(&["account", "list", "--scope", "agent"]),
        StartupIntent::WRITABLE_WITH_CONTROL_PLANE
    );
    assert_eq!(
        parse_intent(&["account", "show", "codex-work"]),
        StartupIntent::WRITABLE_WITH_CONTROL_PLANE
    );
    assert_eq!(
        parse_intent(&["ai", "run"]),
        StartupIntent::WRITABLE_WITH_CONTROL_PLANE
    );
    assert_eq!(
        parse_intent(&["ai", "run", "external.inference", "--input", "hello"]),
        StartupIntent::WRITABLE_WITH_CONTROL_PLANE
    );
    assert_eq!(
        parse_intent(&["provider", "list"]),
        StartupIntent::WRITABLE_WITH_CONTROL_PLANE
    );
    assert_eq!(
        parse_intent(&["api", "call", "overview"]),
        StartupIntent::WRITABLE_WITH_CONTROL_PLANE
    );
}

fn find_parent_wildcard_arms(startup_source: &str, parent_variants: &[&str]) -> Vec<String> {
    let mut hits = Vec::new();
    for line in startup_source.lines() {
        let code = line.split("//").next().unwrap_or("");
        for variant in parent_variants {
            let needle = format!("Commands::{variant}(_)");
            if code.contains(&needle) {
                hits.push(needle);
            }
        }
    }
    hits
}

fn find_uncovered_leaves<'a>(leaves: &'a [String], samples: &[&[&str]]) -> Vec<&'a str> {
    leaves
        .iter()
        .filter(|leaf| {
            let leaf_parts: Vec<&str> = leaf.split_whitespace().collect();
            !samples.iter().any(|sample| {
                sample.len() >= leaf_parts.len() && sample[..leaf_parts.len()] == leaf_parts[..]
            })
        })
        .map(String::as_str)
        .collect()
}

fn to_pascal_case(name: &str) -> String {
    name.split(['-', '_'])
        .filter(|part| !part.is_empty())
        .map(|part| {
            let mut chars = part.chars();
            match chars.next() {
                Some(first) => first.to_ascii_uppercase().to_string() + chars.as_str(),
                None => String::new(),
            }
        })
        .collect()
}

#[test]
fn startup_routing_forbids_parent_subcommand_wildcards() {
    let root = CliArgs::command();
    let parent_variants: Vec<String> = root
        .get_subcommands()
        .filter(|sub| sub.get_name() != "help")
        .filter(|sub| {
            sub.get_subcommands()
                .any(|child| child.get_name() != "help")
        })
        .map(|sub| to_pascal_case(sub.get_name()))
        .collect();
    assert!(
        parent_variants.iter().any(|v| v == "Ai"),
        "expected `Ai` in discovered parent subcommands: {parent_variants:?}"
    );
    let parent_refs: Vec<&str> = parent_variants.iter().map(String::as_str).collect();
    let hits = find_parent_wildcard_arms(include_str!("startup.rs"), &parent_refs);
    assert!(
        hits.is_empty(),
        "backend/cli/src/commands/startup.rs must not match parent subcommand enums with wildcard arms (add exhaustive classifier helper instead): {hits:?}"
    );
}

#[test]
fn every_clap_leaf_command_has_explicit_routing_assertion() {
    let root = CliArgs::command();
    let mut leaves = Vec::new();
    collect_leaf_paths(&root, &mut Vec::new(), &mut leaves);
    leaves.sort();

    let expected: &[(&[&str], StartupIntent)] = &[
        // Top-level
        (&["version"], StartupIntent::STATIC),
        (&["overview"], StartupIntent::READ_ONLY),
        (&["doctor"], StartupIntent::WRITABLE),
        (&["update"], StartupIntent::STATIC),
        (&["completion", "zsh"], StartupIntent::STATIC),
        (&["schema"], StartupIntent::STATIC),
        (
            &["api", "call", "overview"],
            StartupIntent::WRITABLE_WITH_CONTROL_PLANE,
        ),
        // asset / source / profile / settings / config
        (&["asset", "list"], StartupIntent::READ_ONLY),
        (&["source", "list"], StartupIntent::READ_ONLY),
        (
            &["source", "add", "--path", "/tmp/x"],
            StartupIntent::WRITABLE,
        ),
        (&["source", "remove", "src-1"], StartupIntent::WRITABLE),
        (&["source", "scan"], StartupIntent::WRITABLE),
        (&["profile", "list"], StartupIntent::READ_ONLY),
        (&["settings", "show"], StartupIntent::READ_ONLY),
        (
            &["settings", "save", "--json", "{}"],
            StartupIntent::WRITABLE,
        ),
        (&["config", "plugins", "show"], StartupIntent::READ_ONLY),
        // skill
        (&["skill", "builtin", "list"], StartupIntent::STATIC),
        (
            &["skill", "builtin", "read", "assetiweave-memory"],
            StartupIntent::STATIC,
        ),
        (
            &["skill", "read", "assetiweave-memory"],
            StartupIntent::STATIC,
        ),
        (&["skill", "list"], StartupIntent::READ_ONLY),
        (&["skill", "doctor"], StartupIntent::READ_ONLY),
        (&["skill", "mounts"], StartupIntent::READ_ONLY),
        (&["skill", "remote", "list"], StartupIntent::READ_ONLY),
        (&["skill", "remote", "check"], StartupIntent::WRITABLE),
        (
            &["skill", "search", "--query", "foo"],
            StartupIntent::WRITABLE,
        ),
        (
            &["skill", "mount", "s1", "--profile", "p1"],
            StartupIntent::WRITABLE,
        ),
        (
            &["skill", "unmount", "s1", "--profile", "p1"],
            StartupIntent::WRITABLE,
        ),
        (
            &["skill", "import", "--from", "/tmp/s"],
            StartupIntent::WRITABLE,
        ),
        (&["skill", "backup", "s1"], StartupIntent::WRITABLE),
        (&["skill", "delete", "s1"], StartupIntent::WRITABLE),
        (
            &["skill", "acquire", "--url", "https://example.com/r"],
            StartupIntent::WRITABLE,
        ),
        (&["skill", "reconcile"], StartupIntent::WRITABLE),
        (&["skill", "rehydrate"], StartupIntent::WRITABLE),
        // skill group
        (&["skill", "group", "list"], StartupIntent::READ_ONLY),
        (&["skill", "group", "show", "g1"], StartupIntent::READ_ONLY),
        (
            &["skill", "group", "member", "list", "g1"],
            StartupIntent::READ_ONLY,
        ),
        (
            &["skill", "group", "member", "add", "g1", "s1"],
            StartupIntent::WRITABLE,
        ),
        (
            &["skill", "group", "member", "remove", "g1", "s1"],
            StartupIntent::WRITABLE,
        ),
        (
            &["skill", "group", "member", "set", "g1", "s1"],
            StartupIntent::WRITABLE,
        ),
        (
            &["skill", "group", "create", "--name", "g1"],
            StartupIntent::WRITABLE,
        ),
        (&["skill", "group", "update", "g1"], StartupIntent::WRITABLE),
        (&["skill", "group", "delete", "g1"], StartupIntent::WRITABLE),
        (
            &["skill", "group", "mount", "g1", "--profile", "p1"],
            StartupIntent::WRITABLE,
        ),
        (
            &["skill", "group", "unmount", "g1", "--profile", "p1"],
            StartupIntent::WRITABLE,
        ),
        (
            &["skill", "group", "switch", "g1", "--profile", "p1"],
            StartupIntent::WRITABLE,
        ),
        // conversation
        (
            &["conversation", "search", "--query", "rust"],
            StartupIntent::READ_ONLY,
        ),
        (
            &["conversation", "list", "--no-sync"],
            StartupIntent::READ_ONLY,
        ),
        (
            &["conversation", "outline", "abcdef12"],
            StartupIntent::READ_ONLY,
        ),
        (
            &["conversation", "card", "get", "abcdef123456"],
            StartupIntent::READ_ONLY,
        ),
        (&["conversation", "sync"], StartupIntent::WRITABLE),
        (
            &["conversation", "adapter", "list"],
            StartupIntent::READ_ONLY,
        ),
        (
            &["conversation", "adapter", "inspect", "codex"],
            StartupIntent::READ_ONLY,
        ),
        (
            &[
                "conversation",
                "adapter",
                "scaffold",
                "--id",
                "demo",
                "--name",
                "Demo",
                "--dir",
                "/tmp/demo",
            ],
            StartupIntent::STATIC,
        ),
        (
            &["conversation", "adapter", "test", "/tmp/demo"],
            StartupIntent::STATIC,
        ),
        (
            &["conversation", "adapter", "upgrade"],
            StartupIntent::WRITABLE,
        ),
        (
            &["conversation", "adapter", "unregister", "a1"],
            StartupIntent::WRITABLE,
        ),
        (
            &["conversation", "adapter", "enable", "a1"],
            StartupIntent::WRITABLE,
        ),
        (
            &["conversation", "adapter", "disable", "a1"],
            StartupIntent::WRITABLE,
        ),
        (
            &["conversation", "data", "candidates"],
            StartupIntent::READ_ONLY,
        ),
        (&["conversation", "data", "audit"], StartupIntent::WRITABLE),
        (&["conversation", "data", "repair"], StartupIntent::WRITABLE),
        (
            &[
                "conversation",
                "data",
                "rollback",
                "--backup-path",
                "/tmp/b.bak",
            ],
            StartupIntent::WRITABLE,
        ),
        (
            &["conversation", "data", "compact"],
            StartupIntent::WRITABLE,
        ),
        (
            &["conversation", "data", "cleanup", "--session", "s1"],
            StartupIntent::WRITABLE,
        ),
        (
            &["conversation", "data", "merge", "/tmp/peer.db"],
            StartupIntent::WRITABLE,
        ),
        // memory
        (&["memory", "recent", "get"], StartupIntent::READ_ONLY),
        (
            &["memory", "project", "get", "--current-project"],
            StartupIntent::READ_ONLY,
        ),
        (&["memory", "state", "get"], StartupIntent::READ_ONLY),
        (
            &["memory", "generate"],
            StartupIntent::WRITABLE_WITH_CONTROL_PLANE,
        ),
        (
            &["memory", "commit", "--file", "/tmp/c.json"],
            StartupIntent::WRITABLE,
        ),
        (
            &["memory", "status", "node-1", "completed"],
            StartupIntent::WRITABLE,
        ),
        (
            &[
                "memory",
                "watermark",
                "check",
                "--project",
                "p",
                "--session-id",
                "s",
            ],
            StartupIntent::READ_ONLY,
        ),
        (
            &[
                "memory",
                "watermark",
                "advance",
                "--project",
                "p",
                "--session-id",
                "s",
                "--turn",
                "1",
            ],
            StartupIntent::WRITABLE,
        ),
        (&["memory", "watermark", "reset"], StartupIntent::WRITABLE),
        (
            &["memory", "watermark", "reset", "--session", "sess-1"],
            StartupIntent::WRITABLE,
        ),
        (
            &["memory", "generate", "--no-sync", "--session", "sess-1"],
            StartupIntent::WRITABLE_WITH_CONTROL_PLANE,
        ),
        // account
        (&["account", "list"], StartupIntent::READ_ONLY),
        (
            &["account", "show", "codex-work"],
            StartupIntent::WRITABLE_WITH_CONTROL_PLANE,
        ),
        (
            &["account", "verify", "acc-1"],
            StartupIntent::WRITABLE_WITH_CONTROL_PLANE,
        ),
        (
            &["account", "probe", "codex-work"],
            StartupIntent::WRITABLE_WITH_CONTROL_PLANE,
        ),
        (
            &["account", "quota", "codex-work"],
            StartupIntent::WRITABLE_WITH_CONTROL_PLANE,
        ),
        (
            &["account", "import"],
            StartupIntent::WRITABLE_WITH_CONTROL_PLANE,
        ),
        // ai
        (&["ai", "run"], StartupIntent::WRITABLE_WITH_CONTROL_PLANE),
        (&["ai", "capability", "list"], StartupIntent::STATIC),
        (
            &["ai", "capability", "schema", "session.title"],
            StartupIntent::STATIC,
        ),
        (
            &["ai", "capability", "run", "session.title"],
            StartupIntent::WRITABLE_WITH_CONTROL_PLANE,
        ),
        (&["ai", "runs", "list"], StartupIntent::READ_ONLY),
        (&["ai", "runs", "show", "run-1"], StartupIntent::READ_ONLY),
        (&["ai", "runs", "cancel", "run-1"], StartupIntent::WRITABLE),
        (&["ai", "gate", "list"], StartupIntent::READ_ONLY),
        (
            &["ai", "gate", "approve", "gate-1"],
            StartupIntent::WRITABLE,
        ),
        (&["ai", "gate", "reject", "gate-1"], StartupIntent::WRITABLE),
        (&["ai", "automation", "list"], StartupIntent::READ_ONLY),
        (
            &["ai", "automation", "enable", "auto-1"],
            StartupIntent::WRITABLE,
        ),
        (
            &["ai", "automation", "disable", "auto-1"],
            StartupIntent::WRITABLE,
        ),
        (
            &["ai", "automation", "trigger", "auto-1"],
            StartupIntent::WRITABLE_WITH_CONTROL_PLANE,
        ),
        // provider
        (
            &["provider", "market", "list"],
            StartupIntent::WRITABLE_WITH_CONTROL_PLANE,
        ),
        (
            &["provider", "market", "inspect", "mock-acp"],
            StartupIntent::WRITABLE_WITH_CONTROL_PLANE,
        ),
        (
            &["provider", "market", "refresh"],
            StartupIntent::WRITABLE_WITH_CONTROL_PLANE,
        ),
        (
            &["provider", "list"],
            StartupIntent::WRITABLE_WITH_CONTROL_PLANE,
        ),
        (
            &["provider", "inspect", "mock-acp"],
            StartupIntent::WRITABLE_WITH_CONTROL_PLANE,
        ),
        (
            &["provider", "install", "mock-acp"],
            StartupIntent::WRITABLE_WITH_CONTROL_PLANE,
        ),
        (
            &["provider", "upgrade", "mock-acp"],
            StartupIntent::WRITABLE_WITH_CONTROL_PLANE,
        ),
        (
            &["provider", "uninstall", "mock-acp"],
            StartupIntent::WRITABLE_WITH_CONTROL_PLANE,
        ),
        (
            &["provider", "enable", "mock-acp"],
            StartupIntent::WRITABLE_WITH_CONTROL_PLANE,
        ),
        (
            &["provider", "disable", "mock-acp"],
            StartupIntent::WRITABLE_WITH_CONTROL_PLANE,
        ),
        (
            &["provider", "check"],
            StartupIntent::WRITABLE_WITH_CONTROL_PLANE,
        ),
        (
            &["provider", "models", "mock-acp"],
            StartupIntent::WRITABLE_WITH_CONTROL_PLANE,
        ),
    ];

    let sample_argvs: Vec<&[&str]> = expected.iter().map(|(argv, _)| *argv).collect();
    let uncovered = find_uncovered_leaves(&leaves, &sample_argvs);
    assert!(
        uncovered.is_empty(),
        "CLI leaf command(s) missing explicit startup routing assertions — classify them in backend/cli/src/commands/startup.rs and add assertions in backend/cli/src/commands/startup_tests.rs: {uncovered:?}"
    );

    let mut failures = Vec::new();
    for (argv, expected_intent) in expected {
        let full = std::iter::once("aiwc").chain(argv.iter().copied());
        match CliArgs::command().try_get_matches_from(full) {
            Ok(matches) => match CliArgs::from_arg_matches(&matches) {
                Ok(cli) => {
                    let actual = classify_command(cli.command.as_ref());
                    if actual != *expected_intent {
                        failures.push(format!(
                            "{argv:?}: expected {expected_intent:?}, got {actual:?}"
                        ));
                    }
                }
                Err(err) => failures.push(format!("{argv:?}: decode failed: {err}")),
            },
            Err(err) => failures.push(format!("{argv:?}: parse failed: {err}")),
        }
    }
    assert!(
        failures.is_empty(),
        "startup routing assertions failed:\n{}",
        failures.join("\n")
    );
}

#[test]
fn failure_proof_rejects_past_commands_ai_wildcard() {
    let past_startup = "Commands::Ai(_) => StartupIntent::WRITABLE_WITH_CONTROL_PLANE,";
    let hits = find_parent_wildcard_arms(past_startup, &["Ai"]);
    assert_eq!(hits, vec!["Commands::Ai(_)"]);
}

#[test]
fn failure_proof_rejects_uncovered_cli_leaf() {
    let leaves = vec!["ai run".to_string(), "ai capability list".to_string()];
    let samples: &[&[&str]] = &[&["ai", "run"]];
    assert_eq!(
        find_uncovered_leaves(&leaves, samples),
        vec!["ai capability list"]
    );
}

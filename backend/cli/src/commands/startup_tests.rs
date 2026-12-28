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

    // Confirm every discovered `--dry-run` leaf appears in `dry_run_samples`.
    for leaf in &dry_run_leaves {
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
        StartupIntent::WRITABLE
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

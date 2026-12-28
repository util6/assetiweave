use std::io::Cursor;

use asset_service::ai_orchestration::{AiOrchestrationRuntime, CapabilityId};
use clap::{CommandFactory, Parser};

use super::*;
use crate::args::CliArgs;

#[test]
fn parses_only_stateless_slots() {
    assert_eq!(
        parse_stateless_slot("external.inference").expect("external.inference"),
        AiBusinessSlot::ExternalInference
    );
    assert_eq!(
        parse_stateless_slot("translation.card").expect("translation.card"),
        AiBusinessSlot::TranslationCard
    );
    assert!(parse_stateless_slot("memory.recall").is_err());
    assert!(parse_stateless_slot("unknown.slot").is_err());
}

#[test]
fn resolves_prompt_from_flag_or_stdin_and_rejects_empty() {
    let mut empty = Cursor::new(b"");
    assert_eq!(
        resolve_prompt(Some("hello".to_string()), &mut empty).expect("flag"),
        "hello"
    );

    let mut piped = Cursor::new(b"from stdin\n");
    assert_eq!(
        resolve_prompt(None, &mut piped).expect("stdin"),
        "from stdin\n"
    );

    let mut blank = Cursor::new(b"   \n\t ");
    assert!(resolve_prompt(None, &mut blank).is_err());
    let mut empty_again = Cursor::new(b"");
    assert!(resolve_prompt(Some("   ".to_string()), &mut empty_again).is_err());
}

#[test]
fn ai_run_exposes_no_provider_model_or_protocol_flags() {
    let root = CliArgs::command();
    let ai = root.find_subcommand("ai").expect("ai subcommand");
    let run = ai.find_subcommand("run").expect("ai run subcommand");
    for forbidden in ["instance", "model", "protocol", "wire-api"] {
        assert!(
            run.get_arguments()
                .all(|arg| arg.get_long() != Some(forbidden)),
            "aiwc ai run must not expose --{forbidden}"
        );
    }
}

#[test]
fn parses_ai_capability_subcommands() {
    let list = CliArgs::try_parse_from(["aiwc", "ai", "capability", "list"]).expect("list");
    assert!(matches!(
        list.command,
        Some(crate::args::Commands::Ai(AiArgs {
            command: AiCommand::Capability(crate::args::ai::AiCapabilityArgs {
                command: AiCapabilityCommand::List
            })
        }))
    ));

    let schema = CliArgs::try_parse_from(["aiwc", "ai", "capability", "schema", "session.title"])
        .expect("schema");
    assert!(matches!(
        schema.command,
        Some(crate::args::Commands::Ai(AiArgs {
            command: AiCommand::Capability(crate::args::ai::AiCapabilityArgs {
                command: AiCapabilityCommand::Schema { ref capability_id }
            })
        })) if capability_id == "session.title"
    ));

    let run = CliArgs::try_parse_from([
        "aiwc",
        "ai",
        "capability",
        "run",
        "context.handoff",
        "--input",
        "@snap.json",
    ])
    .expect("run");
    assert!(matches!(
        run.command,
        Some(crate::args::Commands::Ai(AiArgs {
            command: AiCommand::Capability(crate::args::ai::AiCapabilityArgs {
                command: AiCapabilityCommand::Run { ref capability_id, ref input }
            })
        })) if capability_id == "context.handoff" && input.as_deref() == Some("@snap.json")
    ));
}

#[test]
fn resolves_capability_input_from_literal_file_or_stdin_and_rejects_bad_json() {
    let mut empty = Cursor::new(b"");
    let lit = resolve_capability_input(Some(r#"{"text":"hi"}"#.to_string()), &mut empty)
        .expect("literal json");
    assert_eq!(lit["text"], "hi");

    let mut piped = Cursor::new(br#"{"firstPrompt":"demo"}"#);
    let from_stdin = resolve_capability_input(None, &mut piped).expect("stdin json");
    assert_eq!(from_stdin["firstPrompt"], "demo");

    let tmp = tempfile::NamedTempFile::new().expect("temp file");
    std::fs::write(tmp.path(), r#"{"sessionSnapshot":"done"}"#).expect("write json");
    let from_file =
        resolve_capability_input(Some(format!("@{}", tmp.path().display())), &mut empty)
            .expect("file json");
    assert_eq!(from_file["sessionSnapshot"], "done");

    assert!(resolve_capability_input(Some("{bad".to_string()), &mut empty).is_err());
    assert!(resolve_capability_input(Some("@".to_string()), &mut empty).is_err());
    assert!(
        resolve_capability_input(Some("@/does/not/exist.json".to_string()), &mut empty).is_err()
    );
}

#[test]
fn default_registry_exposes_all_four_wave2_capabilities_with_schemas() {
    let runtime = AiOrchestrationRuntime::new();
    let registry = runtime.registry();
    let ids: Vec<String> = registry
        .list_summaries()
        .into_iter()
        .map(|s| s.id)
        .collect();
    assert_eq!(
        ids,
        vec![
            "context.handoff",
            "conversation.topic_grouping",
            "memory.cognition",
            "memory.recall",
            "prompt.optimization",
            "session.title",
            "translation.card"
        ]
    );
    for id in &ids {
        let view = registry
            .schema_view(&CapabilityId::parse(id).expect("valid id"))
            .expect("schema view");
        assert_eq!(view.capability_id, *id);
        assert_eq!(view.input_schema["type"], "object");
        assert_eq!(view.output_schema["type"], "object");
    }
    let missing = registry
        .schema_view(&CapabilityId::parse("no.such.capability").expect("valid id"))
        .expect_err("unknown id must fail");
    assert_eq!(missing.code(), "not_found");
}

#[test]
fn parses_ai_runs_and_gate_subcommands() {
    let list_runs = CliArgs::try_parse_from([
        "aiwc",
        "ai",
        "runs",
        "list",
        "--capability",
        "memory.cognition",
        "--status",
        "running",
        "--limit",
        "10",
    ])
    .expect("runs list");
    assert!(matches!(
        list_runs.command,
        Some(crate::args::Commands::Ai(AiArgs {
            command: AiCommand::Runs(crate::args::ai::AiRunsArgs {
                command: AiRunsCommand::List {
                    ref capability,
                    ref status,
                    limit: Some(10),
                }
            })
        })) if capability.as_deref() == Some("memory.cognition") && status.as_deref() == Some("running")
    ));

    let show = CliArgs::try_parse_from(["aiwc", "ai", "runs", "show", "run-123"]).expect("show");
    assert!(matches!(
        show.command,
        Some(crate::args::Commands::Ai(AiArgs {
            command: AiCommand::Runs(crate::args::ai::AiRunsArgs {
                command: AiRunsCommand::Show { ref run_id }
            })
        })) if run_id == "run-123"
    ));

    let cancel =
        CliArgs::try_parse_from(["aiwc", "ai", "runs", "cancel", "run-123"]).expect("cancel");
    assert!(matches!(
        cancel.command,
        Some(crate::args::Commands::Ai(AiArgs {
            command: AiCommand::Runs(crate::args::ai::AiRunsArgs {
                command: AiRunsCommand::Cancel { ref run_id }
            })
        })) if run_id == "run-123"
    ));

    let list_gates = CliArgs::try_parse_from([
        "aiwc", "ai", "gate", "list", "--run-id", "run-123", "--status", "pending", "--limit", "5",
    ])
    .expect("gate list");
    assert!(matches!(
        list_gates.command,
        Some(crate::args::Commands::Ai(AiArgs {
            command: AiCommand::Gate(crate::args::ai::AiGateArgs {
                command: AiGateCommand::List {
                    ref run_id,
                    ref status,
                    limit: Some(5),
                }
            })
        })) if run_id.as_deref() == Some("run-123") && status.as_deref() == Some("pending")
    ));

    let approve = CliArgs::try_parse_from([
        "aiwc",
        "ai",
        "gate",
        "approve",
        "gate-1",
        "--note",
        "looks good",
    ])
    .expect("gate approve");
    assert!(matches!(
        approve.command,
        Some(crate::args::Commands::Ai(AiArgs {
            command: AiCommand::Gate(crate::args::ai::AiGateArgs {
                command: AiGateCommand::Approve { ref gate_id, ref note }
            })
        })) if gate_id == "gate-1" && note.as_deref() == Some("looks good")
    ));

    let reject =
        CliArgs::try_parse_from(["aiwc", "ai", "gate", "reject", "gate-2"]).expect("gate reject");
    assert!(matches!(
        reject.command,
        Some(crate::args::Commands::Ai(AiArgs {
            command: AiCommand::Gate(crate::args::ai::AiGateArgs {
                command: AiGateCommand::Reject { ref gate_id, ref note }
            })
        })) if gate_id == "gate-2" && note.is_none()
    ));

    assert!(parse_run_status(Some("awaiting_gate".to_string()))
        .expect("valid")
        .is_some());
    assert!(parse_run_status(Some("bogus".to_string())).is_err());
    assert!(parse_gate_status(Some("pending".to_string()))
        .expect("valid")
        .is_some());
    assert!(parse_gate_status(Some("bogus".to_string())).is_err());
}

#[test]
fn parses_ai_automation_subcommands() {
    let list = CliArgs::try_parse_from([
        "aiwc",
        "ai",
        "automation",
        "list",
        "--capability",
        "conversation.topic_grouping",
        "--enabled-only",
    ])
    .expect("automation list");
    assert!(matches!(
        list.command,
        Some(crate::args::Commands::Ai(AiArgs {
            command: AiCommand::Automation(crate::args::ai::AiAutomationArgs {
                command: AiAutomationCommand::List {
                    ref capability,
                    enabled_only: true,
                }
            })
        })) if capability.as_deref() == Some("conversation.topic_grouping")
    ));

    let enable =
        CliArgs::try_parse_from(["aiwc", "ai", "automation", "enable", "auto-1"]).expect("enable");
    assert!(matches!(
        enable.command,
        Some(crate::args::Commands::Ai(AiArgs {
            command: AiCommand::Automation(crate::args::ai::AiAutomationArgs {
                command: AiAutomationCommand::Enable { ref automation_id }
            })
        })) if automation_id == "auto-1"
    ));

    let disable = CliArgs::try_parse_from(["aiwc", "ai", "automation", "disable", "auto-1"])
        .expect("disable");
    assert!(matches!(
        disable.command,
        Some(crate::args::Commands::Ai(AiArgs {
            command: AiCommand::Automation(crate::args::ai::AiAutomationArgs {
                command: AiAutomationCommand::Disable { ref automation_id }
            })
        })) if automation_id == "auto-1"
    ));

    let trigger =
        CliArgs::try_parse_from(["aiwc", "ai", "automation", "trigger", "auto-1", "--force"])
            .expect("trigger");
    assert!(matches!(
        trigger.command,
        Some(crate::args::Commands::Ai(AiArgs {
            command: AiCommand::Automation(crate::args::ai::AiAutomationArgs {
                command: AiAutomationCommand::Trigger {
                    ref automation_id,
                    force: true,
                }
            })
        })) if automation_id == "auto-1"
    ));
}

fn resolve_clap_subcommand_path<'a>(
    root: &'a clap::Command,
    tokens: &[&str],
) -> Result<&'a clap::Command, String> {
    if tokens.is_empty() {
        return Err("empty subcommand path".to_string());
    }
    let mut current = root;
    let mut walked = Vec::new();
    for &tok in tokens {
        walked.push(tok);
        let Some(next) = current
            .get_subcommands()
            .find(|sub| sub.get_name() == tok || sub.get_all_aliases().any(|alias| alias == tok))
        else {
            return Err(format!(
                "unknown aiwc subcommand path '{}' (failed at '{tok}')",
                walked.join(" ")
            ));
        };
        current = next;
    }
    Ok(current)
}

fn split_simple_tokens(input: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;
    let mut in_token = false;
    for ch in input.chars() {
        if let Some(q) = quote {
            if ch == q {
                quote = None;
            } else {
                current.push(ch);
            }
            continue;
        }
        match ch {
            '\'' | '"' => {
                quote = Some(ch);
                in_token = true;
            }
            ' ' | '\t' => {
                if in_token {
                    tokens.push(std::mem::take(&mut current));
                    in_token = false;
                }
            }
            _ => {
                current.push(ch);
                in_token = true;
            }
        }
    }
    if in_token {
        tokens.push(current);
    }
    tokens
}

fn extract_fenced_aiwc_commands(markdown: &str) -> Vec<(usize, String)> {
    let mut in_fence = false;
    let mut commands = Vec::new();
    for (idx, raw_line) in markdown.lines().enumerate() {
        let trimmed = raw_line.trim();
        if trimmed.starts_with("```") {
            in_fence = !in_fence;
            continue;
        }
        if !in_fence || trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if trimmed.starts_with("aiwc ") {
            commands.push((idx + 1, trimmed.to_string()));
        }
    }
    commands
}

fn strip_inline_shell_comment(line: &str) -> &str {
    let mut quote: Option<char> = None;
    for (idx, ch) in line.char_indices() {
        if let Some(q) = quote {
            if ch == q {
                quote = None;
            }
            continue;
        }
        match ch {
            '\'' | '"' => quote = Some(ch),
            '#' if idx > 0 && line.as_bytes()[idx - 1].is_ascii_whitespace() => {
                return line[..idx].trim_end();
            }
            _ => {}
        }
    }
    line
}

fn validate_skill_aiwc_line(root: &clap::Command, line: &str) -> Result<(), String> {
    let stripped = strip_inline_shell_comment(line.trim());
    let tokens = split_simple_tokens(stripped);
    let Some((exe, rest)) = tokens.split_first() else {
        return Err(format!("empty command line: {line}"));
    };
    if exe != "aiwc" {
        return Err(format!("expected leading 'aiwc': {line}"));
    }
    let mut path_tokens: Vec<&str> = Vec::new();
    let mut current = root;
    for token in rest {
        if token.starts_with('-') || token.starts_with('<') || token.starts_with('[') {
            break;
        }
        let has_children = current
            .get_subcommands()
            .any(|sub| sub.get_name() != "help");
        if !has_children {
            break;
        }
        current = resolve_clap_subcommand_path(current, &[token.as_str()])
            .map_err(|err| format!("{err} in '{line}'"))?;
        path_tokens.push(token.as_str());
    }
    if path_tokens.is_empty() {
        return Err(format!("missing aiwc subcommand in '{line}'"));
    }
    resolve_clap_subcommand_path(root, &path_tokens).map(|_| ())
}

#[test]
fn all_builtin_capability_cli_rules_match_real_clap_tree() {
    let root = CliArgs::command();
    let contracts = asset_service::ai_orchestration::builtin_capability_contracts();
    assert!(
        !contracts.is_empty(),
        "expected registered builtin capabilities"
    );
    let mut checked_rules = 0usize;
    for contract in contracts {
        for rule in contract.tools {
            let prefix_refs: Vec<&str> = rule.prefix.iter().map(String::as_str).collect();
            resolve_clap_subcommand_path(&root, &prefix_refs).unwrap_or_else(|err| {
                panic!(
                    "capability '{}' declares invalid aiwc tool rule {:?}: {err}",
                    contract.id, rule.prefix
                )
            });
            checked_rules += 1;
        }
    }
    assert!(
        checked_rules > 0,
        "expected at least one capability tool rule"
    );
}

#[test]
fn read_only_capability_cli_rules_never_allow_writable_clap_invocations() {
    use crate::commands::startup::{classify_command, DbAccess};
    use asset_core::contracts::{is_command_allowed, CliCommandAction, CliPolicyScope};

    let root = CliArgs::command();
    let samples: &[(&[&str], &[&str])] = &[
        (&["conversation", "list"], &["conversation", "list"]),
        (
            &["conversation", "list"],
            &["conversation", "list", "--no-sync"],
        ),
        (
            &["conversation", "outline"],
            &["conversation", "outline", "abcdef12"],
        ),
        (
            &["conversation", "card", "get"],
            &["conversation", "card", "get", "abcdef123456"],
        ),
        (
            &["conversation", "search"],
            &["conversation", "search", "--query", "rust"],
        ),
        (&["memory", "state", "get"], &["memory", "state", "get"]),
        (&["memory", "recent", "get"], &["memory", "recent", "get"]),
        (
            &["memory", "project", "get"],
            &["memory", "project", "get", "--current-project"],
        ),
        (&["skill", "list"], &["skill", "list"]),
    ];

    let mut checked_samples = 0usize;
    for contract in asset_service::ai_orchestration::builtin_capability_contracts() {
        let read_rules: Vec<_> = contract
            .tools
            .iter()
            .filter(|rule| rule.action == CliCommandAction::Read)
            .cloned()
            .collect();
        if read_rules.is_empty() {
            continue;
        }
        let scope = CliPolicyScope {
            capability_id: contract.id.as_str().to_string(),
            allowed_commands: read_rules.clone(),
            max_output_bytes: 1024,
            expires_at_unix_secs: None,
        };
        for (rule_prefix, argv_refs) in samples {
            let matches_rule = read_rules.iter().any(|rule| {
                rule.prefix.iter().map(String::as_str).collect::<Vec<_>>() == *rule_prefix
            });
            if !matches_rule {
                continue;
            }
            let full_argv = std::iter::once("aiwc").chain(argv_refs.iter().copied());
            let matches = root
                .clone()
                .try_get_matches_from(full_argv)
                .unwrap_or_else(|err| panic!("failed to parse sample {argv_refs:?}: {err}"));
            let cli = <CliArgs as clap::FromArgMatches>::from_arg_matches(&matches)
                .expect("decode CliArgs");
            let intent = classify_command(cli.command.as_ref());
            let argv: Vec<String> = argv_refs.iter().map(|s| (*s).to_string()).collect();
            let allowed = is_command_allowed(&scope, &argv);
            if intent.db == DbAccess::Writable {
                assert!(
                    !allowed,
                    "read-only scope for '{}' must deny writable invocation {argv_refs:?}",
                    contract.id
                );
            } else {
                assert!(
                    allowed,
                    "read-only scope for '{}' should allow read-only invocation {argv_refs:?}",
                    contract.id
                );
            }
            checked_samples += 1;
        }
    }
    assert!(
        checked_samples >= 10,
        "expected comprehensive read-only policy checks, got {checked_samples}"
    );
}

#[test]
fn builtin_skill_markdown_aiwc_commands_match_real_clap_tree() {
    let skills_root =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../builtin-assets/skills");
    let root = CliArgs::command();
    let mut entries: Vec<_> = std::fs::read_dir(&skills_root)
        .expect("read builtin-assets/skills")
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.is_dir())
        .collect();
    entries.sort();

    let mut validated = 0usize;
    let mut failures = Vec::new();
    for dir in entries {
        let skill_md = dir.join("SKILL.md");
        if !skill_md.is_file() {
            continue;
        }
        let content = std::fs::read_to_string(&skill_md).expect("read SKILL.md");
        for (line_no, cmd) in extract_fenced_aiwc_commands(&content) {
            if let Err(err) = validate_skill_aiwc_line(&root, &cmd) {
                failures.push(format!("{}:{}: {err}", skill_md.display(), line_no));
            }
            validated += 1;
        }
    }
    assert!(
        failures.is_empty(),
        "stale aiwc command(s) in builtin-assets/skills:\n{}",
        failures.join("\n")
    );
    assert!(
        validated >= 25,
        "expected at least 25 fenced aiwc commands across builtin skills, got {validated}"
    );
}

#[test]
fn failure_proof_rejects_past_fabricated_conversation_block_get() {
    let root = CliArgs::command();
    let err = resolve_clap_subcommand_path(&root, &["conversation", "block", "get"])
        .expect_err("fabricated `conversation block get` must be rejected");
    assert!(err.contains("block"), "unexpected error: {err}");
}

#[test]
fn failure_proof_rejects_past_stale_skill_commands() {
    let root = CliArgs::command();
    assert!(
        validate_skill_aiwc_line(&root, r#"aiwc conversation session list --query "foo""#).is_err(),
        "stale `conversation session list` must be rejected"
    );
    assert!(
        validate_skill_aiwc_line(&root, "aiwc conversation adapter validate manifest.json")
            .is_err(),
        "stale `conversation adapter validate` must be rejected"
    );
}

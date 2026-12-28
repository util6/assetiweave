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
    let from_file = resolve_capability_input(
        Some(format!("@{}", tmp.path().display())),
        &mut empty,
    )
    .expect("file json");
    assert_eq!(from_file["sessionSnapshot"], "done");

    assert!(resolve_capability_input(Some("{bad".to_string()), &mut empty).is_err());
    assert!(resolve_capability_input(Some("@".to_string()), &mut empty).is_err());
    assert!(resolve_capability_input(Some("@/does/not/exist.json".to_string()), &mut empty).is_err());
}

#[test]
fn default_registry_exposes_all_four_wave2_capabilities_with_schemas() {
    let runtime = AiOrchestrationRuntime::new();
    let registry = runtime.registry();
    let ids: Vec<String> = registry.list_summaries().into_iter().map(|s| s.id).collect();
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
        "aiwc",
        "ai",
        "gate",
        "list",
        "--run-id",
        "run-123",
        "--status",
        "pending",
        "--limit",
        "5",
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

    assert!(parse_run_status(Some("awaiting_gate".to_string())).expect("valid").is_some());
    assert!(parse_run_status(Some("bogus".to_string())).is_err());
    assert!(parse_gate_status(Some("pending".to_string())).expect("valid").is_some());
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

    let trigger = CliArgs::try_parse_from([
        "aiwc",
        "ai",
        "automation",
        "trigger",
        "auto-1",
        "--force",
    ])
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

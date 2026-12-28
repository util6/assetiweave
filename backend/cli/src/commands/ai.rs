use std::io::Read;

use agent_contracts::{AiBusinessSlot, AiWorkloadClass};
use anyhow::Result;
use asset_service::ai_orchestration::{
    AutomationListParams, AutomationToggleParams, AutomationTriggerParams, CapabilityRunParams,
    GateDecideParams, GateDecision, GateListParams, GateStatus, RunIdParams, RunListParams,
    RunStatus,
};

use crate::args::ai::{
    AiArgs, AiAutomationCommand, AiCapabilityCommand, AiCommand, AiGateCommand, AiRunsCommand,
};
use crate::args::OutputFormat;
use crate::error::CliError;
use crate::service::CliService;

const STATELESS_SLOTS_HELP: &str =
    "external.inference, translation.card, prompt.optimization, memory.cognition";

fn parse_stateless_slot(raw: &str) -> Result<AiBusinessSlot> {
    let trimmed = raw.trim();
    let Some(slot) = AiBusinessSlot::parse(trimmed) else {
        return Err(CliError::new_with_hint(
            "INVALID_PARAMETER",
            format!("unknown AI business slot '{trimmed}'"),
            format!("use one of: {STATELESS_SLOTS_HELP}"),
        )
        .into());
    };
    if slot.workload_class() != AiWorkloadClass::StatelessEphemeral {
        return Err(CliError::new_with_hint(
            "INVALID_PARAMETER",
            format!(
                "slot '{}' requires a stateful session and cannot be run via `aiwc ai run`",
                slot.as_str()
            ),
            format!("use a stateless slot: {STATELESS_SLOTS_HELP}"),
        )
        .into());
    }
    Ok(slot)
}

fn resolve_prompt(input: Option<String>, reader: &mut impl Read) -> Result<String> {
    let prompt = match input {
        Some(text) => text,
        None => {
            let mut buffer = String::new();
            reader.read_to_string(&mut buffer)?;
            buffer
        }
    };
    if prompt.trim().is_empty() {
        return Err(CliError::new_with_hint(
            "INVALID_PARAMETER",
            "prompt input is empty",
            "pass --input <TEXT> or pipe a non-empty prompt via stdin",
        )
        .into());
    }
    Ok(prompt)
}

fn resolve_capability_input(
    input: Option<String>,
    reader: &mut impl Read,
) -> Result<serde_json::Value> {
    let raw = match input {
        Some(spec) => {
            if let Some(file_path) = spec.strip_prefix('@') {
                if file_path.trim().is_empty() {
                    return Err(CliError::new_with_hint(
                        "INVALID_PARAMETER",
                        "capability input file path after '@' is empty",
                        "pass --input @path/to/input.json",
                    )
                    .into());
                }
                std::fs::read_to_string(file_path).map_err(|error| {
                    CliError::new_with_hint(
                        "INVALID_PARAMETER",
                        format!("failed to read capability input file '{file_path}': {error}"),
                        "check that the path exists and is readable UTF-8 JSON",
                    )
                })?
            } else {
                spec
            }
        }
        None => {
            let mut buffer = String::new();
            reader.read_to_string(&mut buffer)?;
            buffer
        }
    };
    if raw.trim().is_empty() {
        return Err(CliError::new_with_hint(
            "INVALID_PARAMETER",
            "capability JSON input is empty",
            "pass --input '<JSON>', --input @file.json, or pipe JSON via stdin",
        )
        .into());
    }
    serde_json::from_str::<serde_json::Value>(&raw).map_err(|error| {
        CliError::new_with_hint(
            "INVALID_PARAMETER",
            format!("invalid capability JSON input: {error}"),
            "run `aiwc ai capability schema <id>` to inspect the required input shape",
        )
        .into()
    })
}

pub async fn handle_ai(
    args: AiArgs,
    service: Option<&CliService>,
    format: OutputFormat,
) -> Result<()> {
    match args.command {
        AiCommand::Capability(cap_args) => {
            handle_capability(cap_args.command, service, format).await
        }
        command => {
            let service =
                service.expect("service must be bootstrapped for database-backed ai command");
            match command {
                AiCommand::Run(run_args) => {
                    let slot = parse_stateless_slot(&run_args.slot)?;
                    let mut stdin = std::io::stdin().lock();
                    let prompt = resolve_prompt(run_args.input, &mut stdin)?;
                    let response = service.app_service().run_ai_slot(slot, prompt).await?;
                    match format {
                        OutputFormat::Table => {
                            println!("{}", response.text);
                        }
                        OutputFormat::Json => {
                            let payload = serde_json::json!({
                                "slot": slot.as_str(),
                                "text": response.text,
                                "elapsedMs": response.elapsed_ms,
                                "usage": response.usage,
                            });
                            println!("{}", serde_json::to_string_pretty(&payload)?);
                        }
                    }
                    Ok(())
                }
                AiCommand::Capability(_) => unreachable!(),
                AiCommand::Runs(runs_args) => handle_runs(runs_args.command, service, format).await,
                AiCommand::Gate(gate_args) => handle_gate(gate_args.command, service, format).await,
                AiCommand::Automation(auto_args) => {
                    handle_automation(auto_args.command, service, format).await
                }
            }
        }
    }
}

fn parse_run_status(raw: Option<String>) -> Result<Option<RunStatus>> {
    let Some(value) = raw else {
        return Ok(None);
    };
    RunStatus::parse(&value).map(Some).ok_or_else(|| {
        CliError::new_with_hint(
            "INVALID_PARAMETER",
            format!("unknown orchestration run status '{value}'"),
            "use one of: queued, running, awaiting_gate, succeeded, failed, cancelled",
        )
        .into()
    })
}

fn parse_gate_status(raw: Option<String>) -> Result<Option<GateStatus>> {
    let Some(value) = raw else {
        return Ok(None);
    };
    GateStatus::parse(&value).map(Some).ok_or_else(|| {
        CliError::new_with_hint(
            "INVALID_PARAMETER",
            format!("unknown orchestration gate status '{value}'"),
            "use one of: pending, approved, rejected, expired",
        )
        .into()
    })
}

async fn handle_runs(
    command: AiRunsCommand,
    service: &CliService,
    format: OutputFormat,
) -> Result<()> {
    let orch = service.app_service().ai_orchestration();
    match command {
        AiRunsCommand::List {
            capability,
            status,
            limit,
        } => {
            let runs = orch
                .list_runs(RunListParams {
                    capability_id: capability,
                    status: parse_run_status(status)?,
                    limit,
                    offset: None,
                })
                .await?;
            match format {
                OutputFormat::Json => {
                    println!("{}", serde_json::to_string_pretty(&runs)?);
                }
                OutputFormat::Table => {
                    for run in runs {
                        println!(
                            "{}\t{}\t{}\t{}\t{}",
                            run.id,
                            run.capability_id,
                            run.status.as_str(),
                            run.trigger_kind.as_str(),
                            run.updated_at
                        );
                    }
                }
            }
            Ok(())
        }
        AiRunsCommand::Show { run_id } => {
            let detail = orch.get_run(RunIdParams { run_id }).await?;
            println!("{}", serde_json::to_string_pretty(&detail)?);
            Ok(())
        }
        AiRunsCommand::Cancel { run_id } => {
            let run = orch.cancel_run(RunIdParams { run_id }).await?;
            match format {
                OutputFormat::Json => {
                    println!("{}", serde_json::to_string_pretty(&run)?);
                }
                OutputFormat::Table => {
                    println!("{}\t{}\t{}", run.id, run.capability_id, run.status.as_str());
                }
            }
            Ok(())
        }
    }
}

async fn handle_gate(
    command: AiGateCommand,
    service: &CliService,
    format: OutputFormat,
) -> Result<()> {
    let orch = service.app_service().ai_orchestration();
    match command {
        AiGateCommand::List {
            run_id,
            status,
            limit,
        } => {
            let gates = orch
                .list_gates(GateListParams {
                    run_id,
                    status: parse_gate_status(status)?,
                    limit,
                })
                .await?;
            match format {
                OutputFormat::Json => {
                    println!("{}", serde_json::to_string_pretty(&gates)?);
                }
                OutputFormat::Table => {
                    for gate in gates {
                        println!(
                            "{}\t{}\t{}\t{}\t{}",
                            gate.id,
                            gate.run_id,
                            gate.gate_kind,
                            gate.status.as_str(),
                            gate.created_at
                        );
                    }
                }
            }
            Ok(())
        }
        AiGateCommand::Approve { gate_id, note } => {
            let outcome = orch
                .decide_gate(GateDecideParams {
                    gate_id,
                    decision: GateDecision::Approve,
                    note,
                })
                .await?;
            match format {
                OutputFormat::Json => {
                    println!("{}", serde_json::to_string_pretty(&outcome)?);
                }
                OutputFormat::Table => {
                    println!(
                        "{}\t{}\treplay={}",
                        outcome.gate.id,
                        outcome.gate.status.as_str(),
                        outcome.idempotent_replay
                    );
                }
            }
            Ok(())
        }
        AiGateCommand::Reject { gate_id, note } => {
            let outcome = orch
                .decide_gate(GateDecideParams {
                    gate_id,
                    decision: GateDecision::Reject,
                    note,
                })
                .await?;
            match format {
                OutputFormat::Json => {
                    println!("{}", serde_json::to_string_pretty(&outcome)?);
                }
                OutputFormat::Table => {
                    println!(
                        "{}\t{}\treplay={}",
                        outcome.gate.id,
                        outcome.gate.status.as_str(),
                        outcome.idempotent_replay
                    );
                }
            }
            Ok(())
        }
    }
}

async fn handle_automation(
    command: AiAutomationCommand,
    service: &CliService,
    format: OutputFormat,
) -> Result<()> {
    let orch = service.app_service().ai_orchestration();
    match command {
        AiAutomationCommand::List {
            capability,
            enabled_only,
        } => {
            let items = orch
                .list_automations(AutomationListParams {
                    capability_id: capability,
                    enabled_only,
                })
                .await?;
            match format {
                OutputFormat::Json => {
                    println!("{}", serde_json::to_string_pretty(&items)?);
                }
                OutputFormat::Table => {
                    for item in items {
                        println!(
                            "{}\t{}\tenabled={}\tprecheck={}\tlast_run={}",
                            item.id,
                            item.capability_id,
                            item.enabled,
                            item.precheck_kind,
                            item.last_run_id.as_deref().unwrap_or("-")
                        );
                    }
                }
            }
            Ok(())
        }
        AiAutomationCommand::Enable { automation_id } => {
            let item = orch
                .set_automation_enabled(AutomationToggleParams {
                    automation_id,
                    enabled: true,
                })
                .await?;
            match format {
                OutputFormat::Json => println!("{}", serde_json::to_string_pretty(&item)?),
                OutputFormat::Table => {
                    println!(
                        "{}\t{}\tenabled={}",
                        item.id, item.capability_id, item.enabled
                    );
                }
            }
            Ok(())
        }
        AiAutomationCommand::Disable { automation_id } => {
            let item = orch
                .set_automation_enabled(AutomationToggleParams {
                    automation_id,
                    enabled: false,
                })
                .await?;
            match format {
                OutputFormat::Json => println!("{}", serde_json::to_string_pretty(&item)?),
                OutputFormat::Table => {
                    println!(
                        "{}\t{}\tenabled={}",
                        item.id, item.capability_id, item.enabled
                    );
                }
            }
            Ok(())
        }
        AiAutomationCommand::Trigger {
            automation_id,
            force,
        } => {
            let outcome = orch
                .trigger_automation(AutomationTriggerParams {
                    automation_id,
                    force,
                })
                .await?;
            match format {
                OutputFormat::Json => println!("{}", serde_json::to_string_pretty(&outcome)?),
                OutputFormat::Table => {
                    println!(
                        "{}\ttriggered={}\tprecheck={}\trun_id={}\treason={}",
                        outcome.automation.id,
                        outcome.triggered,
                        outcome.precheck_passed,
                        outcome.run_id.as_deref().unwrap_or("-"),
                        outcome.skipped_reason.as_deref().unwrap_or("-")
                    );
                }
            }
            Ok(())
        }
    }
}

async fn handle_capability(
    command: AiCapabilityCommand,
    service: Option<&CliService>,
    format: OutputFormat,
) -> Result<()> {
    match command {
        AiCapabilityCommand::List => {
            let summaries = asset_service::ai_orchestration::list_builtin_capabilities();
            match format {
                OutputFormat::Json => {
                    println!("{}", serde_json::to_string_pretty(&summaries)?);
                }
                OutputFormat::Table => {
                    for item in summaries {
                        let tools = if item.allowed_tools.is_empty() {
                            "none".to_string()
                        } else {
                            item.allowed_tools
                                .iter()
                                .map(|rule| rule.prefix.join(" "))
                                .collect::<Vec<_>>()
                                .join(",")
                        };
                        println!(
                            "{}\t{:?}\t{}\t{}\t{}",
                            item.id,
                            item.shape,
                            item.default_slot.as_str(),
                            item.guidance_version,
                            tools
                        );
                    }
                }
            }
            Ok(())
        }
        AiCapabilityCommand::Schema { capability_id } => {
            let schema =
                asset_service::ai_orchestration::get_builtin_capability_schema(&capability_id)?;
            match format {
                OutputFormat::Json => {
                    println!("{}", serde_json::to_string_pretty(&schema)?);
                }
                OutputFormat::Table => {
                    println!(
                        "{} (guidance {}, output {})",
                        schema.capability_id, schema.guidance_version, schema.output_schema_name
                    );
                    println!(
                        "input_schema:\n{}",
                        serde_json::to_string_pretty(&schema.input_schema)?
                    );
                    println!(
                        "output_schema:\n{}",
                        serde_json::to_string_pretty(&schema.output_schema)?
                    );
                }
            }
            Ok(())
        }
        AiCapabilityCommand::Run {
            capability_id,
            input,
        } => {
            let service =
                service.expect("service must be bootstrapped for database-backed ai command");
            let orch = service.app_service().ai_orchestration();
            let mut stdin = std::io::stdin().lock();
            let parsed_input = resolve_capability_input(input, &mut stdin)?;
            let output = orch
                .run_capability(CapabilityRunParams {
                    capability_id,
                    input: parsed_input,
                })
                .await?;
            println!("{}", serde_json::to_string_pretty(&output)?);
            Ok(())
        }
    }
}

#[cfg(test)]
#[path = "ai_tests.rs"]
mod tests;

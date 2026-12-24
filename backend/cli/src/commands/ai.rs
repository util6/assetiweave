use std::io::Read;

use agent_contracts::{AiBusinessSlot, AiWorkloadClass};
use anyhow::Result;

use crate::args::ai::{AiArgs, AiCommand};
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

pub async fn handle_ai(args: AiArgs, service: &CliService, format: OutputFormat) -> Result<()> {
    match args.command {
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
    }
}

#[cfg(test)]
#[path = "ai_tests.rs"]
mod tests;

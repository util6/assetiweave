use clap::{Args, Subcommand};

#[derive(Args, Debug)]
#[command(about = "Invoke configured atomic AI slots and registered orchestration capabilities")]
pub struct AiArgs {
    #[command(subcommand)]
    pub command: AiCommand,
}

#[derive(Subcommand, Debug)]
pub enum AiCommand {
    #[command(
        about = "Run one configured stateless AI business slot (reads stdin when --input is omitted)"
    )]
    Run(AiRunArgs),
    #[command(about = "Inspect and invoke registered internal AI capabilities")]
    Capability(AiCapabilityArgs),
}

#[derive(Args, Debug)]
pub struct AiRunArgs {
    #[arg(
        default_value = "external.inference",
        help = "Atomic AI business slot to invoke (external.inference, translation.card, prompt.optimization, memory.cognition)"
    )]
    pub slot: String,

    #[arg(
        long,
        short = 'i',
        help = "Prompt input text (reads all of stdin when omitted)"
    )]
    pub input: Option<String>,
}

#[derive(Args, Debug)]
pub struct AiCapabilityArgs {
    #[command(subcommand)]
    pub command: AiCapabilityCommand,
}

#[derive(Subcommand, Debug)]
pub enum AiCapabilityCommand {
    #[command(about = "List all registered internal AI capabilities")]
    List,
    #[command(about = "Export the input/output JSON Schema for one registered capability")]
    Schema {
        #[arg(help = "Capability identifier (e.g. prompt.optimization, translation.card)")]
        capability_id: String,
    },
    #[command(about = "Invoke a registered AI capability with JSON input")]
    Run {
        #[arg(help = "Capability identifier (e.g. session.title, context.handoff)")]
        capability_id: String,

        #[arg(
            long,
            short = 'i',
            help = "JSON input string, or @<file> to read JSON from a file (reads stdin when omitted)"
        )]
        input: Option<String>,
    },
}

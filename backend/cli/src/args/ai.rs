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
    #[command(about = "Inspect and cancel recorded AI orchestration runs")]
    Runs(AiRunsArgs),
    #[command(about = "Inspect and decide AI orchestration approval gates")]
    Gate(AiGateArgs),
    #[command(about = "Inspect, toggle, and trigger AI capability automations")]
    Automation(AiAutomationArgs),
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

#[derive(Args, Debug)]
pub struct AiRunsArgs {
    #[command(subcommand)]
    pub command: AiRunsCommand,
}

#[derive(Subcommand, Debug)]
pub enum AiRunsCommand {
    #[command(about = "List recorded AI orchestration runs")]
    List {
        #[arg(long, help = "Filter runs by capability identifier")]
        capability: Option<String>,
        #[arg(
            long,
            help = "Filter runs by status (queued, running, awaiting_gate, succeeded, failed, cancelled)"
        )]
        status: Option<String>,
        #[arg(long, help = "Maximum number of runs to return")]
        limit: Option<u32>,
    },
    #[command(about = "Show one orchestration run with tasks, attempts, and gates")]
    Show {
        #[arg(help = "Orchestration run identifier")]
        run_id: String,
    },
    #[command(about = "Cancel an active orchestration run (idempotent)")]
    Cancel {
        #[arg(help = "Orchestration run identifier")]
        run_id: String,
    },
}

#[derive(Args, Debug)]
pub struct AiGateArgs {
    #[command(subcommand)]
    pub command: AiGateCommand,
}

#[derive(Subcommand, Debug)]
pub enum AiGateCommand {
    #[command(about = "List AI orchestration approval gates")]
    List {
        #[arg(long, help = "Filter gates by run identifier")]
        run_id: Option<String>,
        #[arg(
            long,
            help = "Filter gates by status (pending, approved, rejected, expired)"
        )]
        status: Option<String>,
        #[arg(long, help = "Maximum number of gates to return")]
        limit: Option<u32>,
    },
    #[command(about = "Approve a pending AI orchestration gate")]
    Approve {
        #[arg(help = "Orchestration gate identifier")]
        gate_id: String,
        #[arg(long, help = "Optional approval note")]
        note: Option<String>,
    },
    #[command(about = "Reject a pending AI orchestration gate")]
    Reject {
        #[arg(help = "Orchestration gate identifier")]
        gate_id: String,
        #[arg(long, help = "Optional rejection note")]
        note: Option<String>,
    },
}

#[derive(Args, Debug)]
pub struct AiAutomationArgs {
    #[command(subcommand)]
    pub command: AiAutomationCommand,
}

#[derive(Subcommand, Debug)]
pub enum AiAutomationCommand {
    #[command(about = "List configured AI capability automations")]
    List {
        #[arg(long, help = "Filter automations by capability identifier")]
        capability: Option<String>,
        #[arg(long, help = "Only list enabled automations")]
        enabled_only: bool,
    },
    #[command(about = "Enable a capability automation")]
    Enable {
        #[arg(help = "Capability automation identifier")]
        automation_id: String,
    },
    #[command(about = "Disable a capability automation")]
    Disable {
        #[arg(help = "Capability automation identifier")]
        automation_id: String,
    },
    #[command(about = "Evaluate precheck and trigger a capability automation")]
    Trigger {
        #[arg(help = "Capability automation identifier")]
        automation_id: String,
        #[arg(long, help = "Bypass deterministic precheck and run immediately")]
        force: bool,
    },
}

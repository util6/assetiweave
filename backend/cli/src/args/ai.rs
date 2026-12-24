use clap::{Args, Subcommand};

#[derive(Args, Debug)]
#[command(about = "Invoke configured atomic AI slots without exposing provider internals")]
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

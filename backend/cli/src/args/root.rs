use clap::{Args, Parser, Subcommand, ValueEnum};

#[derive(Parser, Debug)]
#[command(
    name = "aiwc",
    about = "AssetIWeave native terminal workspace client",
    version,
    propagate_version = true,
    after_help = "AI agents: run `aiwc <domain> --help-all` for a one-shot self-describing command map."
)]
pub struct CliArgs {
    #[arg(
        long,
        global = true,
        value_enum,
        default_value_t = OutputFormat::Table,
        help = "Output presentation format"
    )]
    pub format: OutputFormat,

    #[arg(
        long = "help-all",
        global = true,
        help = "Print a one-shot self-describing command map (no side effects)"
    )]
    pub help_all: bool,

    #[command(subcommand)]
    pub command: Option<Commands>,
}

#[derive(ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum OutputFormat {
    Table,
    Json,
}

#[derive(Subcommand, Debug)]
pub enum Commands {
    #[command(
        alias = "v",
        alias = "ver",
        about = "Show CLI and backend runtime compatibility versions"
    )]
    Version(VersionArgs),

    #[command(
        alias = "ov",
        alias = "o",
        about = "Show AssetIWeave catalog overview metrics"
    )]
    Overview,

    #[command(alias = "sk", about = "Manage skills and mounting relationships")]
    Skill(super::skill::SkillArgs),

    #[command(alias = "as", about = "List and inspect catalog assets")]
    Asset(super::asset::AssetArgs),

    #[command(
        alias = "src",
        about = "Manage registered asset sources and trigger scans"
    )]
    Source(super::source::SourceArgs),

    #[command(
        alias = "p",
        alias = "prof",
        alias = "target-profile",
        about = "List supported application target profiles"
    )]
    Profile(super::profile::ProfileArgs),

    #[command(
        alias = "c",
        alias = "conv",
        about = "Search and synchronize normalized AI conversation records"
    )]
    Conversation(super::conversation::ConversationArgs),

    #[command(
        alias = "m",
        alias = "mem",
        about = "Manage progressive Memory and persistent Recall"
    )]
    Memory(super::memory::MemoryArgs),

    #[command(alias = "acc", about = "List and verify bound unified accounts")]
    Account(super::account::AccountArgs),

    #[command(about = "Invoke configured atomic AI business slots")]
    Ai(super::ai::AiArgs),

    #[command(
        alias = "prov",
        about = "Manage ACP provider runtimes, the ACP marketplace and instance health"
    )]
    Provider(super::provider::ProviderArgs),

    #[command(alias = "st", about = "Inspect application settings")]
    Settings(super::settings::SettingsArgs),

    #[command(alias = "doc", about = "Run local CLI and engine diagnostics")]
    Doctor(super::doctor::DoctorArgs),

    #[command(alias = "cfg", about = "Inspect local CLI configuration")]
    Config(super::config::ConfigArgs),

    #[command(alias = "up", alias = "u", about = "Check for AssetIWeave CLI updates")]
    Update(super::update::UpdateArgs),

    #[command(alias = "comp", about = "Generate shell completion scripts")]
    Completion(super::completion::CompletionArgs),

    #[command(alias = "sch", about = "Inspect engine method schemas")]
    Schema(super::schema::SchemaArgs),

    #[command(alias = "rpc", about = "Call engine methods directly")]
    Api(super::api::ApiArgs),
}

#[derive(Args, Debug)]
pub struct VersionArgs {
    #[arg(long, help = "Check remote updater manifest for updates")]
    pub check_updates: bool,

    #[arg(
        long,
        env = "ASSETIWEAVE_CLI_MANIFEST_URL",
        hide = true,
        help = "Override remote cli-manifest.json URL"
    )]
    pub manifest_url: Option<String>,
}

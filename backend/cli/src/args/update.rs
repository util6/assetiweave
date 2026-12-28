use clap::Args;

#[derive(Args, Debug)]
#[command(about = "Check for and apply standalone AssetIWeave CLI updates")]
pub struct UpdateArgs {
    #[arg(long, help = "Only check for updates without modifying local binary")]
    pub check: bool,

    #[arg(
        long,
        help = "Download, verify SHA256, and atomically replace local aiwc binary"
    )]
    pub yes: bool,

    #[arg(
        long,
        help = "Allow updating even when this aiwc installation is managed by AssetIWeave Desktop"
    )]
    pub force: bool,

    #[arg(
        long,
        env = "ASSETIWEAVE_CLI_MANIFEST_URL",
        help = "Override remote cli-manifest.json URL (for mirrors or offline tests)"
    )]
    pub manifest_url: Option<String>,
}

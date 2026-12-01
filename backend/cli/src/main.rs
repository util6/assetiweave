pub mod affordance;
mod args;
mod commands;
pub mod error;
pub mod render;
mod service;
mod trampoline;
mod view_models;

use args::CliArgs;
use clap::Parser;
use error::CliError;
use render::OutputRenderer;

fn main() {
    if let Some(exit_code) = trampoline::maybe_trampoline() {
        std::process::exit(exit_code);
    }

    run_async_main();
}

#[tokio::main]
async fn run_async_main() {
    if std::env::var_os("RUST_LOG").is_some() {
        tracing_subscriber::fmt::init();
    }

    let cli = CliArgs::parse();
    let renderer = OutputRenderer::from_env(cli.format);
    if let Err(err) = commands::dispatch(cli, &renderer).await {
        let cli_err = CliError::from_anyhow(&err);
        let _ = renderer.emit_error(&cli_err);
        std::process::exit(1);
    }
}

pub mod affordance;
mod args;
mod commands;
pub mod error;
mod introspect;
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

    // `--help-all` 一跳自省：必须插在 `CliArgs::parse()` 之前、且不经过
    // `CliService::bootstrap()`，因此既不初始化 SQLite，也不校验业务必填参数。
    if let Some(exit_code) = introspect::maybe_run() {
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
    if cli.help_all {
        // 常规输入已被 main 的前置分支拦下；这里是兜底路径，仍然保证零副作用，
        // 只输出 L0 全景导航。
        std::process::exit(introspect::run_root(cli.format));
    }
    let renderer = OutputRenderer::from_env(cli.format);
    if let Err(err) = commands::dispatch(cli, &renderer).await {
        let cli_err = CliError::from_anyhow(&err);
        let _ = renderer.emit_error(&cli_err);
        std::process::exit(1);
    }
}

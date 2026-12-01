pub mod affordance;
mod args;
mod commands;
pub mod error;
pub mod render;
mod service;
mod trampoline;
mod view_models;

use args::{CliArgs, OutputFormat};
use clap::{CommandFactory, FromArgMatches};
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

    // 先拿 `ArgMatches`：JSON 扩展参数门禁必须在构造强类型参数之前按
    // `value_source` 判定来源，`--format` 是 global 参数，可能出现在任意层级。
    let matches = CliArgs::command().get_matches();
    let format = match args::json_only::enforce(&matches) {
        Ok(format) => format,
        Err(err) => {
            // 门禁只在非 JSON 模式下触发，错误一律走人类模式的 stderr 通道。
            let renderer = OutputRenderer::from_env(OutputFormat::Table);
            let _ = renderer.emit_error(&err);
            std::process::exit(1);
        }
    };
    let cli = match CliArgs::from_arg_matches(&matches) {
        Ok(cli) => cli,
        Err(err) => err.exit(),
    };

    let renderer = OutputRenderer::from_env(format);
    if let Err(err) = commands::dispatch(cli, &renderer).await {
        let cli_err = CliError::from_anyhow(&err);
        let _ = renderer.emit_error(&cli_err);
        std::process::exit(1);
    }
}

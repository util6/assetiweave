#![cfg_attr(test, allow(clippy::disallowed_methods))]
pub mod affordance;
mod args;
mod commands;
pub mod error;
mod introspect;
mod provider_control_plane;
pub mod render;
mod service;
mod text;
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

    // `--help-all` 一跳自省：必须插在 `CliArgs::parse()` 之前、且不经过
    // `CliService::bootstrap()`，因此既不初始化 SQLite，也不校验业务必填参数。
    if let Some(exit_code) = introspect::maybe_run() {
        std::process::exit(exit_code);
    }

    run_async_main();
}

// Explicit host/env/process entrypoint boundary (ADR-0029 T05).
#[allow(clippy::disallowed_methods)]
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
    if cli.help_all {
        // 常规输入已被 main 的前置分支拦下；这里是兜底路径，仍然保证零副作用，
        // 只输出 L0 全景导航。
        std::process::exit(introspect::run_root(format));
    }

    let renderer = OutputRenderer::from_env(format);
    if let Err(err) = commands::dispatch(cli, &renderer).await {
        let cli_err = CliError::from_anyhow(&err);
        let _ = renderer.emit_error(&cli_err);
        std::process::exit(1);
    }
}

//! 双模式输出核心契约：任何命令都必须同时提供人类视图与 JSON 载荷。
//!
//! - [`Renderable`] 是编译期强制的双模式契约；
//! - [`OutputContext`] 承载输出格式、TTY 与着色决策；
//! - [`CommandOutput`] 是命令处理层返回的统一载体；
//! - [`OutputRenderer`] 是唯一发射器（含统一错误信封）。

use crate::args::OutputFormat;
use crate::error::CliError;
use serde_json::Value;
use std::io::{self, IsTerminal, Write};

/// 一次命令输出所依赖的运行时上下文。
///
/// `color` 永远由 `is_tty` 与非空 `NO_COLOR` 环境变量派生出，禁止命令自行拼装。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OutputContext {
    pub format: OutputFormat,
    pub is_tty: bool,
    pub color: bool,
}

impl OutputContext {
    /// 显式构造（供测试与需要固定色板的调用方使用）。
    pub fn new(format: OutputFormat, is_tty: bool, color: bool) -> Self {
        Self {
            format,
            is_tty,
            color,
        }
    }

    /// 从真实进程环境探测：stdout 是否 TTY + `NO_COLOR` 是否生效。
    // Explicit host/env/process entrypoint boundary (ADR-0029 T05).
    #[allow(clippy::disallowed_methods)]
    pub fn from_env(format: OutputFormat) -> Self {
        let is_tty = io::stdout().is_terminal();
        let no_color = std::env::var("NO_COLOR").ok();
        Self::new(
            format,
            is_tty,
            Self::resolve_color(is_tty, no_color.as_deref()),
        )
    }

    /// 纯函数式着色决策：非 TTY 一律去色；`NO_COLOR` 一旦存在（含空串）即去色，
    /// 与顶层 spec 的 `is_tty && env("NO_COLOR").is_none()` 口径一致。
    pub fn resolve_color(is_tty: bool, no_color: Option<&str>) -> bool {
        is_tty && no_color.is_none()
    }
}

/// 编译期双模式契约：新增命令必须同时实现人类视图与 JSON 载荷。
pub trait Renderable {
    /// 人类视图：写入任意 writer（含尾部换行由实现方负责）。
    fn render_human(&self, w: &mut dyn Write, ctx: &OutputContext) -> io::Result<()>;

    /// JSON 模式的 `data` 载荷（不包含 `ok` 信封）。
    fn to_json_data(&self) -> Value;

    /// JSON 信封的可选同级 `meta` 对象（与 `data` 平级，永远排在 `data` 之后）。
    ///
    /// 默认 `None`：不提供元数据的命令输出保持原两键信封 `{"ok": true, "data": ...}`，
    /// 逐字节不变；返回 `Some` 的命令会在信封末尾追加第三个键 `meta`。
    fn to_json_meta(&self) -> Option<Value> {
        None
    }
}

/// 命令处理层的统一返回载体。
pub enum CommandOutput {
    /// 已实现双模式契约的结构化输出。
    Structured(Box<dyn Renderable>),
    /// 原始文本，双模式下均原样输出。
    Raw(String),
    /// 无输出。
    Empty,
}

impl CommandOutput {
    pub fn structured<T: Renderable + 'static>(item: T) -> Self {
        Self::Structured(Box::new(item))
    }

    pub fn raw(text: impl Into<String>) -> Self {
        Self::Raw(text.into())
    }

    pub fn empty() -> Self {
        Self::Empty
    }
}

/// 唯一输出发射器：统一信封、统一错误处理、统一着色决策。
#[derive(Debug, Clone, Copy)]
pub struct OutputRenderer {
    ctx: OutputContext,
}

impl OutputRenderer {
    pub fn new(ctx: OutputContext) -> Self {
        Self { ctx }
    }

    pub fn from_env(format: OutputFormat) -> Self {
        Self::new(OutputContext::from_env(format))
    }

    pub fn context(&self) -> &OutputContext {
        &self.ctx
    }

    pub fn format(&self) -> OutputFormat {
        self.ctx.format
    }

    pub fn is_json(&self) -> bool {
        self.ctx.format == OutputFormat::Json
    }

    pub fn is_color(&self) -> bool {
        self.ctx.color
    }

    /// 发射到真实 stdout。
    pub fn emit(&self, out: CommandOutput) -> io::Result<()> {
        let mut stdout = io::stdout().lock();
        if let Some(max_bytes) = crate::policy_gate::active_policy_max_output_bytes() {
            let mut buf = Vec::new();
            self.emit_to(out, &mut buf)?;
            let text = String::from_utf8_lossy(&buf).into_owned();
            let limited = crate::policy_gate::apply_policy_output_limit(text, max_bytes);
            stdout.write_all(limited.as_bytes())?;
        } else {
            self.emit_to(out, &mut stdout)?;
        }
        stdout.flush()
    }

    /// 发射到任意 writer（测试用内存 writer、未来分页器等）。
    pub fn emit_to(&self, out: CommandOutput, w: &mut dyn Write) -> io::Result<()> {
        match (out, self.ctx.format) {
            (CommandOutput::Empty, _) => Ok(()),
            (CommandOutput::Raw(text), _) => w.write_all(text.as_bytes()),
            (CommandOutput::Structured(item), OutputFormat::Json) => {
                write_ok_envelope(w, &item.to_json_data(), item.to_json_meta().as_ref())
            }
            (CommandOutput::Structured(item), OutputFormat::Table) => {
                item.render_human(w, &self.ctx)
            }
        }
    }

    /// 统一错误输出：JSON 信封写 stdout，人类模式写 stderr。
    pub fn emit_error(&self, err: &CliError) -> io::Result<()> {
        let mut stdout = io::stdout().lock();
        let mut stderr = io::stderr().lock();
        self.emit_error_to(err, &mut stdout, &mut stderr)?;
        stdout.flush()?;
        stderr.flush()
    }

    /// 统一错误输出（写往任意 writer，供纯内存测试）。
    pub fn emit_error_to(
        &self,
        err: &CliError,
        out: &mut dyn Write,
        err_out: &mut dyn Write,
    ) -> io::Result<()> {
        match self.ctx.format {
            OutputFormat::Json => {
                let envelope = serde_json::json!({
                    "ok": false,
                    "error": err
                });
                writeln!(out, "{}", to_pretty_json(&envelope)?)
            }
            OutputFormat::Table => {
                writeln!(err_out, "Error: {}", err.message)?;
                if let Some(details) = &err.details {
                    write_details_block(err_out, details)?;
                }
                if let Some(hint) = &err.hint {
                    writeln!(err_out, "{}", crate::render::kit::hint_line(hint))?;
                }
                Ok(())
            }
        }
    }
}

/// 统一把 JSON 载荷渲染为 pretty 字符串；序列化失败上抛 `io::Error` 而非静默空行。
fn to_pretty_json(value: &Value) -> io::Result<String> {
    serde_json::to_string_pretty(value).map_err(io::Error::other)
}

fn write_ok_envelope(w: &mut dyn Write, data: &Value, meta: Option<&Value>) -> io::Result<()> {
    let mut envelope = serde_json::json!({
        "ok": true,
        "data": data
    });
    // `None` 时绝不写入 `"meta": null`：信封字节必须与改造前完全一致。
    if let Some(meta) = meta {
        envelope["meta"] = meta.clone();
    }
    writeln!(w, "{}", to_pretty_json(&envelope)?)
}

fn write_details_block(w: &mut dyn Write, details: &Value) -> io::Result<()> {
    let text = to_pretty_json(details)?;
    writeln!(w, "Details:")?;
    for line in text.lines() {
        writeln!(w, "  {line}")?;
    }
    Ok(())
}

#[cfg(test)]
#[path = "core_tests.rs"]
mod tests;

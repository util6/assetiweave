//! 过渡隔离层：显式承接本 Spec 之外的存量未迁移命令。
//!
//! 该层只做「字节不变的搬运」：JSON 信封与人类可见文本都与迁移前完全一致，
//! 以便后续 ticket 分批把存量命令改造成原生 `Renderable`。

use super::core::{CommandOutput, OutputContext, OutputRenderer, Renderable};
use crate::args::OutputFormat;
use serde::Serialize;
use serde_json::Value;
use std::io::{self, Write};

/// 存量输出的人类模式渲染策略。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LegacyMode {
    /// 两种格式都输出带信封的 pretty JSON（旧 `render_ok_json` / `render_json_value`）。
    AlwaysEnveloped,
    /// 跟随输出格式：json 打信封、table 打不带信封的 pretty JSON（旧 `render_generic`）。
    FormatAware,
}

/// 包装任意 `serde_json::Value` 的存量输出。
///
/// - `--format json`：`{"ok": true, "data": <value>}`（由发射器统一包裹）；
/// - 人类模式：由 [`LegacyMode`] 决定输出带信封还是裸 pretty JSON。
#[derive(Debug, Clone, PartialEq)]
pub struct LegacyJsonOutput {
    value: Value,
    mode: LegacyMode,
}

impl LegacyJsonOutput {
    /// 默认按 [`LegacyMode::FormatAware`] 渲染（与迁移前 `render_generic` 一致）。
    pub fn new(value: Value) -> Self {
        Self::with_mode(value, LegacyMode::FormatAware)
    }

    pub fn with_mode(value: Value, mode: LegacyMode) -> Self {
        Self { value, mode }
    }

    pub fn value(&self) -> &Value {
        &self.value
    }
}

impl Renderable for LegacyJsonOutput {
    fn render_human(&self, w: &mut dyn Write, _ctx: &OutputContext) -> io::Result<()> {
        match self.mode {
            LegacyMode::AlwaysEnveloped => {
                let envelope = serde_json::json!({
                    "ok": true,
                    "data": &self.value
                });
                writeln!(w, "{}", serde_json::to_string_pretty(&envelope)?)
            }
            LegacyMode::FormatAware => {
                writeln!(w, "{}", serde_json::to_string_pretty(&self.value)?)
            }
        }
    }

    fn to_json_data(&self) -> Value {
        self.value.clone()
    }
}

/// 把任意可序列化载荷经 [`LegacyJsonOutput`] 过渡层发射到真实 stdout。
///
/// 序列化失败时以 `null` 作为载荷（与成功路径字节一致；仅在理论失败时兜底）。
fn emit_legacy<T: Serialize + ?Sized>(val: &T, format: OutputFormat, mode: LegacyMode) {
    let value = serde_json::to_value(val).unwrap_or(Value::Null);
    let renderer = OutputRenderer::from_env(format);
    let _ = renderer.emit(CommandOutput::structured(LegacyJsonOutput::with_mode(
        value, mode,
    )));
}

pub fn render_ok_json<T: Serialize + ?Sized>(val: &T) {
    // 旧 `render_ok_json`：任何格式都打印带信封的 pretty JSON。
    emit_legacy(val, OutputFormat::Table, LegacyMode::AlwaysEnveloped);
}

pub fn render_json_value(val: &serde_json::Value) {
    render_ok_json(val);
}

/// Emits a single-line compact `{"ok":true,"data":...}` JSON envelope (used by
/// token-sensitive commands such as `aiwc conversation outline`, #491).
pub fn render_compact_ok_json<T: Serialize + ?Sized>(val: &T) {
    let envelope = serde_json::json!({
        "ok": true,
        "data": val,
    });
    match serde_json::to_string(&envelope) {
        Ok(line) => println!("{}", crate::policy_gate::limit_policy_output(line)),
        Err(err) => {
            eprintln!("Error: failed to serialize compact JSON: {err}");
        }
    }
}

pub fn render_compact_json_value(val: &serde_json::Value) {
    render_compact_ok_json(val);
}

pub fn render_generic<T: Serialize + ?Sized>(val: &T, format: OutputFormat) {
    // 旧 `render_generic`：json 打信封、table 打不带信封的 pretty JSON。
    emit_legacy(val, format, LegacyMode::FormatAware);
}

#[cfg(test)]
#[path = "legacy_tests.rs"]
mod tests;

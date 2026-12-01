//! 过渡隔离层：显式承接本 Spec 之外的存量未迁移命令。
//!
//! 该层只做「字节不变的搬运」：JSON 信封与人类可见文本都与迁移前完全一致，
//! 以便后续 ticket 分批把存量命令改造成原生 `Renderable`。

use super::core::{OutputContext, Renderable};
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

#[cfg(test)]
#[path = "legacy_tests.rs"]
mod tests;

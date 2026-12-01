//! 过渡隔离层：显式承接本 Spec 之外的存量未迁移命令。
//!
//! 该层只做「字节不变的搬运」：JSON 信封与人类可见文本都与迁移前完全一致，
//! 以便后续 ticket 分批把存量命令改造成原生 `Renderable`。

use super::core::{OutputContext, Renderable};
use serde_json::Value;
use std::io::{self, Write};

/// 包装任意 `serde_json::Value` 的存量输出。
///
/// - `--format json`：`{"ok": true, "data": <value>}`（由发射器统一包裹）；
/// - 人类模式：与迁移前一致，直接打印该 value 的 pretty JSON。
#[derive(Debug, Clone, PartialEq)]
pub struct LegacyJsonOutput {
    value: Value,
}

impl LegacyJsonOutput {
    pub fn new(value: Value) -> Self {
        Self { value }
    }

    pub fn value(&self) -> &Value {
        &self.value
    }
}

impl Renderable for LegacyJsonOutput {
    fn render_human(&self, w: &mut dyn Write, _ctx: &OutputContext) -> io::Result<()> {
        writeln!(w, "{}", serde_json::to_string_pretty(&self.value)?)
    }

    fn to_json_data(&self) -> Value {
        self.value.clone()
    }
}

#[cfg(test)]
#[path = "legacy_tests.rs"]
mod tests;

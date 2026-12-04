//! `conversation adapter enable/disable` 的二态精简视图（#348 / T15）。
//!
//! 后端 `set_conversation_adapter_enabled` 只返回四个字段的生效态；本视图把
//! 它翻译成两态输出：
//!
//! - JSON 模式：稳定的 `adapterId` / `enabled` / `pluginsFile` / `source` 四字段，
//!   便于脚本断言，不夹带任何人机提示字段；
//! - 人类模式：一行确认（动词 + 适配器 + 真相源文件）+ 一句下一步提示，提示词
//!   按启用/停用分流，避免给出无效命令。

use crate::render::core::{OutputContext, Renderable};
use crate::render::kit;
use asset_core::application::ConversationAdapterEnablement;
use serde_json::{json, Value};
use std::io::{self, Write};

#[derive(Debug, Clone)]
pub struct AdapterToggleViewModel {
    pub adapter_id: String,
    pub enabled: bool,
    pub plugins_file: String,
    pub source: String,
}

impl AdapterToggleViewModel {
    /// Consume the backend's effective state; no field is guessed locally.
    pub fn from_enablement(state: ConversationAdapterEnablement) -> Self {
        Self {
            adapter_id: state.adapter_id,
            enabled: state.enabled,
            plugins_file: state.plugins_file,
            source: state.source,
        }
    }

    fn verb(&self) -> &'static str {
        if self.enabled {
            "Enabled"
        } else {
            "Disabled"
        }
    }

    fn hint(&self) -> String {
        if self.enabled {
            format!("aiwc conversation sync --adapter {}", self.adapter_id)
        } else {
            format!("aiwc conversation adapter inspect {}", self.adapter_id)
        }
    }
}

impl Renderable for AdapterToggleViewModel {
    fn render_human(&self, w: &mut dyn Write, _ctx: &OutputContext) -> io::Result<()> {
        writeln!(
            w,
            "{} conversation adapter `{}` ({}: {})",
            self.verb(),
            self.adapter_id,
            self.source,
            self.plugins_file
        )?;
        writeln!(w, "{}", kit::hint_line(&self.hint()))?;
        Ok(())
    }

    fn to_json_data(&self) -> Value {
        json!({
            "adapterId": self.adapter_id,
            "enabled": self.enabled,
            "pluginsFile": self.plugins_file,
            "source": self.source,
        })
    }
}

#[cfg(test)]
#[path = "adapter_toggle_tests.rs"]
mod tests;

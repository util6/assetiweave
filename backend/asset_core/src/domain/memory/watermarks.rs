use chrono::Utc;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// 单会话在全局水位账本中的记录。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SessionWatermarkRecord {
    /// 该会话最新已处理轮次。
    pub turn: u32,
    /// 归属项目 slug（可选）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_slug: Option<String>,
    /// 本次/此前是否产生过记忆信号（若仅通过 advance_watermarks 单独推进则为 false）。
    #[serde(default)]
    pub has_signal: bool,
    /// 水位更新时间（RFC3339）。
    pub updated_at: String,
}

/// 单文件全局水位账本（`.state/watermarks.json`）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct WatermarksLedger {
    /// 契约版本号。
    pub schema_version: u32,
    /// 账本整体最新更新时间（RFC3339）。
    pub updated_at: String,
    /// 各会话水位映射（以 8 位 short_id 为唯一 key）。
    #[serde(default)]
    pub sessions: HashMap<String, SessionWatermarkRecord>,
}

impl Default for WatermarksLedger {
    fn default() -> Self {
        Self::new()
    }
}

impl WatermarksLedger {
    pub const CURRENT_SCHEMA_VERSION: u32 = 1;

    pub fn new() -> Self {
        Self {
            schema_version: Self::CURRENT_SCHEMA_VERSION,
            updated_at: Utc::now().to_rfc3339(),
            sessions: HashMap::new(),
        }
    }

    /// 查询会话已处理轮次。支持传入 36 位完整 UUID 或 8 位短 ID。
    pub fn get_watermark(&self, session_id: &str) -> Option<u32> {
        self.get_record(session_id).map(|r| r.turn)
    }

    /// 获取会话的水位完整记录。
    pub fn get_record(&self, session_id: &str) -> Option<&SessionWatermarkRecord> {
        let short_id = crate::backend::domain::conversation_id_fragment(session_id);
        if let Some(record) = self.sessions.get(&short_id) {
            return Some(record);
        }
        self.sessions.get(session_id)
    }

    /// 单调推进会话水位。
    ///
    /// 若会话已存在且已有水位大于传入 turn，则不发生回退；
    /// 当 turn >= 当前水位时，更新 turn、project_slug（若传入 Some）、has_signal 与 updated_at。
    pub fn set_watermark(
        &mut self,
        session_id: &str,
        turn: u32,
        project_slug: Option<String>,
        has_signal: bool,
    ) {
        let short_id = crate::backend::domain::conversation_id_fragment(session_id);
        let key = if short_id.is_empty() {
            session_id.trim().to_string()
        } else {
            short_id
        };
        let now = Utc::now().to_rfc3339();

        self.sessions
            .entry(key)
            .and_modify(|rec| {
                if turn >= rec.turn {
                    rec.turn = turn;
                    if project_slug.is_some() {
                        rec.project_slug = project_slug.clone();
                    }
                    rec.has_signal = has_signal;
                    rec.updated_at = now.clone();
                }
            })
            .or_insert(SessionWatermarkRecord {
                turn,
                project_slug,
                has_signal,
                updated_at: now.clone(),
            });

        self.updated_at = now;
    }

    /// 重置指定项目的全部会话水位游标（不影响其他项目）。
    pub fn reset_project(&mut self, project_slug: &str) {
        self.sessions
            .retain(|_, rec| rec.project_slug.as_deref() != Some(project_slug));
        self.updated_at = Utc::now().to_rfc3339();
    }

    /// 全局重置所有会话水位游标。
    pub fn reset_all(&mut self) {
        self.sessions.clear();
        self.updated_at = Utc::now().to_rfc3339();
    }

    /// 导出 8 位短 ID -> 已处理轮次的紧凑索引字典（供会话列表 O(1) 比对）。
    pub fn to_turn_index(&self) -> HashMap<String, u32> {
        self.sessions
            .iter()
            .map(|(k, v)| (k.clone(), v.turn))
            .collect()
    }
}

#[cfg(test)]
#[path = "watermarks_tests.rs"]
mod tests;

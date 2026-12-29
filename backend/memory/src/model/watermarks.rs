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
    /// 各会话水位映射（以完整 `session_id` 为唯一 key；读取层兼容历史 8 位 short_id）。
    #[serde(default)]
    pub sessions: HashMap<String, SessionWatermarkRecord>,
}

fn is_short_id_query(trimmed: &str, short_id: &str) -> bool {
    !short_id.is_empty() && trimmed.eq_ignore_ascii_case(short_id)
}

/// 在水位索引字典（`session_id -> turn`）中按完整 `session_id` 优先查询；
///
/// - 若传入完整 `session_id`：先精确匹配完整 key，未命中时仅回退匹配历史遗留的 8 位短 ID key，
///   绝不串号命中另一个共享相同 8 位前缀的完整 `session_id`。
/// - 若显式传入 8 位短 ID：先精确匹配短 ID key，未命中时按 `conversation_id_fragment` 聚合取最大水位。
pub fn lookup_watermark_in_index(
    watermarks: &HashMap<String, u32>,
    session_id: &str,
) -> Option<u32> {
    let trimmed = session_id.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some(&turn) = watermarks.get(trimmed) {
        return Some(turn);
    }
    let short_id = asset_core::contracts::id_fragment::conversation_id_fragment(trimmed);
    if short_id.is_empty() {
        return None;
    }
    if is_short_id_query(trimmed, &short_id) {
        if let Some(&turn) = watermarks.get(&short_id) {
            return Some(turn);
        }
        return watermarks
            .iter()
            .filter(|(stored_id, _)| {
                asset_core::contracts::id_fragment::conversation_id_fragment(stored_id) == short_id
            })
            .map(|(_, &turn)| turn)
            .max();
    }
    watermarks.get(&short_id).copied()
}

/// 从 `session_id -> value` 映射中精确移除目标会话的水位键。
///
/// - 优先移除完整 `session_id` 键；
/// - 传入完整 `session_id` 时，仅当不存在其他共享同 8 位短前缀的剩余键时，才顺带清理历史短 ID 遗留键；
/// - 传入 8 位短 ID 时，优先移除精确短键；若不存在短键，仅在唯一命中 1 条完整会话键时移除该条，绝不误删碰撞会话。
pub fn remove_session_watermark_keys<V>(map: &mut HashMap<String, V>, session_id: &str) -> bool {
    let trimmed = session_id.trim();
    if trimmed.is_empty() {
        return false;
    }
    let short_id = asset_core::contracts::id_fragment::conversation_id_fragment(trimmed);
    let mut removed = map.remove(trimmed).is_some();

    if short_id.is_empty() {
        return removed;
    }

    if is_short_id_query(trimmed, &short_id) {
        if !removed {
            let matching_full_keys: Vec<String> = map
                .keys()
                .filter(|stored_id| {
                    asset_core::contracts::id_fragment::conversation_id_fragment(stored_id)
                        == short_id
                })
                .cloned()
                .collect();
            if matching_full_keys.len() == 1 {
                removed = map.remove(&matching_full_keys[0]).is_some();
            }
        }
    } else {
        let other_shares_prefix = map.keys().any(|stored_id| {
            stored_id != &short_id
                && asset_core::contracts::id_fragment::conversation_id_fragment(stored_id)
                    == short_id
        });
        if !other_shares_prefix {
            removed |= map.remove(&short_id).is_some();
        }
    }

    removed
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

    /// 查询会话已处理轮次。优先按完整 `session_id` 精确匹配，兼容历史 8 位短 ID。
    pub fn get_watermark(&self, session_id: &str) -> Option<u32> {
        self.get_record(session_id).map(|r| r.turn)
    }

    /// 获取会话的水位完整记录。
    pub fn get_record(&self, session_id: &str) -> Option<&SessionWatermarkRecord> {
        let trimmed = session_id.trim();
        if trimmed.is_empty() {
            return None;
        }
        if let Some(record) = self.sessions.get(trimmed) {
            return Some(record);
        }
        let short_id = asset_core::contracts::id_fragment::conversation_id_fragment(trimmed);
        if short_id.is_empty() {
            return None;
        }
        if is_short_id_query(trimmed, &short_id) {
            if let Some(record) = self.sessions.get(&short_id) {
                return Some(record);
            }
            return self
                .sessions
                .iter()
                .filter(|(stored_id, _)| {
                    asset_core::contracts::id_fragment::conversation_id_fragment(stored_id)
                        == short_id
                })
                .max_by(|(key_a, rec_a), (key_b, rec_b)| {
                    rec_a
                        .turn
                        .cmp(&rec_b.turn)
                        .then_with(|| rec_a.updated_at.cmp(&rec_b.updated_at))
                        .then_with(|| key_a.cmp(key_b))
                })
                .map(|(_, rec)| rec);
        }
        self.sessions.get(&short_id)
    }

    /// 单调推进会话水位。
    ///
    /// 持久化统一优先使用完整 `session_id` 作为 key：
    /// - 传入完整 `session_id` 时，若账本存在同项目（或未归属项目）的历史 8 位短 ID 遗留项，则平滑升级为完整 key；
    /// - 传入 8 位短 ID 时，若账本内仅存在唯一对应的完整 `session_id`，则原位更新该完整 key；
    /// - 若会话已存在且已有水位大于传入 turn，则不发生回退。
    pub fn set_watermark(
        &mut self,
        session_id: &str,
        turn: u32,
        project_slug: Option<String>,
        has_signal: bool,
    ) {
        let trimmed = session_id.trim();
        let short_id = asset_core::contracts::id_fragment::conversation_id_fragment(trimmed);
        let now = Utc::now().to_rfc3339();

        let key = if is_short_id_query(trimmed, &short_id) {
            if self.sessions.contains_key(trimmed) {
                trimmed.to_string()
            } else if self.sessions.contains_key(&short_id) {
                short_id.clone()
            } else {
                let mut matching_full_keys = self.sessions.keys().filter(|stored_id| {
                    asset_core::contracts::id_fragment::conversation_id_fragment(stored_id)
                        == short_id
                });
                match (matching_full_keys.next(), matching_full_keys.next()) {
                    (Some(unique_key), None) => unique_key.clone(),
                    _ => short_id.clone(),
                }
            }
        } else {
            let full_key = trimmed.to_string();
            if !self.sessions.contains_key(&full_key) && !short_id.is_empty() {
                let can_upgrade = self.sessions.get(&short_id).is_some_and(|legacy| {
                    legacy.project_slug.is_none()
                        || project_slug.is_none()
                        || legacy.project_slug == project_slug
                });
                if can_upgrade {
                    if let Some(legacy_record) = self.sessions.remove(&short_id) {
                        self.sessions.insert(full_key.clone(), legacy_record);
                    }
                }
            }
            full_key
        };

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

    /// 重置单条会话的水位记录（兼容完整 `session_id` 与无歧义历史 8 位短 ID 键，不影响同前缀其他会话）。
    pub fn reset_session(&mut self, session_id: &str) -> bool {
        let removed = remove_session_watermark_keys(&mut self.sessions, session_id);
        if removed {
            self.updated_at = Utc::now().to_rfc3339();
        }
        removed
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

    /// 导出 `session_id -> 已处理轮次` 的紧凑索引字典（供会话列表 O(1) 比对）。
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

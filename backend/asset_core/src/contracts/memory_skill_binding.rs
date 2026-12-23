use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// 生成技能绑定：由 `skills` 产出、`memory` 持久化到工单投影中的共享值对象。
///
/// 由于 `skills` 与 `memory` 是互不依赖的纵切，绑定结构作为纯数据契约保留在
/// 内核域层，避免任一方向引入跨切片依赖（ADR-0029）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct MemorySkillBinding {
    pub asset_id: String,
    pub asset_revision: i64,
    pub content_hash: String,
    pub entry_hash: String,
}

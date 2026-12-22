//! 「当前作用域最近一次**成功**会话同步时间」的只读聚合（#422）。
//!
//! 从 [`super::conversation_sync_support`] 拆出的独立文件：它是一次纯读查询，
//! 与同步编排（写流水线）在职责上互不相干，只为让 `conversation list` 的表尾
//! `Last sync:` 与 JSON `meta.last_sync_at` 有一个明确的口径来源。
//!
//! 纯读、零迁移、绝不触发同步。

use super::conversation_sync_contract::is_web_record_adapter;
use crate::backend::application::conversations::service::ConversationsService;
use crate::backend::application::prelude::*;
use crate::backend::application::{AppError, AppResult};

impl ConversationsService {
    /// 当前作用域内最近一次**成功**同步完成时间（`RFC3339` 文本；无记录为 `None`）。
    ///
    /// 作用域口径（ADR-0025 / #422）：
    /// - 只认 `plugin_enablements` 声明为启用的适配器（经 `list_conversation_adapters`
    ///   水合后的 `enabled` 字段），不读 `conversation_streams` 的启停；
    /// - 只认本地 `session` 适配器，`web_records` capability 或 `<id>-web` 后缀一律排除；
    /// - 传入 `adapter_id` 时收敛到该适配器；无可用适配器直接返回 `None`；
    /// - 只聚合 `completed` / `partial_success` 游标（`failed` / `cancelled` / `running`
    ///   不算成功），取 `julianday` 最大者。
    ///
    /// 纯读，零数据库迁移，绝不触发同步。
    pub async fn conversation_last_sync_at(
        &self,
        adapter_id: Option<&str>,
    ) -> AppResult<Option<String>> {
        let adapters = self.list_conversation_adapters().await?;
        let eligible = eligible_last_sync_adapters(&adapters, adapter_id);
        if eligible.is_empty() {
            return Ok(None);
        }
        crate::backend::store::latest_successful_conversation_sync_at_sqlx(
            self.kernel.pool(),
            &eligible,
        )
        .await
        .map_err(AppError::Store)
    }
}

/// 聚合口径的纯函数内核：从水合后的适配器列表里挑出**可计入 `Last sync`** 的 id。
///
/// 三个条件缺一不可——已启用（`plugin_enablements` 是 ADR-0025 的唯一声明源）、
/// 非 web 记录作用域、且匹配 `adapter_id` 收敛条件。
fn eligible_last_sync_adapters(
    adapters: &[ConversationAdapter],
    adapter_id: Option<&str>,
) -> Vec<String> {
    adapters
        .iter()
        .filter(|adapter| adapter.enabled)
        .filter(|adapter| !is_web_record_adapter(Some(adapter), &adapter.id))
        .filter(|adapter| adapter_id.is_none_or(|id| id == adapter.id))
        .map(|adapter| adapter.id.clone())
        .collect()
}

#[cfg(test)]
#[path = "conversation_last_sync_tests.rs"]
mod tests;

//! 会话同步的**纯函数契约**：记录类别归一、适配器筛选与 web 作用域判定。
//!
//! 这些函数不持有任何状态、不碰数据库，是 `conversation sync` 流水线与 `list`
//! 前置同步共用的判定内核。从 [`super::conversation_sync_support`] 拆出（#422 review），
//! 让只管编排的业务文件回到关注线以内；可见性维持原样（全部 `pub`），
//! **没有**为了拆文件把任何 private 项改正 `pub`。
//!
//! 唯一的「web 作用域」判定实现就是这里的 [`is_web_record_adapter`]：`web_records`
//! capability **或** id 以 `-web` 结尾。CLI 侧只做一层薄适配转调它，不得复制条件。

use crate::backend::application::prelude::*;
use crate::backend::application::{AppError, AppResult};
use serde_json::Value;

pub fn conversation_sync_result_value(
    result: crate::backend::store::ConversationImportResult,
    read: &crate::backend::infrastructure::conversations::ConversationSourceReadResult,
    retained_session_count: usize,
    mode: ConversationSyncMode,
) -> Value {
    let mut value = serde_json::json!(result);
    let Some(object) = value.as_object_mut() else {
        return value;
    };
    let store_skipped = object
        .get("skipped_session_count")
        .and_then(Value::as_u64)
        .unwrap_or(0) as usize;
    object.insert(
        "session_count".to_string(),
        serde_json::json!(read.discovered_session_count),
    );
    object.insert(
        "active_session_count".to_string(),
        serde_json::json!(read.active_session_count),
    );
    object.insert(
        "skipped_session_count".to_string(),
        serde_json::json!(read.skipped_session_count + store_skipped),
    );
    object.insert(
        "incremental".to_string(),
        serde_json::json!(read.incremental),
    );
    object.insert("mode".to_string(), serde_json::json!(mode));
    object.insert(
        "legacy_cards_upgraded".to_string(),
        serde_json::json!(read.legacy_cards_upgraded),
    );
    object.insert(
        "retained_session_count".to_string(),
        serde_json::json!(retained_session_count),
    );
    value
}

pub fn normalize_sync_record_kind(
    record_kind: Option<&str>,
) -> AppResult<Option<crate::backend::domain::conversations::ConversationRecordKind>> {
    let Some(record_kind) = record_kind.and_then(clean_non_empty_string) else {
        return Ok(None);
    };
    match record_kind.as_str() {
        "session" | "sessions" | "conversation" | "conversations" => Ok(Some(
            crate::backend::domain::conversations::ConversationRecordKind::Session,
        )),
        "web" | "web-record" | "web_record" | "web-records" | "web_records" => Ok(Some(
            crate::backend::domain::conversations::ConversationRecordKind::Web,
        )),
        _ => Err(AppError::Validation(format!(
            "unsupported conversation record kind: {record_kind}"
        ))),
    }
}

pub fn clean_non_empty_string(value: &str) -> Option<String> {
    let value = value.trim();
    (!value.is_empty()).then(|| value.to_ascii_lowercase())
}

pub fn sync_source_matches_record_kind(
    adapter: Option<&ConversationAdapter>,
    adapter_id: &str,
    record_kind: Option<crate::backend::domain::conversations::ConversationRecordKind>,
) -> bool {
    match record_kind {
        Some(crate::backend::domain::conversations::ConversationRecordKind::Session) => {
            !is_web_record_adapter(adapter, adapter_id)
        }
        Some(crate::backend::domain::conversations::ConversationRecordKind::Web) => {
            is_web_record_adapter(adapter, adapter_id)
        }
        None => true,
    }
}

pub fn filter_target_adapters<'a>(
    adapters: impl IntoIterator<Item = &'a ConversationAdapter>,
    adapter_id: Option<&'a str>,
    record_kind: Option<crate::backend::domain::conversations::ConversationRecordKind>,
) -> Vec<&'a ConversationAdapter> {
    adapters
        .into_iter()
        .filter(|adapter| adapter_id.is_none_or(|id| id == adapter.id))
        .filter(|adapter| sync_source_matches_record_kind(Some(adapter), &adapter.id, record_kind))
        .collect()
}

/// 判断一个适配器是否属于 **web 记录** 作用域（全仓唯一实现）。
///
/// 命中 `web_records` capability **或** id 以 `-web` 结尾。不能只判 id 后缀——
/// 带 capability 的自定义 web 包会被漏掉。
pub fn is_web_record_adapter(adapter: Option<&ConversationAdapter>, adapter_id: &str) -> bool {
    adapter.is_some_and(|adapter| {
        adapter
            .capabilities
            .iter()
            .any(|capability| capability == "web_records")
    }) || adapter_id.ends_with("-web")
}

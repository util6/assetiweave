//! 适配器工作区预检的结构化错误码（#322）。
//!
//! CLI 需要把四类阻断分别映射成不同的退出语义与提示文案，因此错误必须携带稳定
//! 的机器可读 `code`，而不是靠中文消息做字符串匹配。[`AppError::code`] 会原样
//! 返回这里的常量，`details` 里带上结构化上下文（如文件树 Diff）。

use asset_core::contracts::AppError;
use serde_json::Value;

/// 目录/清单/入口脚本不合法的包。
pub const PACKAGE_INVALID_CODE: &str = "conversation_adapter_package_invalid";
/// 内容变了但两份清单的 `version` 没有同步递增。
pub const VERSION_NOT_INCREMENTED_CODE: &str = "conversation_adapter_version_not_incremented";
/// 候选版本低于当前已激活版本。
pub const VERSION_DOWNGRADE_CODE: &str = "conversation_adapter_version_downgrade";
/// 用户模式下全新适配器缺少显式确认。
pub const CONFIRMATION_REQUIRED_CODE: &str = "conversation_adapter_confirmation_required";

pub(crate) fn package_invalid(message: impl Into<String>) -> AppError {
    domain_error(PACKAGE_INVALID_CODE, message.into(), None)
}

pub(crate) fn version_not_incremented(message: impl Into<String>, details: Value) -> AppError {
    domain_error(VERSION_NOT_INCREMENTED_CODE, message.into(), Some(details))
}

pub(crate) fn version_downgrade(message: impl Into<String>, details: Value) -> AppError {
    domain_error(VERSION_DOWNGRADE_CODE, message.into(), Some(details))
}

pub(crate) fn confirmation_required(message: impl Into<String>, details: Value) -> AppError {
    domain_error(CONFIRMATION_REQUIRED_CODE, message.into(), Some(details))
}

fn domain_error(code: &str, message: String, details: Option<Value>) -> AppError {
    AppError::Domain {
        code: code.to_string(),
        message,
        retryable: false,
        details: details.map(Box::new),
    }
}

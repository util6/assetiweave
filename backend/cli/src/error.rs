use asset_core::application::AppError;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, thiserror::Error, PartialEq, Eq)]
#[error("{message}")]
pub struct CliError {
    pub code: String,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub details: Option<serde_json::Value>,
}

impl CliError {
    pub fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
            hint: None,
            details: None,
        }
    }

    pub fn with_hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }

    pub fn with_details(mut self, details: serde_json::Value) -> Self {
        self.details = Some(details);
        self
    }

    pub fn new_with_hint(
        code: impl Into<String>,
        message: impl Into<String>,
        hint: impl Into<String>,
    ) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
            hint: Some(hint.into()),
            details: None,
        }
    }

    pub fn from_anyhow(err: &anyhow::Error) -> Self {
        if let Some(cli_err) = err.downcast_ref::<CliError>() {
            return cli_err.clone();
        }
        // `AppError::Domain` 的 code / details 会在 `from_anyhow` 的通用分支里
        // 退化成 `COMMAND_FAILED` + 格式化字符串；这里沿 `source()` 链向下查找
        // 真正的 `AppError`，把四个稳定的适配器校验码无损映射成 CLI 错误。
        for source in err.chain() {
            if let Some(app_err) = source.downcast_ref::<AppError>() {
                if let Some(mapped) = Self::from_app_error(app_err) {
                    return mapped;
                }
            }
        }
        CliError::new("COMMAND_FAILED", format!("{err:#}"))
    }

    /// 把 `AppError::Domain` 的四个适配器工作区稳定码映射成 CLI 错误码。
    ///
    /// 返回 `None` 表示不是本命令关心的错误，交由调用方退化为通用错误。
    /// `details`（含结构化 `file_diff`）原样透传，人类模式由
    /// [`crate::render::core::OutputRenderer`] 打印成 `Details:` 块。
    pub fn from_app_error(err: &AppError) -> Option<Self> {
        // Preserve `AMBIGUOUS_ID` candidate titles verbatim for local CLI callers
        // without running them through remote IPC keyword redaction (e.g. "SQL"/"token").
        if let AppError::Domain {
            code,
            message,
            details,
            ..
        } = err
        {
            if code == "ambiguous_id" {
                let mut mapped = Self::new_with_hint(
                    "AMBIGUOUS_ID",
                    message.clone(),
                    "pass a longer unambiguous `min_unique_prefix` from `error.details.candidates`",
                );
                if let Some(d) = details.as_deref() {
                    mapped = mapped.with_details(d.clone());
                }
                return Some(mapped);
            }
        }
        let view = err.view();
        let (code, hint) = match view.code.as_str() {
            "ambiguous_id" => (
                "AMBIGUOUS_ID",
                "pass a longer unambiguous `min_unique_prefix` from `error.details.candidates`",
            ),
            "conversation_adapter_package_invalid" => (
                "INVALID_ADAPTER_PACKAGE",
                "run 'aiwc conversation adapter upgrade <package-dir> --dry-run' to see which file fails validation, then fix the package layout and rerun",
            ),
            "conversation_adapter_version_not_incremented" => (
                "VERSION_BUMP_REQUIRED",
                "run 'aiwc conversation adapter upgrade' again after bumping `version` in both conversation-adapter-package.json and conversation-adapter.json",
            ),
            "conversation_adapter_version_downgrade" => (
                "VERSION_DOWNGRADE_REJECTED",
                "run 'aiwc conversation adapter unregister <adapter-id> --yes' and reinstall the older package to roll back a higher active version",
            ),
            "conversation_adapter_confirmation_required" => (
                "CONFIRMATION_REQUIRED",
                "run 'aiwc conversation adapter upgrade <package-dir> --dry-run' to preview, or add --yes to install the new adapter",
            ),
            // #462：挂载前同名冲突由 `asset_core` 共享预检返回结构化
            // `conflicts` details，原样透传给脚本与 AI 裁决。
            "asset_name_conflict" => (
                "NAME_CONFLICT",
                "remove one of the conflicting skills from the selection or group, then retry",
            ),
            // #348：`adapter enable/disable` 拿到空串 / 路径分隔符等不可写 id 时，
            // 后端归为 Validation；仅在适配器校验消息下给出 adapter list 提示，
            // 其他域（如 skill）统一给通用参数提示。
            "validation_error" => {
                let lower = view.message.to_ascii_lowercase();
                let hint = if lower.contains("adapter") || lower.contains("package") {
                    "run 'aiwc conversation adapter list' to see the installed adapter ids"
                } else {
                    "check command arguments and run with --help for valid usage"
                };
                ("INVALID_PARAMETER", hint)
            }
            _ => return None,
        };
        let mut mapped = Self::new_with_hint(code, view.message, hint);
        if let Some(details) = view.details.as_deref() {
            mapped = mapped.with_details(details.clone());
        }
        Some(mapped)
    }

    pub fn card_not_found(card_id: impl std::fmt::Display) -> Self {
        Self::new_with_hint(
            "CARD_NOT_FOUND",
            format!("Conversation card not found: {card_id}"),
            "run 'aiwc conversation outline' or 'aiwc conversation search'",
        )
    }

    pub fn outline_not_found(id: impl std::fmt::Display) -> Self {
        Self::new_with_hint(
            "OUTLINE_NOT_FOUND",
            format!("Conversation outline not found: {id}"),
            "run 'aiwc conversation list'",
        )
    }

    pub fn adapter_not_found(adapter_id: impl std::fmt::Display) -> Self {
        Self::new_with_hint(
            "ADAPTER_NOT_FOUND",
            format!("Conversation adapter not found: {adapter_id}"),
            "run 'aiwc conversation adapter list'",
        )
    }

    pub fn skill_not_found(name: impl std::fmt::Display) -> Self {
        Self::new_with_hint(
            "SKILL_NOT_FOUND",
            format!("Skill not found: {name}"),
            "run 'aiwc skill builtin list'",
        )
    }

    pub fn search_query_required() -> Self {
        Self::new_with_hint(
            "INVALID_PARAMETER",
            "Conversation search query is required",
            "run 'aiwc conversation search --query <QUERY>' or 'aiwc conversation list'",
        )
    }

    pub fn account_not_found(account_id: impl std::fmt::Display) -> Self {
        Self::new_with_hint(
            "ACCOUNT_NOT_FOUND",
            format!("Account not found: {account_id}"),
            "run 'aiwc account list'",
        )
    }
}

#[cfg(test)]
#[path = "error_tests.rs"]
mod tests;

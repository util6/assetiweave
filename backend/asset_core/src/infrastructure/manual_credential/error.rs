/// 手动凭据解析的结构化错误。
///
/// 所有 `reason` 都只能是"字段名 / 位置 / 结构"级别的固定描述，绝不携带用户输入
/// 的原文片段——粘贴内容本身就是凭据明文，任何回显都等同泄漏。
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ManualCredentialError {
    #[error("manual credential input is empty")]
    EmptyInput,

    #[error("manual credential input exceeds the {limit} byte limit")]
    InputTooLarge { limit: usize },

    #[error("manual credential format could not be recognized")]
    FormatUnrecognized,

    #[error("cURL command could not be parsed: {reason}")]
    CurlInvalid { reason: String },

    #[error("cURL option {option} is not supported for credential import")]
    CurlOptionUnsupported { option: String },

    #[error("cookie header could not be parsed: {reason}")]
    CookieHeaderInvalid { reason: String },

    #[error("cookie JSON could not be parsed: {reason}")]
    JsonInvalid { reason: String },

    #[error("cookie entry is invalid: {reason}")]
    CookieInvalid { reason: String },

    #[error("target site domain is required but was not provided")]
    DomainMissing,

    #[error("no usable cookie was found in the provided input")]
    NoCookiesFound,
}

impl ManualCredentialError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::EmptyInput => "manual_input_empty",
            Self::InputTooLarge { .. } => "manual_input_too_large",
            Self::FormatUnrecognized => "manual_format_unrecognized",
            Self::CurlInvalid { .. } => "manual_curl_invalid",
            Self::CurlOptionUnsupported { .. } => "manual_curl_option_unsupported",
            Self::CookieHeaderInvalid { .. } => "manual_cookie_header_invalid",
            Self::JsonInvalid { .. } => "manual_json_invalid",
            Self::CookieInvalid { .. } => "manual_cookie_invalid",
            Self::DomainMissing => "manual_domain_missing",
            Self::NoCookiesFound => "manual_no_cookies_found",
        }
    }

    pub fn recovery_hint(&self) -> Option<&'static str> {
        match self {
            Self::EmptyInput => Some("请粘贴 Cookie 请求头、cURL 命令或 JSON Cookie 列表。"),
            Self::FormatUnrecognized => {
                Some("未能识别输入格式，请显式选择 cURL / Cookie 头 / JSON 之一。")
            }
            Self::NoCookiesFound => Some("输入中未包含可用 Cookie，请在登录成功后重新复制。"),
            Self::CurlOptionUnsupported { .. } => {
                Some("请改用浏览器 DevTools 中的 Copy as cURL，或直接粘贴 Cookie 请求头。")
            }
            _ => None,
        }
    }
}

#[cfg(test)]
#[path = "error_tests.rs"]
mod tests;

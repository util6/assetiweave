use serde::{Deserialize, Serialize};
use std::fmt;

/// 受支持的外部浏览器内核：只覆盖 Chrome 与 Edge。
///
/// 产品范围明确排除 Safari / Firefox / Arc / Brave 等，因此这里刻意不提供
/// `Other` 变体——任何无法归一化的输入都必须显式失败，而不是被降级成"未知浏览器"
/// 后继续读取。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BrowserEngine {
    Chrome,
    Edge,
}

impl BrowserEngine {
    /// 稳定枚举顺序，用于"先 Chrome 再 Edge"的确定性输出。
    pub const ALL: [Self; 2] = [Self::Chrome, Self::Edge];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Chrome => "chrome",
            Self::Edge => "edge",
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::Chrome => "Google Chrome",
            Self::Edge => "Microsoft Edge",
        }
    }

    /// 容错解析外部输入的浏览器标识（命令参数、插件清单、前端选择）。
    pub fn parse(value: &str) -> Option<Self> {
        let normalized = value.trim().to_ascii_lowercase();
        match normalized.as_str() {
            "chrome" | "google-chrome" | "google chrome" | "googlechrome" => Some(Self::Chrome),
            "edge" | "microsoft-edge" | "microsoft edge" | "msedge" | "microsoftedge" => {
                Some(Self::Edge)
            }
            _ => None,
        }
    }

    /// macOS / Linux 钥匙串里 Safe Storage 主密钥的服务名。
    pub fn safe_storage_service(self) -> &'static str {
        match self {
            Self::Chrome => "Chrome Safe Storage",
            Self::Edge => "Microsoft Edge Safe Storage",
        }
    }

    /// macOS 钥匙串条目的 account 字段。
    pub fn safe_storage_account(self) -> &'static str {
        match self {
            Self::Chrome => "Chrome",
            Self::Edge => "Microsoft Edge",
        }
    }
}

impl fmt::Display for BrowserEngine {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

#[cfg(test)]
#[path = "engine_tests.rs"]
mod tests;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AppErrorView {
    pub code: String,
    pub message: String,
    pub retryable: bool,
    pub details: Option<Box<Value>>,
}

impl std::fmt::Display for AppErrorView {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{}: {}", self.code, self.message)
    }
}

/// 无堆分配判断 `Display` 输出是否与目标字符串完全一致。
pub(crate) fn display_eq(value: &impl std::fmt::Display, expected: &str) -> bool {
    use std::fmt::Write;
    struct MatchWriter<'a>(&'a str);
    impl Write for MatchWriter<'_> {
        fn write_str(&mut self, s: &str) -> std::fmt::Result {
            match self.0.strip_prefix(s) {
                Some(rest) => {
                    self.0 = rest;
                    Ok(())
                }
                None => Err(std::fmt::Error),
            }
        }
    }
    let mut writer = MatchWriter(expected);
    write!(writer, "{value}").is_ok() && writer.0.is_empty()
}

/// Structured disambiguation candidate returned when a short-ID prefix matches
/// more than one session, turn, or card (#491).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct AmbiguousIdCandidate {
    pub kind: String,
    pub full_id: String,
    pub min_unique_prefix: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
}

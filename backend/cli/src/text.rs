//! 终端文本的单行化与截断（`render` 与 `service` 共用的最基础工具）。
//!
//! 这里只放**无依赖的纯字符串处理**，不碰终端、不读环境、不做着色决策。
//! 之所以单独成模块（而不是塞进 `render::kit`）：`service` 层的告警摘要也要用它，
//! 让 `service` 反过来依赖 `render` 是错误的分层方向（#422 review：消除重复实现）。

/// 折叠所有换行/连续空白为单个空格，并按**字符数**截断到 `max_chars`。
///
/// 截断预算包含省略符本身：超长时返回值恰为 `max_chars` 个字符。
/// 未超长时返回折叠后的原文（不加省略符）；省略符本身比预算还长时只保留省略符。
pub fn single_line_truncated(text: &str, max_chars: usize, ellipsis: &str) -> String {
    let flattened = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let chars: Vec<char> = flattened.chars().collect();
    if chars.len() <= max_chars {
        return flattened;
    }
    let keep = max_chars.saturating_sub(ellipsis.chars().count());
    let mut truncated: String = chars[..keep].iter().collect();
    truncated.push_str(ellipsis);
    truncated
}

#[cfg(test)]
#[path = "text_tests.rs"]
mod tests;

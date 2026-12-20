use super::ConversationTurn;

pub const SESSION_SHORT_ID_BASE_LEN: usize = 8;
pub const TURN_SHORT_ID_BASE_LEN: usize = 8;
pub const CARD_SHORT_ID_BASE_LEN: usize = 12;
pub const MIN_ID_PREFIX_LEN: usize = 6;

pub fn conversation_id_hex_digest(value: &str) -> Option<String> {
    let normalized = value.trim().to_ascii_lowercase();
    find_conversation_hash(&normalized)
        .or_else(|| find_legacy_conversation_hash(&normalized))
        .map(str::to_string)
}

pub fn conversation_id_fragment_len(value: &str, len: usize) -> String {
    let normalized = value.trim().to_ascii_lowercase();
    find_conversation_hash(&normalized)
        .or_else(|| find_legacy_conversation_hash(&normalized))
        .unwrap_or(normalized.as_str())
        .chars()
        .take(len)
        .collect()
}

pub fn conversation_id_fragment(value: &str) -> String {
    conversation_id_fragment_len(value, SESSION_SHORT_ID_BASE_LEN)
}

pub fn conversation_card_id_fragment(value: &str) -> String {
    conversation_id_fragment_len(value, CARD_SHORT_ID_BASE_LEN)
}

/// Returns the lowercase hex prefix if `value` is a variable-length short-ID
/// search term (`8..=32` bare hex chars, or a domain-prefixed ID with `8..=64`
/// hex chars). Short 4–7 char English/hex words like `cafe` / `dead` return `None`.
pub fn conversation_id_search_fragment(value: &str) -> Option<String> {
    let normalized = value.trim().to_ascii_lowercase();
    if (8..=32).contains(&normalized.len())
        && normalized.bytes().all(|byte| byte.is_ascii_hexdigit())
    {
        return Some(normalized);
    }
    if let Some(prefix) = matched_conversation_domain_prefix(&normalized) {
        let rest = &normalized[prefix.len()..];
        if (8..=64).contains(&rest.len()) && rest.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Some(rest.to_string());
        }
        if let Some(hash) = find_conversation_hash(&normalized)
            .or_else(|| find_legacy_conversation_hash(&normalized))
        {
            return Some(hash.to_string());
        }
    }
    None
}

pub fn conversation_id_search_term(value: &str) -> Option<String> {
    let normalized = value.trim().to_ascii_lowercase();
    if (8..=32).contains(&normalized.len())
        && normalized.bytes().all(|byte| byte.is_ascii_hexdigit())
    {
        return Some(normalized);
    }
    if let Some(prefix) = matched_conversation_domain_prefix(&normalized) {
        let rest = &normalized[prefix.len()..];
        if ((8..=64).contains(&rest.len()) && rest.bytes().all(|byte| byte.is_ascii_hexdigit()))
            || find_conversation_hash(&normalized).is_some()
            || find_legacy_conversation_hash(&normalized).is_some()
        {
            return Some(normalized);
        }
    }
    None
}

fn matched_conversation_domain_prefix(value: &str) -> Option<&'static str> {
    [
        "conversation-session-",
        // 历史短 ID 引用可能仍带旧 `question` 前缀，识别后仅用于定位所属会话。
        "conversation-question-",
        "conversation-turn-",
        "conversation-part-",
        "web-record-session-",
        "web-record-question-",
        "web-record-turn-",
        "web-record-part-",
        "session-",
        "question-",
        "turn-",
        "part-",
    ]
    .into_iter()
    .find(|prefix| value.starts_with(prefix))
}

fn find_conversation_hash(value: &str) -> Option<&str> {
    find_hex_run(value, 64)
}

fn find_legacy_conversation_hash(value: &str) -> Option<&str> {
    find_hex_run_at_least(value, 12)
}

fn find_hex_run(value: &str, expected_length: usize) -> Option<&str> {
    let bytes = value.as_bytes();
    if bytes.len() < expected_length {
        return None;
    }
    let mut start = 0;
    while start < bytes.len() {
        if !bytes[start].is_ascii_hexdigit() {
            start += 1;
            continue;
        }
        let mut end = start + 1;
        while end < bytes.len() && bytes[end].is_ascii_hexdigit() {
            end += 1;
        }
        if end - start == expected_length {
            return value.get(start..end);
        }
        start = end;
    }
    None
}

fn find_hex_run_at_least(value: &str, minimum_length: usize) -> Option<&str> {
    let bytes = value.as_bytes();
    if bytes.len() < minimum_length {
        return None;
    }
    let mut start = 0;
    while start < bytes.len() {
        if !bytes[start].is_ascii_hexdigit() {
            start += 1;
            continue;
        }
        let mut end = start + 1;
        while end < bytes.len() && bytes[end].is_ascii_hexdigit() {
            end += 1;
        }
        if end - start >= minimum_length {
            return value.get(start..end);
        }
        start = end;
    }
    None
}

/// 历史未迁移库里可能残留下的伪轮次种类（子代理派发 / 接续 / 显式父级链接）。
fn is_legacy_pseudo_turn_kind(turn_kind: Option<&str>) -> bool {
    matches!(
        turn_kind,
        Some("subagent") | Some("agent") | Some("continuation") | Some("main_continuation")
    )
}

/// 一个主轮次及其被折叠进来的历史伪轮次。
///
/// ADR-0022 起子代理不再以伪轮次形式进入父会话，但历史库仍需读时兜底：
/// 伪轮次的 parts 归并进所属主轮次，伪轮次自身不暴露为顶层轮次。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoldedTurnGroup<T> {
    pub turn: T,
    pub folded_turns: Vec<T>,
}

impl<T> FoldedTurnGroup<T> {
    /// 主轮次在前，随后是按原始顺序折叠进来的历史伪轮次。
    pub fn iter_turns(&self) -> impl Iterator<Item = &T> {
        std::iter::once(&self.turn).chain(self.folded_turns.iter())
    }

    pub fn into_turns(self) -> impl Iterator<Item = T> {
        std::iter::once(self.turn).chain(self.folded_turns)
    }
}

/// 按「主轮次 + 历史伪轮次」折叠轮次序列。第一个轮次永远是主轮次。
pub fn fold_legacy_pseudo_turns(
    turns: Vec<ConversationTurn>,
) -> Vec<FoldedTurnGroup<ConversationTurn>> {
    fold_legacy_pseudo_turns_with_meta(
        turns,
        |turn| turn.turn_kind.as_deref(),
        |turn| turn.parent_turn_id.as_deref(),
    )
}

/// 泛化的折叠入口：让存储层在不构造领域 `ConversationTurn` 时也能复用同一规则。
pub fn fold_legacy_pseudo_turns_with_meta<T, K, P>(
    turns: Vec<T>,
    kind_extractor: K,
    parent_id_extractor: P,
) -> Vec<FoldedTurnGroup<T>>
where
    K: Fn(&T) -> Option<&str>,
    P: Fn(&T) -> Option<&str>,
{
    let mut groups: Vec<FoldedTurnGroup<T>> = Vec::new();
    for turn in turns {
        let is_pseudo = is_legacy_pseudo_turn_kind(kind_extractor(&turn))
            || parent_id_extractor(&turn).is_some();
        if is_pseudo {
            if let Some(previous) = groups.last_mut() {
                previous.folded_turns.push(turn);
                continue;
            }
        }
        groups.push(FoldedTurnGroup {
            turn,
            folded_turns: Vec::new(),
        });
    }
    groups
}

#[cfg(test)]
#[path = "grouping_tests.rs"]
mod tests;

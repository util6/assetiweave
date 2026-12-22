//! Pure string helpers for deriving short display fragments from canonical IDs.

pub const SESSION_SHORT_ID_BASE_LEN: usize = 8;
pub const TURN_SHORT_ID_BASE_LEN: usize = 8;
pub const CARD_SHORT_ID_BASE_LEN: usize = 12;
pub const MIN_ID_PREFIX_LEN: usize = 6;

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

pub(crate) fn find_conversation_hash(value: &str) -> Option<&str> {
    find_hex_run(value, 64)
}

pub(crate) fn find_legacy_conversation_hash(value: &str) -> Option<&str> {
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

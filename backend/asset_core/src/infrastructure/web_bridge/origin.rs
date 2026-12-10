//! 浏览器扩展 `Origin` 的严格校验（#410）。
//!
//! 只有两种合法形态被接受：
//!   * `chrome-extension://<32 位小写 a-p>`（Chromium 扩展 ID）
//!   * `moz-extension://<UUID>`（Firefox 内部 UUID，十六进制 + 连字符）
//!
//! 任何其它 scheme、端口、路径、大小写变体一律拒绝——`/v1/pair` 必须先通过本校验，
//! 之后 `/v1/ext/*` 再要求请求 `Origin` 与配对时锁定的值**逐字节相等**。

const CHROME_EXTENSION_SCHEME: &str = "chrome-extension://";
const MOZ_EXTENSION_SCHEME: &str = "moz-extension://";
const CHROME_EXTENSION_ID_LEN: usize = 32;

/// 该 `Origin` 是否是合法的浏览器扩展来源。
pub fn is_valid_extension_origin(origin: &str) -> bool {
    if let Some(rest) = origin.strip_prefix(CHROME_EXTENSION_SCHEME) {
        return is_chrome_extension_id(rest);
    }
    if let Some(rest) = origin.strip_prefix(MOZ_EXTENSION_SCHEME) {
        return is_firefox_extension_uuid(rest);
    }
    false
}

fn is_chrome_extension_id(value: &str) -> bool {
    value.len() == CHROME_EXTENSION_ID_LEN
        && value.bytes().all(|byte| (b'a'..=b'p').contains(&byte))
}

fn is_firefox_extension_uuid(value: &str) -> bool {
    let bytes = value.as_bytes();
    if bytes.len() != 36 {
        return false;
    }
    for (index, byte) in bytes.iter().enumerate() {
        let is_dash_slot = matches!(index, 8 | 13 | 18 | 23);
        if is_dash_slot {
            if *byte != b'-' {
                return false;
            }
            continue;
        }
        if !byte.is_ascii_hexdigit() {
            return false;
        }
    }
    true
}

#[cfg(test)]
#[path = "origin_tests.rs"]
mod tests;

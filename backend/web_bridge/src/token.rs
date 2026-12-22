//! 伴侣 Bearer 令牌的生成与摘要（#410）。
//!
//! 明文令牌只在 `/v1/pair` 的响应体里出现一次；落库的只有 SHA-256 十六进制摘要。

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use sha2::{Digest, Sha256};

/// 令牌随机字节数。
const TOKEN_BYTES: usize = 32;

/// 生成 32 字节随机 `base64url`（无填充）Bearer 令牌。
///
/// 熵源是两次 `uuid::Uuid::new_v4()`（各 122 bit 随机），拼接后恰好 32 字节。
pub fn generate_bearer_token() -> String {
    let mut bytes = [0_u8; TOKEN_BYTES];
    let first = uuid::Uuid::new_v4();
    let second = uuid::Uuid::new_v4();
    bytes[..16].copy_from_slice(first.as_bytes());
    bytes[16..].copy_from_slice(second.as_bytes());
    URL_SAFE_NO_PAD.encode(bytes)
}

/// 令牌的 SHA-256 十六进制摘要（库内唯一保存形态）。
pub fn sha256_hex(token: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(token.as_bytes());
    format!("{:x}", hasher.finalize())
}

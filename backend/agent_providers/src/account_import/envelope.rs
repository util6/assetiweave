//! In-memory decoding of the external store's local-key `AES-256-GCM` envelopes.
//!
//! The external account store keeps OAuth material encrypted with a key that lives **next to
//! the data** (`secure-account-storage.key` / `account-token.key`). Decoding it here is what
//! makes an import a zero-interaction operation: nothing in this module touches the operating
//! system's keychain, so no permission dialog can appear and no keychain entry is created.
//!
//! Everything is best-effort by construction: a key that cannot be read, an envelope whose
//! algorithm is not `AES-256-GCM`, or a tag that does not verify all yield `None`, and the
//! caller degrades to "this account's credential is not readable read-only" instead of
//! guessing.

use std::path::Path;

use aes_gcm::{
    aead::{Aead, KeyInit},
    Aes256Gcm, Nonce,
};
use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD, URL_SAFE, URL_SAFE_NO_PAD};
use base64::Engine as _;
use serde_json::Value;

/// Key files the external store is known to use, in probe order.
pub(super) const KEY_FILE_NAMES: [&str; 2] = ["secure-account-storage.key", "account-token.key"];

/// GCM nonce length used by the external store's envelopes.
const NONCE_LEN: usize = 12;

/// A decoded 256-bit local key.
pub(super) struct LocalKey(Aes256Gcm);

/// Loads the local key from `root`, trying every known file name.
///
/// Returns `None` when no key file exists or none of them yields exactly 32 key bytes.
pub(super) fn load_local_key(root: &Path) -> Option<LocalKey> {
    for name in KEY_FILE_NAMES {
        let path = root.join(name);
        let Ok(bytes) = std::fs::read(&path) else {
            continue;
        };
        if let Some(key) = parse_key_material(&bytes) {
            return Some(LocalKey(key));
        }
    }
    None
}

/// Interprets raw key-file bytes as a 256-bit key.
///
/// The external store has shipped several encodings across versions, so the accepted set is
/// deliberately wide but always ends in exactly 32 bytes: raw bytes, hex, base64 (standard or
/// URL-safe, padded or not), or a JSON object carrying one of those under a key field.
fn parse_key_material(bytes: &[u8]) -> Option<Aes256Gcm> {
    if bytes.len() == 32 {
        return Aes256Gcm::new_from_slice(bytes).ok();
    }
    let text = std::str::from_utf8(bytes).ok()?.trim();
    if text.is_empty() {
        return None;
    }
    if let Ok(value) = serde_json::from_str::<Value>(text) {
        if let Some(inner) = ["key", "value", "secret", "masterKey", "master_key"]
            .iter()
            .find_map(|name| value.get(*name).and_then(Value::as_str))
        {
            return parse_key_text(inner);
        }
    }
    parse_key_text(text)
}

fn parse_key_text(text: &str) -> Option<Aes256Gcm> {
    let trimmed = text.trim();
    if trimmed.len() == 64 {
        if let Some(raw) = decode_hex(trimmed) {
            return Aes256Gcm::new_from_slice(&raw).ok();
        }
    }
    let raw = decode_base64(trimmed)?;
    if raw.len() != 32 {
        return None;
    }
    Aes256Gcm::new_from_slice(&raw).ok()
}

/// Decrypts one envelope value with `key`.
///
/// Accepts both shapes the store uses:
///
/// * [`SecureAccountEnvelope`](Value) — an object whose `ciphertext` field carries the sealed
///   bytes, with the nonce and (optionally) the tag as sibling fields;
/// * the legacy `token_encrypted` string — a single blob of `nonce || ciphertext || tag`.
///
/// [`SecureAccountEnvelope`]: https://datatracker.ietf.org/doc/html/rfc5116
pub(super) fn decrypt_envelope(value: &Value, key: &LocalKey) -> Option<Vec<u8>> {
    match value {
        Value::String(blob) => decrypt_blob(&decode_base64(blob)?, None, key),
        Value::Object(map) => {
            if !algorithm_supported(map.get("alg").or_else(|| map.get("algorithm"))) {
                return None;
            }
            let ciphertext = ["ciphertext", "cipherText", "data", "payload"]
                .iter()
                .find_map(|name| map.get(*name).and_then(Value::as_str))
                .and_then(decode_base64)?;
            let nonce = ["nonce", "iv", "ivB64", "iv_b64"]
                .iter()
                .find_map(|name| map.get(*name).and_then(Value::as_str))
                .and_then(decode_base64)?;
            if let Some(plaintext) = decrypt_with_nonce(&ciphertext, &nonce, key) {
                return Some(plaintext);
            }
            // A detached tag is not part of `ciphertext`; re-append it to rebuild the
            // combined form the AEAD expects.
            let tag = ["tag", "authTag", "auth_tag"]
                .iter()
                .find_map(|name| map.get(*name).and_then(Value::as_str))
                .and_then(decode_base64)?;
            let mut combined = ciphertext;
            combined.extend_from_slice(&tag);
            decrypt_with_nonce(&combined, &nonce, key)
        }
        _ => None,
    }
}

/// Rejects an envelope that declares an algorithm this build cannot decrypt.
fn algorithm_supported(algorithm: Option<&Value>) -> bool {
    match algorithm.and_then(Value::as_str) {
        None => true,
        Some(raw) => {
            let normalized = raw.trim().to_ascii_lowercase().replace(['_', ' '], "-");
            matches!(
                normalized.as_str(),
                "aes-256-gcm" | "aes256gcm" | "aes-256-gcm-nopad"
            )
        }
    }
}

/// Decrypts `ciphertext`, taking the nonce from `nonce` or from the blob's own prefix.
fn decrypt_blob(ciphertext: &[u8], nonce: Option<Vec<u8>>, key: &LocalKey) -> Option<Vec<u8>> {
    match nonce {
        Some(nonce) => decrypt_with_nonce(ciphertext, &nonce, key),
        None => {
            if ciphertext.len() <= NONCE_LEN {
                return None;
            }
            let (prefix, sealed) = ciphertext.split_at(NONCE_LEN);
            decrypt_with_nonce(sealed, prefix, key)
        }
    }
}

fn decrypt_with_nonce(sealed: &[u8], nonce: &[u8], key: &LocalKey) -> Option<Vec<u8>> {
    if nonce.len() != NONCE_LEN {
        return None;
    }
    key.0
        .decrypt(Nonce::from_slice(nonce), sealed)
        .ok()
        .filter(|plaintext| !plaintext.is_empty())
}

/// Tolerant base64 decoding: standard or URL-safe, padded or not.
pub(super) fn decode_base64(raw: &str) -> Option<Vec<u8>> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    for engine in [&STANDARD, &STANDARD_NO_PAD, &URL_SAFE, &URL_SAFE_NO_PAD] {
        if let Ok(bytes) = engine.decode(trimmed) {
            return Some(bytes);
        }
    }
    None
}

/// Encodes bytes as standard padded base64 (used for SQLite BLOB columns).
pub(super) fn encode_base64(bytes: &[u8]) -> String {
    STANDARD.encode(bytes)
}

fn decode_hex(raw: &str) -> Option<Vec<u8>> {
    if !raw.len().is_multiple_of(2) {
        return None;
    }
    (0..raw.len())
        .step_by(2)
        .map(|index| u8::from_str_radix(&raw[index..index + 2], 16).ok())
        .collect()
}

#[cfg(test)]
#[path = "envelope_tests.rs"]
mod tests;

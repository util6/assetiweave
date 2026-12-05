use super::{
    derive_safe_storage_key, CookieDecryptFailure, CookieDecryptor, CookieDecryptorFactory,
    HostCookieDecryptorFactory, SafeStorageCipher, SafeStorageKey, V10CookieDecryptor,
};
use crate::backend::infrastructure::system_browser::engine::BrowserEngine;
use crate::backend::infrastructure::system_browser::error::BrowserReadError;
use crate::backend::infrastructure::system_browser::key_source::SafeStorageKeySource;
use crate::backend::infrastructure::system_browser::local_state::LocalState;

fn hex(value: &str) -> Vec<u8> {
    (0..value.len())
        .step_by(2)
        .map(|index| u8::from_str_radix(&value[index..index + 2], 16).expect("hex"))
        .collect()
}

/// 与 Chromium `os_crypt` 一致的载荷：前缀 `v10` + 密文。
fn payload(scheme: &str, body: &str) -> Vec<u8> {
    let mut bytes = scheme.as_bytes().to_vec();
    bytes.extend(hex(body));
    bytes
}

#[test]
fn pbkdf2_matches_chromium_safe_storage_vectors() {
    // 向量由 Python hashlib.pbkdf2_hmac 独立计算，salt 固定 `saltysalt`。
    let linux = derive_safe_storage_key(b"peanuts", 1);
    assert_eq!(
        linux.to_vec(),
        hex("fd621fe5a2b402539dfa147ca9272778"),
        "linux basic password store"
    );

    let macos = derive_safe_storage_key(b"test-password", 1003);
    assert_eq!(
        macos.to_vec(),
        hex("c0ffe4c25f07f62bfc6ab011d9efa54e"),
        "macOS keychain password"
    );
}

#[test]
fn v10_cbc_payload_decrypts_like_chromium() {
    // 向量由 openssl enc -aes-128-cbc（IV = 16 个空格）独立计算。
    let key = derive_safe_storage_key(b"peanuts", 1);
    let decryptor = V10CookieDecryptor::new(SafeStorageKey::aes128_cbc(key));

    let plaintext = decryptor
        .decrypt(&payload("v10", "b3b6d534338f5a3d7d9adc5e33da6a99"))
        .expect("decrypt");
    assert_eq!(plaintext, "abc123");
}

#[test]
fn v10_payload_uses_the_derived_macos_key() {
    let key = derive_safe_storage_key(b"test-password", 1003);
    let decryptor = V10CookieDecryptor::new(SafeStorageKey::aes128_cbc(key));

    let plaintext = decryptor
        .decrypt(&payload("v10", "4fb3fdd599f67e925dc6d2262d38bfc5"))
        .expect("decrypt");
    assert_eq!(plaintext, "hello-chrome");
}

#[test]
fn v11_gcm_payload_decrypts_on_the_windows_scheme() {
    // nonce(12) + ciphertext + tag(16)，密钥为 32 字节 0x00..0x1f。
    let key: [u8; 32] = std::array::from_fn(|index| index as u8);
    let decryptor = V10CookieDecryptor::new(SafeStorageKey::aes256_gcm(key));

    let plaintext = decryptor
        .decrypt(&payload(
            "v11",
            "000102030405060708090a0b2061bb36a68aad70e424c2972458c22b8182243b6bb8e363dea1",
        ))
        .expect("decrypt");
    assert_eq!(plaintext, "gcm-cookie");
}

#[test]
fn app_bound_v20_payloads_are_rejected_instead_of_treated_as_plaintext() {
    let key = derive_safe_storage_key(b"peanuts", 1);
    let decryptor = V10CookieDecryptor::new(SafeStorageKey::aes128_cbc(key));

    assert_eq!(
        decryptor.decrypt(&payload("v20", "b3b6d534338f5a3d7d9adc5e33da6a99")),
        Err(CookieDecryptFailure::UnsupportedScheme)
    );
}

#[test]
fn legacy_plaintext_values_are_passed_through() {
    let key = derive_safe_storage_key(b"peanuts", 1);
    let decryptor = V10CookieDecryptor::new(SafeStorageKey::aes128_cbc(key));

    assert_eq!(
        decryptor.decrypt(b"legacy-plain-value").expect("plain"),
        "legacy-plain-value"
    );
}

#[test]
fn malformed_payloads_fail_without_panicking() {
    let key = derive_safe_storage_key(b"peanuts", 1);
    let decryptor = V10CookieDecryptor::new(SafeStorageKey::aes128_cbc(key));

    assert_eq!(
        decryptor.decrypt(b""),
        Err(CookieDecryptFailure::NotEncrypted)
    );
    assert_eq!(
        decryptor.decrypt(b"v1"),
        Err(CookieDecryptFailure::MalformedPayload)
    );
    assert_eq!(
        decryptor.decrypt(b"v10"),
        Err(CookieDecryptFailure::MalformedPayload)
    );
    assert_eq!(
        decryptor.decrypt(b"v10short"),
        Err(CookieDecryptFailure::MalformedPayload)
    );
    assert_eq!(
        decryptor.decrypt(&payload("v10", "00000000000000000000000000000000")),
        Err(CookieDecryptFailure::DecryptFailed)
    );
}

#[test]
fn gcm_key_against_cbc_payload_degrades_to_a_decrypt_failure() {
    let gcm = V10CookieDecryptor::new(SafeStorageKey::aes256_gcm([7u8; 32]));
    assert_eq!(
        gcm.decrypt(&payload("v10", "b3b6d534338f5a3d7d9adc5e33da6a99")),
        Err(CookieDecryptFailure::MalformedPayload)
    );
}

#[test]
fn safe_storage_key_debug_never_exposes_key_material() {
    let key = SafeStorageKey::aes128_cbc([0xAB; 16]);
    let rendered = format!("{key:?}");

    assert!(rendered.contains("Aes128Cbc"));
    assert!(!rendered.contains("ab"));
    assert!(!rendered.contains("171"));
    assert!(rendered.contains("redacted"));
    assert_eq!(key.cipher(), SafeStorageCipher::Aes128Cbc);
}

struct FakeKeySource;

impl SafeStorageKeySource for FakeKeySource {
    fn load_key(
        &self,
        _engine: BrowserEngine,
        _local_state: &LocalState,
    ) -> Result<SafeStorageKey, BrowserReadError> {
        Ok(SafeStorageKey::aes128_cbc(derive_safe_storage_key(
            b"peanuts", 1,
        )))
    }
}

#[test]
fn factory_uses_the_injected_key_source() {
    let factory = HostCookieDecryptorFactory::with_key_source(std::sync::Arc::new(FakeKeySource));
    let local_state = LocalState::default();
    let decryptor = factory
        .create(BrowserEngine::Chrome, &local_state)
        .expect("decryptor");

    assert_eq!(
        decryptor
            .decrypt(&payload("v10", "b3b6d534338f5a3d7d9adc5e33da6a99"))
            .expect("decrypt"),
        "abc123"
    );
}

use super::engine::BrowserEngine;
use super::error::BrowserReadError;
use super::key_source::{HostSafeStorageKeySource, SafeStorageKeySource};
use super::local_state::LocalState;
use aes::Aes128;
use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce};
use cbc::cipher::block_padding::Pkcs7;
use cbc::cipher::{BlockDecryptMut, KeyIvInit};
use cbc::Decryptor;
use pbkdf2::pbkdf2_hmac;
use sha1::Sha1;
use std::fmt;
use std::sync::Arc;

type Aes128CbcDec = Decryptor<Aes128>;

/// Chromium Safe Storage 使用的对称算法。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SafeStorageCipher {
    /// macOS / Linux：PBKDF2 派生 16 字节密钥 + AES-128-CBC（IV 为 16 个空格）。
    Aes128Cbc,
    /// Windows：DPAPI 解密出的 32 字节密钥 + AES-256-GCM（前 12 字节为 nonce）。
    Aes256Gcm,
}

/// Safe Storage 主密钥。`Debug` 只暴露算法与长度，绝不打印密钥字节。
#[derive(Clone)]
pub struct SafeStorageKey {
    cipher: SafeStorageCipher,
    bytes: Vec<u8>,
}

impl SafeStorageKey {
    pub fn aes128_cbc(bytes: [u8; 16]) -> Self {
        Self {
            cipher: SafeStorageCipher::Aes128Cbc,
            bytes: bytes.to_vec(),
        }
    }

    pub fn aes256_gcm(bytes: [u8; 32]) -> Self {
        Self {
            cipher: SafeStorageCipher::Aes256Gcm,
            bytes: bytes.to_vec(),
        }
    }

    pub fn cipher(&self) -> SafeStorageCipher {
        self.cipher
    }

    fn bytes(&self) -> &[u8] {
        &self.bytes
    }
}

impl fmt::Debug for SafeStorageKey {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SafeStorageKey")
            .field("cipher", &self.cipher)
            .field("key", &format_args!("[redacted:{}b]", self.bytes.len()))
            .finish()
    }
}

/// 单条 Cookie 解密失败的原因。全部为结构化枚举，不携带任何密文或明文。
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum CookieDecryptFailure {
    #[error("cookie value is not encrypted")]
    NotEncrypted,
    #[error("cookie ciphertext is malformed")]
    MalformedPayload,
    #[error("cookie decryption failed")]
    DecryptFailed,
    #[error("decrypted cookie value is not valid UTF-8")]
    InvalidUtf8,
    #[error("cookie encryption scheme is not supported")]
    UnsupportedScheme,
}

/// Cookie 解密接缝。
///
/// 生产实现走真实平台密钥链路；测试注入固定密钥的 [`V10CookieDecryptor`] 或
/// 自定义 Fake，做到零触碰开发者本机浏览器、零系统钥匙串弹窗。
pub trait CookieDecryptor: Send + Sync {
    fn decrypt(&self, encrypted_value: &[u8]) -> Result<String, CookieDecryptFailure>;
}

/// 按 Chromium `v10` / `v11` 封装格式解密的实现。
pub struct V10CookieDecryptor {
    key: SafeStorageKey,
}

impl V10CookieDecryptor {
    pub fn new(key: SafeStorageKey) -> Self {
        Self { key }
    }
}

impl CookieDecryptor for V10CookieDecryptor {
    fn decrypt(&self, encrypted_value: &[u8]) -> Result<String, CookieDecryptFailure> {
        if encrypted_value.is_empty() {
            return Err(CookieDecryptFailure::NotEncrypted);
        }
        if encrypted_value.len() < 3 {
            return Err(CookieDecryptFailure::MalformedPayload);
        }

        let (scheme, payload) = encrypted_value.split_at(3);
        if scheme == b"v20" {
            // Chrome 127+ 的 App-Bound Encryption 需要系统级密钥服务，当前不支持；
            // 必须显式失败，绝不能把密文当成明文 Cookie 导入。
            return Err(CookieDecryptFailure::UnsupportedScheme);
        }
        if scheme != b"v10" && scheme != b"v11" {
            // 无 v10/v11 前缀的值在旧版 Chrome 中是明文存储。
            return String::from_utf8(encrypted_value.to_vec())
                .map_err(|_| CookieDecryptFailure::MalformedPayload);
        }

        let plaintext = match self.key.cipher {
            SafeStorageCipher::Aes128Cbc => decrypt_cbc(self.key.bytes(), payload)?,
            SafeStorageCipher::Aes256Gcm => decrypt_gcm(self.key.bytes(), payload)?,
        };
        String::from_utf8(plaintext).map_err(|_| CookieDecryptFailure::InvalidUtf8)
    }
}

/// 生产环境的解密器工厂：只有在第二步显式读取 Cookie 时才会触碰平台密钥。
pub struct HostCookieDecryptorFactory {
    keys: Arc<dyn SafeStorageKeySource>,
}

impl HostCookieDecryptorFactory {
    pub fn new() -> Self {
        Self {
            keys: Arc::new(HostSafeStorageKeySource),
        }
    }

    pub fn with_key_source(keys: Arc<dyn SafeStorageKeySource>) -> Self {
        Self { keys }
    }
}

impl Default for HostCookieDecryptorFactory {
    fn default() -> Self {
        Self::new()
    }
}

impl CookieDecryptorFactory for HostCookieDecryptorFactory {
    fn create(
        &self,
        engine: BrowserEngine,
        local_state: &LocalState,
    ) -> Result<Box<dyn CookieDecryptor>, BrowserReadError> {
        let key = self.keys.load_key(engine, local_state)?;
        Ok(Box::new(V10CookieDecryptor::new(key)))
    }
}

/// 解密器工厂接缝：把"平台密钥来源"与"读取器"解耦，便于注入 Fake。
pub trait CookieDecryptorFactory: Send + Sync {
    fn create(
        &self,
        engine: BrowserEngine,
        local_state: &LocalState,
    ) -> Result<Box<dyn CookieDecryptor>, BrowserReadError>;
}

/// Chrome / Edge 在 macOS 上用固定 IV（16 个空格）做 AES-128-CBC 解密。
const CBC_IV: [u8; 16] = [0x20; 16];

/// PBKDF2-HMAC-SHA1 派生 Safe Storage 主密钥（salt 固定为 `saltysalt`）。
///
/// macOS Chrome 使用 1003 次迭代；Linux 的 "peanuts" 兼容模式只迭代 1 次。
pub fn derive_safe_storage_key(password: &[u8], iterations: u32) -> [u8; 16] {
    let mut key = [0u8; 16];
    pbkdf2_hmac::<Sha1>(password, b"saltysalt", iterations, &mut key);
    key
}

fn decrypt_cbc(key: &[u8], payload: &[u8]) -> Result<Vec<u8>, CookieDecryptFailure> {
    if key.len() != 16 || payload.is_empty() || !payload.len().is_multiple_of(16) {
        return Err(CookieDecryptFailure::MalformedPayload);
    }
    let mut buffer = payload.to_vec();
    let cipher = Aes128CbcDec::new_from_slices(key, &CBC_IV)
        .map_err(|_| CookieDecryptFailure::MalformedPayload)?;
    let plaintext = cipher
        .decrypt_padded_mut::<Pkcs7>(&mut buffer)
        .map_err(|_| CookieDecryptFailure::DecryptFailed)?;
    Ok(plaintext.to_vec())
}

fn decrypt_gcm(key: &[u8], payload: &[u8]) -> Result<Vec<u8>, CookieDecryptFailure> {
    // nonce(12) + 至少一个密文块 + tag(16)
    if key.len() != 32 || payload.len() <= 12 + 16 {
        return Err(CookieDecryptFailure::MalformedPayload);
    }
    let cipher =
        Aes256Gcm::new_from_slice(key).map_err(|_| CookieDecryptFailure::MalformedPayload)?;
    let nonce = Nonce::from_slice(&payload[..12]);
    cipher
        .decrypt(nonce, &payload[12..])
        .map_err(|_| CookieDecryptFailure::DecryptFailed)
}

#[cfg(test)]
#[path = "decryptor_tests.rs"]
mod tests;

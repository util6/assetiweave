use super::decryptor::{derive_safe_storage_key, SafeStorageKey};
use super::engine::BrowserEngine;
use super::error::BrowserReadError;
use super::local_state::LocalState;

/// 平台 Safe Storage 主密钥来源接缝。
///
/// 只有这一步会触碰系统钥匙串（macOS）或 DPAPI（Windows），因此它被严格挡在
/// 第二步显式导入之后：枚举 Profile 的路径永远不会调用到这里。
pub trait SafeStorageKeySource: Send + Sync {
    fn load_key(
        &self,
        engine: BrowserEngine,
        local_state: &LocalState,
    ) -> Result<SafeStorageKey, BrowserReadError>;
}

/// 宿主机真实密钥来源。
pub struct HostSafeStorageKeySource;

impl SafeStorageKeySource for HostSafeStorageKeySource {
    fn load_key(
        &self,
        engine: BrowserEngine,
        local_state: &LocalState,
    ) -> Result<SafeStorageKey, BrowserReadError> {
        #[cfg(target_os = "macos")]
        {
            let _ = local_state;
            macos_safe_storage_key(engine)
        }
        #[cfg(target_os = "windows")]
        {
            let _ = engine;
            windows_safe_storage_key(local_state)
        }
        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        {
            let _ = (engine, local_state);
            linux_safe_storage_key()
        }
    }
}

/// macOS：从登录钥匙串取 `Chrome Safe Storage` / `Microsoft Edge Safe Storage`，
/// 再按 1003 次 PBKDF2-HMAC-SHA1 派生 16 字节 AES-128 密钥。
///
/// 这是第二步才会触发的唯一一次系统授权点；用户拒绝时映射为可恢复的权限错误。
#[cfg(target_os = "macos")]
fn macos_safe_storage_key(engine: BrowserEngine) -> Result<SafeStorageKey, BrowserReadError> {
    use security_framework::passwords::{generic_password, PasswordOptions};

    const ERR_SEC_ITEM_NOT_FOUND: i32 = -25300;
    const ERR_SEC_AUTH_FAILED: i32 = -25293;
    const ERR_SEC_USER_CANCELED: i32 = -128;

    let options = PasswordOptions::new_generic_password(
        engine.safe_storage_service(),
        engine.safe_storage_account(),
    );
    let password = generic_password(options).map_err(|error| match error.code() {
        ERR_SEC_ITEM_NOT_FOUND => BrowserReadError::KeyUnavailable {
            reason: format!("{} keychain item was not found", engine.display_name()),
        },
        ERR_SEC_AUTH_FAILED | ERR_SEC_USER_CANCELED => BrowserReadError::PermissionDenied,
        status => BrowserReadError::KeyUnavailable {
            reason: format!("keychain read failed with status {status}"),
        },
    })?;

    Ok(SafeStorageKey::aes128_cbc(derive_safe_storage_key(
        &password, 1003,
    )))
}

/// Windows：`os_crypt.encrypted_key` 是 `DPAPI` 前缀 + DPAPI 加密的 32 字节主密钥。
#[cfg(target_os = "windows")]
fn windows_safe_storage_key(local_state: &LocalState) -> Result<SafeStorageKey, BrowserReadError> {
    use base64::engine::general_purpose::STANDARD;
    use base64::Engine as _;

    let encoded = local_state
        .encrypted_key()
        .ok_or_else(|| BrowserReadError::KeyUnavailable {
            reason: "os_crypt.encrypted_key is missing from Local State".to_string(),
        })?;
    let decoded =
        STANDARD
            .decode(encoded.trim())
            .map_err(|_| BrowserReadError::KeyUnavailable {
                reason: "os_crypt.encrypted_key is not valid base64".to_string(),
            })?;
    let payload = decoded.strip_prefix(b"DPAPI").ok_or_else(|| {
        BrowserReadError::UnsupportedCookieEncryption {
            reason: "unknown os_crypt key envelope".to_string(),
        }
    })?;
    let key = dpapi_unprotect(payload)?;
    let key: [u8; 32] = key
        .try_into()
        .map_err(|_| BrowserReadError::KeyUnavailable {
            reason: "unprotected Safe Storage key has an unexpected length".to_string(),
        })?;
    Ok(SafeStorageKey::aes256_gcm(key))
}

/// Linux：Chromium 在没有可用密钥环（`basic` 密码存储）时使用固定口令 `peanuts`，
/// 仅 1 次 PBKDF2 迭代。走 libsecret 的 `v11` 载荷无法在此模式下解开，会作为
/// 单条解密失败被跳过，不影响其它 Cookie。
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
fn linux_safe_storage_key() -> Result<SafeStorageKey, BrowserReadError> {
    Ok(SafeStorageKey::aes128_cbc(derive_safe_storage_key(
        b"peanuts", 1,
    )))
}

/// DPAPI 解包。使用 `CRYPTPROTECT_UI_FORBIDDEN`，避免任何系统弹窗。
#[cfg(target_os = "windows")]
fn dpapi_unprotect(payload: &[u8]) -> Result<Vec<u8>, BrowserReadError> {
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{CryptUnprotectData, CRYPT_INTEGER_BLOB};

    const CRYPTPROTECT_UI_FORBIDDEN: u32 = 0x1;

    let mut input = CRYPT_INTEGER_BLOB {
        cbData: payload.len() as u32,
        pbData: payload.as_ptr() as *mut u8,
    };
    let mut output = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: std::ptr::null_mut(),
    };

    // SAFETY: 输入/输出描述符均指向本栈帧内有效内存，输出缓冲由系统分配并在下方 LocalFree。
    let ok = unsafe {
        CryptUnprotectData(
            &mut input,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output,
        )
    };
    if ok == 0 {
        // `CRYPTPROTECT_UI_FORBIDDEN` 下 DPAPI 不会弹窗，失败多为密钥不可用或数据损坏，
        // 属于不可通过"重试/授权"恢复的情况，因此不映射为可重试的权限错误。
        return Err(BrowserReadError::KeyUnavailable {
            reason: "DPAPI could not unprotect the Safe Storage key".to_string(),
        });
    }

    // SAFETY: 成功返回时 pbData/cbData 由系统分配，读取后立即释放。
    let bytes = unsafe { std::slice::from_raw_parts(output.pbData, output.cbData as usize) };
    let collected = bytes.to_vec();
    unsafe {
        LocalFree(output.pbData as *mut core::ffi::c_void);
    }
    Ok(collected)
}

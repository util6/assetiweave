//! 本机 Chrome / Edge Profile 静默读取底座（Issue #262）。
//!
//! 本模块只负责"把用户本机已有的登录态安全地取出来"，不做账号校验、不做入库、
//! 不做隔离 Profile 托管——那些属于 `AppService` 的编排职责（Issue #269）。
//!
//! 两层严格分离的能力对应 [`SystemBrowserReader`] 的两个方法：
//!
//! 1. [`SystemBrowserReader::list_profiles`]：仅解析各浏览器的 `Local State` 普通
//!    元数据文件与 Profile 目录名，绝不打开 Cookie 数据库、绝不读取 `os_crypt`
//!    密钥、绝不访问系统钥匙串，因此零授权弹窗。
//! 2. [`SystemBrowserReader::read_profile_cookies`]：仅在显式调用时读取选定
//!    Profile 的 Cookie 数据库，按目标域名白名单定向过滤并解密，返回保留完整属性
//!    （`domain` / `path` / `httpOnly` / `secure` / `sameSite` / `expires`）的 Cookie。
//!
//! 安全红线：
//!
//! - 任何类型的 `Debug` 输出、错误消息与日志都不得包含 Cookie 明文；
//! - 第二步未显式调用时，第一步不得触碰任何加解密或钥匙串路径；
//! - 只有 Chrome 与 Edge 进入读取链路，其它浏览器一律不枚举。
//!
//! [`SystemBrowserReader`]: reader::SystemBrowserReader
//! [`SystemBrowserReader::list_profiles`]: reader::SystemBrowserReader::list_profiles
//! [`SystemBrowserReader::read_profile_cookies`]: reader::SystemBrowserReader::read_profile_cookies

pub mod cookie;
pub mod cookie_db;
pub mod decryptor;
pub mod default_browser;
pub mod domain_filter;
pub mod engine;
pub mod error;
pub mod key_source;
pub mod local_state;
pub mod profile;
pub mod reader;
pub mod roots;

pub use cookie::{BrowserCookie, CookieJar, CookieSameSite};
pub use cookie_db::{chromium_expiry_to_datetime, CookieDatabase, CookieReadOutcome};
pub use decryptor::{
    CookieDecryptFailure, CookieDecryptor, CookieDecryptorFactory, HostCookieDecryptorFactory,
    SafeStorageCipher, SafeStorageKey, V10CookieDecryptor,
};
pub use default_browser::{DefaultBrowserProbe, HostDefaultBrowserProbe, NoDefaultBrowserProbe};
pub use domain_filter::DomainMatcher;
pub use engine::BrowserEngine;
pub use error::BrowserReadError;
pub use key_source::{HostSafeStorageKeySource, SafeStorageKeySource};
pub use local_state::{LocalState, LocalStateProfile};
pub use profile::{BrowserCookieSnapshot, BrowserProfile, BrowserProfileTarget};
pub use reader::{ChromeEdgeSystemBrowserReader, SystemBrowserReader};
pub use roots::{browser_data_roots_for, host_browser_data_roots, BrowserDataRoot};

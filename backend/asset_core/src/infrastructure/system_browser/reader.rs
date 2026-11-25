use super::cookie_db::CookieDatabase;
use super::decryptor::{CookieDecryptorFactory, HostCookieDecryptorFactory};
use super::default_browser::{DefaultBrowserProbe, HostDefaultBrowserProbe};
use super::domain_filter::DomainMatcher;
use super::engine::BrowserEngine;
use super::error::BrowserReadError;
use super::local_state::LocalState;
use super::profile::{BrowserCookieSnapshot, BrowserProfile, BrowserProfileTarget};
use super::roots::{host_browser_data_roots, BrowserDataRoot};
use std::sync::Arc;

/// 本机 Chrome / Edge Profile 读取器的最外层接缝。
///
/// 两个方法在能力上严格分离，调用方必须遵守两步确认原则：
///
/// - [`SystemBrowserReader::list_profiles`] 是零弹窗的纯元数据枚举，可以随时调用；
/// - [`SystemBrowserReader::read_profile_cookies`] 会读取并解密 Cookie，只能在用户
///   选定具体 Profile 并明确点击导入后调用。
///
/// 实现方必须保证前者不触发任何钥匙串/DPAPI 访问。
pub trait SystemBrowserReader: Send + Sync {
    fn list_profiles(&self) -> Result<Vec<BrowserProfile>, BrowserReadError>;

    fn read_profile_cookies(
        &self,
        target: &BrowserProfileTarget,
        domains: &[String],
    ) -> Result<BrowserCookieSnapshot, BrowserReadError>;
}

/// 生产实现：只扫描 Chrome 与 Edge 的用户数据目录。
pub struct ChromeEdgeSystemBrowserReader {
    roots: Vec<BrowserDataRoot>,
    default_browser: Arc<dyn DefaultBrowserProbe>,
    decryptor_factory: Arc<dyn CookieDecryptorFactory>,
}

impl ChromeEdgeSystemBrowserReader {
    /// 按当前宿主机路径与真实平台密钥链路构造。
    pub fn host() -> Self {
        Self::for_roots(
            host_browser_data_roots(),
            Arc::new(HostDefaultBrowserProbe),
            Arc::new(HostCookieDecryptorFactory::new()),
        )
    }

    /// 注入式构造：测试可指向本地 fixture 目录并注入 Fake 解密器。
    pub fn for_roots(
        roots: Vec<BrowserDataRoot>,
        default_browser: Arc<dyn DefaultBrowserProbe>,
        decryptor_factory: Arc<dyn CookieDecryptorFactory>,
    ) -> Self {
        Self {
            roots,
            default_browser,
            decryptor_factory,
        }
    }

    fn root_for(&self, engine: BrowserEngine) -> Result<&BrowserDataRoot, BrowserReadError> {
        self.roots
            .iter()
            .find(|root| root.engine == engine && root.user_data_dir.is_dir())
            .ok_or(BrowserReadError::BrowserRootMissing { engine })
    }
}

impl SystemBrowserReader for ChromeEdgeSystemBrowserReader {
    fn list_profiles(&self) -> Result<Vec<BrowserProfile>, BrowserReadError> {
        let default_engine = self.default_browser.detect();
        let mut profiles = Vec::new();
        let mut first_error: Option<BrowserReadError> = None;
        let mut scanned_roots = 0usize;

        for root in self.roots.iter().filter(|root| root.user_data_dir.is_dir()) {
            scanned_roots += 1;
            // 第一步只取普通元数据：密钥材料与 Cookie 库都不会被触碰。
            let state = match LocalState::read_metadata(&root.local_state_path(), root.engine) {
                Ok(state) => state,
                Err(error) => {
                    // 单个浏览器元数据损坏不应拖垮另一个浏览器的盘点结果。
                    first_error.get_or_insert(error);
                    continue;
                }
            };
            for entry in &state.profiles {
                if !root.profile_dir(&entry.profile_id).is_dir() {
                    continue;
                }
                profiles.push(BrowserProfile {
                    engine: root.engine,
                    profile_id: entry.profile_id.clone(),
                    profile_name: entry.profile_name.clone(),
                    account_email: entry.account_email.clone(),
                    avatar_hint: entry.avatar_hint.clone(),
                    is_default_browser: default_engine == Some(root.engine),
                    is_last_used: state.last_used_profile.as_deref()
                        == Some(entry.profile_id.as_str()),
                });
            }
        }

        if profiles.is_empty() {
            if let Some(error) = first_error {
                return Err(error);
            }
            return Err(if scanned_roots == 0 {
                BrowserReadError::BrowserRootsMissing
            } else {
                BrowserReadError::NoBrowserProfilesFound
            });
        }
        Ok(profiles)
    }

    fn read_profile_cookies(
        &self,
        target: &BrowserProfileTarget,
        domains: &[String],
    ) -> Result<BrowserCookieSnapshot, BrowserReadError> {
        let matcher = DomainMatcher::new(domains)?;
        let root = self.root_for(target.engine())?;

        // 第二步：此时才装载解密所需的密钥材料。
        let state = LocalState::read_for_import(&root.local_state_path(), target.engine())?;
        if state.profile(target.profile_id()).is_none() {
            return Err(BrowserReadError::ProfileNotFound {
                engine: target.engine(),
                profile_id: target.profile_id().to_string(),
            });
        }

        let profile_dir = root.profile_dir(target.profile_id());
        if !profile_dir.is_dir() {
            return Err(BrowserReadError::ProfileNotFound {
                engine: target.engine(),
                profile_id: target.profile_id().to_string(),
            });
        }

        let database = CookieDatabase::locate(&profile_dir).ok_or_else(|| {
            BrowserReadError::CookieDatabaseMissing {
                engine: target.engine(),
                profile_id: target.profile_id().to_string(),
            }
        })?;

        // 密钥链路只在这里、且只在用户已选定 Profile 之后建立。
        let decryptor = self.decryptor_factory.create(target.engine(), &state)?;
        let outcome = database.read(&matcher, decryptor.as_ref())?;

        if outcome.cookies.is_empty() {
            return Err(if outcome.undecryptable > 0 {
                BrowserReadError::DecryptionFailed {
                    engine: target.engine(),
                    profile_id: target.profile_id().to_string(),
                }
            } else {
                BrowserReadError::NoMatchingCookies {
                    domain_count: matcher.targets().len(),
                }
            });
        }

        Ok(BrowserCookieSnapshot::new(
            target.engine(),
            target.profile_id(),
            outcome.cookies,
            outcome.undecryptable,
        ))
    }
}

#[cfg(test)]
#[path = "reader_tests.rs"]
mod tests;

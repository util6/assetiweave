use super::{ChromeEdgeSystemBrowserReader, SystemBrowserReader};
use crate::backend::infrastructure::host_paths::HostPlatform;
use crate::backend::infrastructure::system_browser::cookie::CookieSameSite;
use crate::backend::infrastructure::system_browser::decryptor::{
    CookieDecryptFailure, CookieDecryptor, CookieDecryptorFactory,
};
use crate::backend::infrastructure::system_browser::default_browser::DefaultBrowserProbe;
use crate::backend::infrastructure::system_browser::engine::BrowserEngine;
use crate::backend::infrastructure::system_browser::error::BrowserReadError;
use crate::backend::infrastructure::system_browser::local_state::LocalState;
use crate::backend::infrastructure::system_browser::profile::BrowserProfileTarget;
use crate::backend::infrastructure::system_browser::roots::browser_data_roots_for;
use rusqlite::{params, Connection};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

const VENDOR_DIRS: [&str; 2] = ["Google/Chrome", "Microsoft Edge"];

struct FakeProbe(Option<BrowserEngine>);

impl DefaultBrowserProbe for FakeProbe {
    fn detect(&self) -> Option<BrowserEngine> {
        self.0
    }
}

/// 第一步绝不能触碰解密：一旦被调用就 panic。
struct PanicFactory;

impl CookieDecryptorFactory for PanicFactory {
    fn create(
        &self,
        _engine: BrowserEngine,
        _local_state: &LocalState,
    ) -> Result<Box<dyn CookieDecryptor>, BrowserReadError> {
        panic!("profile listing must not build a cookie decryptor");
    }
}

struct StubDecryptor;

impl CookieDecryptor for StubDecryptor {
    fn decrypt(&self, encrypted_value: &[u8]) -> Result<String, CookieDecryptFailure> {
        if encrypted_value == b"chrome-secret" {
            Ok("session-value".to_string())
        } else {
            Err(CookieDecryptFailure::DecryptFailed)
        }
    }
}

struct CountingFactory {
    calls: Arc<AtomicUsize>,
}

impl CookieDecryptorFactory for CountingFactory {
    fn create(
        &self,
        _engine: BrowserEngine,
        _local_state: &LocalState,
    ) -> Result<Box<dyn CookieDecryptor>, BrowserReadError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        Ok(Box::new(StubDecryptor))
    }
}

struct DeniedFactory;

impl CookieDecryptorFactory for DeniedFactory {
    fn create(
        &self,
        _engine: BrowserEngine,
        _local_state: &LocalState,
    ) -> Result<Box<dyn CookieDecryptor>, BrowserReadError> {
        Err(BrowserReadError::PermissionDenied)
    }
}

/// 一行 Chromium Cookie 记录；避免在测试里散落超长元组类型。
struct CookieRow<'a> {
    host_key: &'a str,
    name: &'a str,
    encrypted_value: &'a [u8],
    secure: bool,
    http_only: bool,
    same_site: i64,
}

fn row<'a>(
    host_key: &'a str,
    name: &'a str,
    encrypted_value: &'a [u8],
    secure: bool,
    http_only: bool,
    same_site: i64,
) -> CookieRow<'a> {
    CookieRow {
        host_key,
        name,
        encrypted_value,
        secure,
        http_only,
        same_site,
    }
}

struct Fixture {
    home: PathBuf,
}

impl Fixture {
    fn new(label: &str) -> Self {
        let home = std::env::temp_dir().join(format!(
            "assetiweave-browser-reader-{label}-{}",
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(&home).expect("create fixture home");
        Self { home }
    }

    fn user_data_dir(&self, engine: BrowserEngine) -> PathBuf {
        let vendor = match engine {
            BrowserEngine::Chrome => VENDOR_DIRS[0],
            BrowserEngine::Edge => VENDOR_DIRS[1],
        };
        self.home.join("Library/Application Support").join(vendor)
    }

    fn write_local_state(&self, engine: BrowserEngine, payload: &str) {
        let dir = self.user_data_dir(engine);
        std::fs::create_dir_all(&dir).expect("create user data dir");
        std::fs::write(dir.join("Local State"), payload).expect("write local state");
    }

    fn create_profile_dir(&self, engine: BrowserEngine, profile_id: &str) -> PathBuf {
        let dir = self.user_data_dir(engine).join(profile_id);
        std::fs::create_dir_all(dir.join("Network")).expect("create profile dir");
        dir
    }

    fn read_cookies(&self, engine: BrowserEngine, profile_id: &str, rows: &[CookieRow<'_>]) {
        let dir = self.user_data_dir(engine).join(profile_id).join("Network");
        std::fs::create_dir_all(&dir).expect("create network dir");
        let connection = Connection::open(dir.join("Cookies")).expect("open cookie db");
        connection
            .execute_batch(
                "CREATE TABLE cookies (
                    host_key TEXT NOT NULL,
                    name TEXT NOT NULL,
                    value TEXT NOT NULL DEFAULT '',
                    encrypted_value BLOB NOT NULL DEFAULT X'',
                    path TEXT NOT NULL DEFAULT '/',
                    expires_utc INTEGER NOT NULL DEFAULT 0,
                    is_secure INTEGER NOT NULL DEFAULT 0,
                    is_httponly INTEGER NOT NULL DEFAULT 0,
                    samesite INTEGER NOT NULL DEFAULT -1,
                    has_expires INTEGER NOT NULL DEFAULT 0
                );",
            )
            .expect("create cookies table");
        for row in rows {
            connection
                .execute(
                    "INSERT INTO cookies (host_key, name, encrypted_value, is_secure, is_httponly,
                     samesite) VALUES (?,?,?,?,?,?)",
                    params![
                        row.host_key,
                        row.name,
                        row.encrypted_value,
                        row.secure as i64,
                        row.http_only as i64,
                        row.same_site
                    ],
                )
                .expect("insert cookie");
        }
    }

    fn reader(
        &self,
        probe: Option<BrowserEngine>,
        factory: Arc<dyn CookieDecryptorFactory>,
    ) -> ChromeEdgeSystemBrowserReader {
        let roots = browser_data_roots_for(HostPlatform::Macos, &self.home, None);
        ChromeEdgeSystemBrowserReader::for_roots(roots, Arc::new(FakeProbe(probe)), factory)
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.home).ok();
    }
}

fn local_state(profiles: &[(&str, &str, Option<&str>)], last_used: Option<&str>) -> String {
    let mut info_cache = serde_json::Map::new();
    for (profile_id, name, email) in profiles {
        let mut entry = serde_json::Map::new();
        entry.insert("name".to_string(), serde_json::json!(name));
        if let Some(email) = email {
            entry.insert(
                "account_info".to_string(),
                serde_json::json!([{ "email": email }]),
            );
        }
        info_cache.insert(profile_id.to_string(), serde_json::Value::Object(entry));
    }
    let mut profile = serde_json::Map::new();
    profile.insert(
        "info_cache".to_string(),
        serde_json::Value::Object(info_cache),
    );
    if let Some(last_used) = last_used {
        profile.insert("last_used".to_string(), serde_json::json!(last_used));
    }
    serde_json::json!({ "profile": profile }).to_string()
}

fn target(engine: BrowserEngine, profile_id: &str) -> BrowserProfileTarget {
    BrowserProfileTarget::new(engine, profile_id).expect("target")
}

#[test]
fn list_profiles_reports_both_browsers_with_flags_and_never_builds_a_decryptor() {
    let fixture = Fixture::new("list");
    fixture.write_local_state(
        BrowserEngine::Chrome,
        &local_state(
            &[
                ("Default", "Personal", Some("personal@example.com")),
                ("Profile 1", "Work", Some("work@example.com")),
            ],
            Some("Profile 1"),
        ),
    );
    fixture.write_local_state(
        BrowserEngine::Edge,
        &local_state(&[("Profile 1", "Edge Work", None)], Some("Profile 1")),
    );
    fixture.create_profile_dir(BrowserEngine::Chrome, "Default");
    fixture.create_profile_dir(BrowserEngine::Chrome, "Profile 1");
    fixture.create_profile_dir(BrowserEngine::Edge, "Profile 1");

    let reader = fixture.reader(Some(BrowserEngine::Chrome), Arc::new(PanicFactory));
    let profiles = reader.list_profiles().expect("profiles");

    assert_eq!(profiles.len(), 3);

    let personal = profiles
        .iter()
        .find(|profile| profile.profile_id == "Default")
        .expect("personal");
    assert_eq!(personal.profile_name, "Personal");
    assert_eq!(
        personal.account_email.as_deref(),
        Some("personal@example.com")
    );
    assert!(personal.is_default_browser);
    assert!(!personal.is_last_used);

    let work = profiles
        .iter()
        .find(|profile| profile.profile_name == "Work")
        .expect("work");
    assert!(work.is_last_used);
    assert!(work.is_default_browser);

    let edge = profiles
        .iter()
        .find(|profile| profile.engine == BrowserEngine::Edge)
        .expect("edge");
    assert!(!edge.is_default_browser);
    assert_eq!(edge.account_email, None);
}

#[test]
fn list_profiles_skips_entries_without_a_directory() {
    let fixture = Fixture::new("missing-dir");
    fixture.write_local_state(
        BrowserEngine::Chrome,
        &local_state(
            &[("Default", "Personal", None), ("Profile 9", "Ghost", None)],
            None,
        ),
    );
    fixture.create_profile_dir(BrowserEngine::Chrome, "Default");

    let reader = fixture.reader(None, Arc::new(PanicFactory));
    let profiles = reader.list_profiles().expect("profiles");

    assert_eq!(profiles.len(), 1);
    assert_eq!(profiles[0].profile_id, "Default");
}

#[test]
fn list_profiles_tolerates_a_corrupt_browser_but_reports_when_nothing_is_left() {
    let fixture = Fixture::new("corrupt");
    fixture.write_local_state(
        BrowserEngine::Chrome,
        &local_state(&[("Default", "Personal", None)], None),
    );
    fixture.create_profile_dir(BrowserEngine::Chrome, "Default");
    fixture.write_local_state(BrowserEngine::Edge, "{not json");
    fixture.create_profile_dir(BrowserEngine::Edge, "Default");

    let reader = fixture.reader(None, Arc::new(PanicFactory));
    let profiles = reader.list_profiles().expect("profiles");
    assert_eq!(profiles.len(), 1);
    assert_eq!(profiles[0].engine, BrowserEngine::Chrome);

    let empty = Fixture::new("corrupt-only");
    empty.write_local_state(BrowserEngine::Edge, "{not json");
    empty.create_profile_dir(BrowserEngine::Edge, "Default");
    let reader = empty.reader(None, Arc::new(PanicFactory));
    let error = reader.list_profiles().expect_err("error");
    assert_eq!(error.code(), "local_state_invalid");
}

#[test]
fn list_profiles_reports_metadata_without_any_profile() {
    let fixture = Fixture::new("no-profiles");
    fixture.write_local_state(BrowserEngine::Chrome, &local_state(&[], None));

    let reader = fixture.reader(None, Arc::new(PanicFactory));
    let error = reader.list_profiles().expect_err("error");

    assert_eq!(error.code(), "no_browser_profiles_found");
}

#[test]
fn list_profiles_reports_missing_browser_roots() {
    let fixture = Fixture::new("no-browsers");
    let reader = fixture.reader(None, Arc::new(PanicFactory));
    let error = reader.list_profiles().expect_err("error");

    assert_eq!(error.code(), "browser_roots_missing");
}

#[test]
fn read_profile_cookies_filters_domains_and_preserves_attributes() {
    let fixture = Fixture::new("read");
    fixture.write_local_state(
        BrowserEngine::Chrome,
        &local_state(&[("Default", "Personal", None)], None),
    );
    fixture.create_profile_dir(BrowserEngine::Chrome, "Default");
    fixture.read_cookies(
        BrowserEngine::Chrome,
        "Default",
        &[
            row(".chatgpt.com", "session", b"chrome-secret", true, true, 2),
            row(
                "evil.example",
                "session",
                b"chrome-secret",
                false,
                false,
                -1,
            ),
            row(".google.com", "SID", b"chrome-secret", true, true, 1),
        ],
    );

    let calls = Arc::new(AtomicUsize::new(0));
    let reader = fixture.reader(
        None,
        Arc::new(CountingFactory {
            calls: Arc::clone(&calls),
        }),
    );
    let snapshot = reader
        .read_profile_cookies(
            &target(BrowserEngine::Chrome, "Default"),
            &["chatgpt.com".into()],
        )
        .expect("snapshot");

    assert_eq!(calls.load(Ordering::SeqCst), 1);
    assert_eq!(snapshot.cookies.len(), 1);
    assert_eq!(snapshot.undecryptable, 0);

    let cookie = snapshot.cookies.get("session").expect("cookie");
    assert_eq!(cookie.value(), "session-value");
    assert_eq!(cookie.domain(), "chatgpt.com");
    assert!(cookie.secure());
    assert!(cookie.http_only());
    assert_eq!(cookie.same_site(), CookieSameSite::Strict);

    let rendered = format!("{snapshot:?}");
    assert!(!rendered.contains("session-value"));
}

#[test]
fn read_profile_cookies_reports_no_site_cookies_for_unmatched_domains() {
    let fixture = Fixture::new("no-match");
    fixture.write_local_state(
        BrowserEngine::Chrome,
        &local_state(&[("Default", "Personal", None)], None),
    );
    fixture.create_profile_dir(BrowserEngine::Chrome, "Default");
    fixture.read_cookies(
        BrowserEngine::Chrome,
        "Default",
        &[row(
            ".chatgpt.com",
            "session",
            b"chrome-secret",
            true,
            true,
            -1,
        )],
    );

    let reader = fixture.reader(
        None,
        Arc::new(CountingFactory {
            calls: Arc::new(AtomicUsize::new(0)),
        }),
    );
    let error = reader
        .read_profile_cookies(
            &target(BrowserEngine::Chrome, "Default"),
            &["qwen.ai".into()],
        )
        .expect_err("error");

    assert_eq!(error.code(), "no_site_cookies_found");
    assert!(error.recovery_hint().is_some());
}

#[test]
fn read_profile_cookies_reports_unknown_profile() {
    let fixture = Fixture::new("unknown-profile");
    fixture.write_local_state(
        BrowserEngine::Chrome,
        &local_state(&[("Default", "Personal", None)], None),
    );
    fixture.create_profile_dir(BrowserEngine::Chrome, "Default");

    let reader = fixture.reader(None, Arc::new(NoDefaultFactory));
    let error = reader
        .read_profile_cookies(
            &target(BrowserEngine::Chrome, "Profile 7"),
            &["chatgpt.com".into()],
        )
        .expect_err("error");

    assert_eq!(error.code(), "profile_not_found");
}

struct NoDefaultFactory;

impl CookieDecryptorFactory for NoDefaultFactory {
    fn create(
        &self,
        _engine: BrowserEngine,
        _local_state: &LocalState,
    ) -> Result<Box<dyn CookieDecryptor>, BrowserReadError> {
        Ok(Box::new(StubDecryptor))
    }
}

#[test]
fn read_profile_cookies_maps_keychain_denial_to_a_recoverable_error() {
    let fixture = Fixture::new("denied");
    fixture.write_local_state(
        BrowserEngine::Chrome,
        &local_state(&[("Default", "Personal", None)], None),
    );
    fixture.create_profile_dir(BrowserEngine::Chrome, "Default");
    fixture.read_cookies(
        BrowserEngine::Chrome,
        "Default",
        &[row(
            ".chatgpt.com",
            "session",
            b"chrome-secret",
            true,
            true,
            -1,
        )],
    );

    let reader = fixture.reader(None, Arc::new(DeniedFactory));
    let error = reader
        .read_profile_cookies(
            &target(BrowserEngine::Chrome, "Default"),
            &["chatgpt.com".into()],
        )
        .expect_err("error");

    assert_eq!(error.code(), "browser_permission_denied");
    assert!(error.retryable());
}

#[test]
fn read_profile_cookies_reports_missing_cookie_database() {
    let fixture = Fixture::new("no-db");
    fixture.write_local_state(
        BrowserEngine::Chrome,
        &local_state(&[("Default", "Personal", None)], None),
    );
    fixture.create_profile_dir(BrowserEngine::Chrome, "Default");
    std::fs::remove_dir_all(
        fixture
            .user_data_dir(BrowserEngine::Chrome)
            .join("Default/Network"),
    )
    .expect("remove network dir");

    let reader = fixture.reader(None, Arc::new(NoDefaultFactory));
    let error = reader
        .read_profile_cookies(
            &target(BrowserEngine::Chrome, "Default"),
            &["chatgpt.com".into()],
        )
        .expect_err("error");

    assert_eq!(error.code(), "cookie_database_missing");
}

#[test]
fn read_profile_cookies_validates_target_domains() {
    let fixture = Fixture::new("bad-domain");
    fixture.write_local_state(
        BrowserEngine::Chrome,
        &local_state(&[("Default", "Personal", None)], None),
    );
    fixture.create_profile_dir(BrowserEngine::Chrome, "Default");

    let reader = fixture.reader(None, Arc::new(NoDefaultFactory));
    let empty = reader
        .read_profile_cookies(&target(BrowserEngine::Chrome, "Default"), &[])
        .expect_err("error");
    assert_eq!(empty.code(), "no_target_domains");

    let invalid = reader
        .read_profile_cookies(&target(BrowserEngine::Chrome, "Default"), &["a/b".into()])
        .expect_err("error");
    assert_eq!(invalid.code(), "invalid_target_domain");
}

#[test]
fn read_profile_cookies_reports_total_decryption_failure() {
    let fixture = Fixture::new("decrypt-failed");
    fixture.write_local_state(
        BrowserEngine::Chrome,
        &local_state(&[("Default", "Personal", None)], None),
    );
    fixture.create_profile_dir(BrowserEngine::Chrome, "Default");
    fixture.read_cookies(
        BrowserEngine::Chrome,
        "Default",
        &[row(
            ".chatgpt.com",
            "session",
            b"unknown-ciphertext",
            true,
            true,
            -1,
        )],
    );

    let reader = fixture.reader(None, Arc::new(NoDefaultFactory));
    let error = reader
        .read_profile_cookies(
            &target(BrowserEngine::Chrome, "Default"),
            &["chatgpt.com".into()],
        )
        .expect_err("error");

    assert_eq!(error.code(), "cookie_decryption_failed");
}

#[test]
fn read_profile_cookies_reports_unavailable_browser_engine() {
    let fixture = Fixture::new("no-edge");
    fixture.write_local_state(
        BrowserEngine::Chrome,
        &local_state(&[("Default", "Personal", None)], None),
    );
    fixture.create_profile_dir(BrowserEngine::Chrome, "Default");

    let reader = fixture.reader(None, Arc::new(NoDefaultFactory));
    let error = reader
        .read_profile_cookies(
            &target(BrowserEngine::Edge, "Default"),
            &["chatgpt.com".into()],
        )
        .expect_err("error");

    assert_eq!(error.code(), "browser_root_missing");
}

use super::{chromium_expiry_to_datetime, CookieDatabase, CHROMIUM_EPOCH_OFFSET_SECONDS};
use crate::backend::infrastructure::system_browser::cookie::CookieSameSite;
use crate::backend::infrastructure::system_browser::decryptor::{
    CookieDecryptFailure, CookieDecryptor,
};
use crate::backend::infrastructure::system_browser::domain_filter::DomainMatcher;
use chrono::{TimeZone, Utc};
use rusqlite::{params, Connection};
use std::path::{Path, PathBuf};

/// 只认特定密文的假解密器：验证读取器把"解密结果"当成 Cookie 值。
struct FakeDecryptor;

impl CookieDecryptor for FakeDecryptor {
    fn decrypt(&self, encrypted_value: &[u8]) -> Result<String, CookieDecryptFailure> {
        if encrypted_value == b"encrypted-ok" {
            return Ok("decrypted-value".to_string());
        }
        Err(CookieDecryptFailure::DecryptFailed)
    }
}

struct Fixture {
    dir: PathBuf,
}

impl Fixture {
    fn new(label: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "assetiweave-cookie-db-{label}-{}",
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(&dir).expect("create fixture dir");
        Self { dir }
    }

    fn network_cookie_path(&self) -> PathBuf {
        self.dir.join("Profile/Network/Cookies")
    }

    fn legacy_cookie_path(&self) -> PathBuf {
        self.dir.join("Profile/Cookies")
    }

    fn create_database(&self, path: &Path) -> Connection {
        std::fs::create_dir_all(path.parent().expect("parent")).expect("create parent");
        let connection = Connection::open(path).expect("open sqlite");
        connection
            .execute_batch(
                "CREATE TABLE cookies (
                    creation_utc INTEGER NOT NULL DEFAULT 0,
                    host_key TEXT NOT NULL,
                    top_frame_site_key TEXT NOT NULL DEFAULT '',
                    name TEXT NOT NULL,
                    value TEXT NOT NULL DEFAULT '',
                    encrypted_value BLOB NOT NULL DEFAULT X'',
                    path TEXT NOT NULL DEFAULT '/',
                    expires_utc INTEGER NOT NULL DEFAULT 0,
                    is_secure INTEGER NOT NULL DEFAULT 0,
                    is_httponly INTEGER NOT NULL DEFAULT 0,
                    last_access_utc INTEGER NOT NULL DEFAULT 0,
                    has_expires INTEGER NOT NULL DEFAULT 1,
                    is_persistent INTEGER NOT NULL DEFAULT 1,
                    priority INTEGER NOT NULL DEFAULT 1,
                    samesite INTEGER NOT NULL DEFAULT -1,
                    source_scheme INTEGER NOT NULL DEFAULT 0,
                    source_port INTEGER NOT NULL DEFAULT -1,
                    last_update_utc INTEGER NOT NULL DEFAULT 0
                );",
            )
            .expect("create cookies table");
        connection
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.dir).ok();
    }
}

#[allow(clippy::too_many_arguments)]
fn insert_cookie(
    connection: &Connection,
    host_key: &str,
    name: &str,
    value: &str,
    encrypted_value: &[u8],
    path: &str,
    secure: bool,
    http_only: bool,
    same_site: i64,
    expires_utc: i64,
    has_expires: bool,
) {
    connection
        .execute(
            "INSERT INTO cookies (host_key, name, value, encrypted_value, path, expires_utc,
             is_secure, is_httponly, samesite, has_expires) VALUES (?,?,?,?,?,?,?,?,?,?)",
            params![
                host_key,
                name,
                value,
                encrypted_value,
                path,
                expires_utc,
                secure as i64,
                http_only as i64,
                same_site,
                has_expires as i64
            ],
        )
        .expect("insert cookie");
}

fn matcher(domains: &[&str]) -> DomainMatcher {
    let owned: Vec<String> = domains.iter().map(|domain| domain.to_string()).collect();
    DomainMatcher::new(&owned).expect("matcher")
}

fn expiry_micros(unix_seconds: i64) -> i64 {
    (unix_seconds + CHROMIUM_EPOCH_OFFSET_SECONDS) * 1_000_000
}

#[test]
fn locate_prefers_the_network_subdirectory_and_falls_back_to_the_legacy_path() {
    let fixture = Fixture::new("locate");
    let profile_dir = fixture.dir.join("Profile");
    assert!(CookieDatabase::locate(&profile_dir).is_none());

    std::fs::create_dir_all(&profile_dir).expect("profile dir");
    std::fs::write(fixture.legacy_cookie_path(), b"legacy").expect("legacy db");
    assert_eq!(
        CookieDatabase::locate(&profile_dir).map(|database| database.path().to_path_buf()),
        Some(fixture.legacy_cookie_path())
    );

    let connection = fixture.create_database(&fixture.network_cookie_path());
    drop(connection);
    assert_eq!(
        CookieDatabase::locate(&profile_dir).map(|database| database.path().to_path_buf()),
        Some(fixture.network_cookie_path())
    );
}

#[test]
fn read_filters_by_target_domain_and_preserves_every_attribute() {
    let fixture = Fixture::new("attributes");
    let connection = fixture.create_database(&fixture.network_cookie_path());
    let expires = expiry_micros(1_800_000_000);

    insert_cookie(
        &connection,
        ".chatgpt.com",
        "session",
        "",
        b"encrypted-ok",
        "/backend",
        true,
        true,
        2,
        expires,
        true,
    );
    insert_cookie(
        &connection,
        "evil.example",
        "session",
        "unrelated",
        b"",
        "/",
        false,
        false,
        -1,
        0,
        false,
    );
    drop(connection);

    let database = CookieDatabase::locate(&fixture.dir.join("Profile")).expect("database");
    let outcome = database
        .read(&matcher(&["chatgpt.com"]), &FakeDecryptor)
        .expect("read");

    assert_eq!(outcome.matched_rows, 1);
    assert_eq!(outcome.cookies.len(), 1);

    let cookie = outcome.cookies.get("session").expect("cookie");
    assert_eq!(cookie.value(), "decrypted-value");
    assert_eq!(cookie.domain(), "chatgpt.com");
    assert_eq!(cookie.path(), "/backend");
    assert!(cookie.secure());
    assert!(cookie.http_only());
    assert_eq!(cookie.same_site(), CookieSameSite::Strict);
    assert!(!cookie.host_only());
    assert_eq!(
        cookie.expires_at(),
        Utc.timestamp_opt(1_800_000_000, 0).single()
    );
}

#[test]
fn parent_domain_cookies_are_read_for_a_deeper_target() {
    let fixture = Fixture::new("parent-domain");
    let connection = fixture.create_database(&fixture.network_cookie_path());

    insert_cookie(
        &connection,
        ".google.com",
        "SID",
        "plain-value",
        b"",
        "/",
        true,
        true,
        -1,
        0,
        false,
    );
    insert_cookie(
        &connection,
        "mail.google.com",
        "MAIL",
        "sibling-value",
        b"",
        "/",
        false,
        false,
        -1,
        0,
        false,
    );
    drop(connection);

    let database = CookieDatabase::locate(&fixture.dir.join("Profile")).expect("database");
    let outcome = database
        .read(&matcher(&["gemini.google.com"]), &FakeDecryptor)
        .expect("read");

    assert_eq!(outcome.cookies.len(), 1);
    assert!(outcome.cookies.contains("SID"));
    assert!(!outcome.cookies.contains("MAIL"));
}

#[test]
fn plaintext_value_column_wins_over_encrypted_payload() {
    let fixture = Fixture::new("plaintext");
    let connection = fixture.create_database(&fixture.network_cookie_path());

    insert_cookie(
        &connection,
        "chatgpt.com",
        "legacy",
        "plain-value",
        b"encrypted-ok",
        "/",
        false,
        false,
        -1,
        0,
        false,
    );
    drop(connection);

    let database = CookieDatabase::locate(&fixture.dir.join("Profile")).expect("database");
    let outcome = database
        .read(&matcher(&["chatgpt.com"]), &FakeDecryptor)
        .expect("read");

    assert_eq!(
        outcome.cookies.get("legacy").map(|cookie| cookie.value()),
        Some("plain-value")
    );
    assert_eq!(outcome.undecryptable, 0);
}

#[test]
fn undecryptable_rows_are_counted_and_skipped() {
    let fixture = Fixture::new("undecryptable");
    let connection = fixture.create_database(&fixture.network_cookie_path());

    insert_cookie(
        &connection,
        "chatgpt.com",
        "good",
        "good-value",
        b"",
        "/",
        false,
        false,
        -1,
        0,
        false,
    );
    insert_cookie(
        &connection,
        "chatgpt.com",
        "broken",
        "",
        b"v10garbage",
        "/",
        false,
        false,
        -1,
        0,
        false,
    );
    drop(connection);

    let database = CookieDatabase::locate(&fixture.dir.join("Profile")).expect("database");
    let outcome = database
        .read(&matcher(&["chatgpt.com"]), &FakeDecryptor)
        .expect("read");

    assert_eq!(outcome.matched_rows, 2);
    assert_eq!(outcome.cookies.len(), 1);
    assert_eq!(outcome.undecryptable, 1);
    assert!(outcome.cookies.contains("good"));
}

#[test]
fn empty_rows_are_skipped_without_failing_the_read() {
    let fixture = Fixture::new("empty-rows");
    let connection = fixture.create_database(&fixture.network_cookie_path());

    insert_cookie(
        &connection,
        "chatgpt.com",
        "",
        "value-without-name",
        b"",
        "/",
        false,
        false,
        -1,
        0,
        false,
    );
    insert_cookie(
        &connection,
        "chatgpt.com",
        "blank",
        "",
        b"",
        "/",
        false,
        false,
        -1,
        0,
        false,
    );
    drop(connection);

    let database = CookieDatabase::locate(&fixture.dir.join("Profile")).expect("database");
    let outcome = database
        .read(&matcher(&["chatgpt.com"]), &FakeDecryptor)
        .expect("read");

    assert!(outcome.cookies.is_empty());
    assert_eq!(outcome.skipped, 2);
}

#[test]
fn session_cookies_report_no_expiry() {
    let fixture = Fixture::new("session");
    let connection = fixture.create_database(&fixture.network_cookie_path());

    insert_cookie(
        &connection,
        "chatgpt.com",
        "session",
        "v",
        b"",
        "/",
        false,
        false,
        -1,
        expiry_micros(1_800_000_000),
        false,
    );
    drop(connection);

    let database = CookieDatabase::locate(&fixture.dir.join("Profile")).expect("database");
    let outcome = database
        .read(&matcher(&["chatgpt.com"]), &FakeDecryptor)
        .expect("read");

    let cookie = outcome.cookies.get("session").expect("cookie");
    assert!(cookie.is_session());
    assert!(cookie.expires_at().is_none());
}

#[test]
fn corrupt_database_maps_to_a_structured_storage_error() {
    let fixture = Fixture::new("corrupt");
    let path = fixture.network_cookie_path();
    std::fs::create_dir_all(path.parent().expect("parent")).expect("parent");
    std::fs::write(&path, b"this is not a sqlite database").expect("write");

    let database = CookieDatabase::locate(&fixture.dir.join("Profile")).expect("database");
    let error = database
        .read(&matcher(&["chatgpt.com"]), &FakeDecryptor)
        .expect_err("error");

    assert!(
        matches!(
            error.code(),
            "cookie_database_unreadable" | "browser_permission_denied"
        ),
        "code: {}",
        error.code()
    );
}

#[test]
fn chromium_timestamps_convert_to_utc_and_reject_unset_values() {
    assert_eq!(chromium_expiry_to_datetime(0), None);
    assert_eq!(chromium_expiry_to_datetime(-1), None);
    assert_eq!(
        chromium_expiry_to_datetime(expiry_micros(1_700_000_000)),
        Utc.timestamp_opt(1_700_000_000, 0).single()
    );
}

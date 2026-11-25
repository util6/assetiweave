use super::cookie::{BrowserCookie, CookieJar, CookieSameSite};
use super::decryptor::CookieDecryptor;
use super::domain_filter::DomainMatcher;
use super::error::BrowserReadError;
use chrono::{DateTime, TimeZone, Utc};
use rusqlite::{Connection, ErrorCode, OpenFlags, Row};
use std::path::{Path, PathBuf};

/// Chromium 的时间戳以 1601-01-01 UTC 起算的微秒数存储。
pub const CHROMIUM_EPOCH_OFFSET_SECONDS: i64 = 11_644_473_600;

/// 定向读取结果。含敏感数据，但 `CookieJar` 的 `Debug` 已脱敏。
#[derive(Debug, Clone)]
pub struct CookieReadOutcome {
    pub cookies: CookieJar,
    /// 命中域名白名单的数据行数（含解密失败的）。
    pub matched_rows: usize,
    /// 因解密失败被跳过的条数。
    pub undecryptable: usize,
    /// 因记录本身不可用（空名、非法路径等）被跳过的条数。
    pub skipped: usize,
}

/// 单个 Profile 的 Chromium Cookie 数据库。
///
/// 只读打开、只按域名白名单取行：既不改写浏览器数据，也不会把整库 Cookie 拉进内存。
pub struct CookieDatabase {
    path: PathBuf,
}

impl CookieDatabase {
    /// Chromium 新版把数据库放在 `Network/Cookies`，旧版放在 Profile 根目录。
    pub fn locate(profile_dir: &Path) -> Option<Self> {
        ["Network/Cookies", "Cookies"]
            .iter()
            .map(|relative| profile_dir.join(relative))
            .find(|candidate| candidate.is_file())
            .map(|path| Self { path })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn read(
        &self,
        matcher: &DomainMatcher,
        decryptor: &dyn CookieDecryptor,
    ) -> Result<CookieReadOutcome, BrowserReadError> {
        let connection = open_read_only(&self.path)?;
        read_rows(&connection, matcher, decryptor)
    }
}

fn open_read_only(path: &Path) -> Result<Connection, BrowserReadError> {
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    Connection::open_with_flags(path, flags).map_err(map_database_error)
}

fn read_rows(
    connection: &Connection,
    matcher: &DomainMatcher,
    decryptor: &dyn CookieDecryptor,
) -> Result<CookieReadOutcome, BrowserReadError> {
    let patterns = matcher.sql_host_patterns();
    let placeholders = vec!["?"; patterns.len()].join(", ");
    let sql = format!(
        "SELECT host_key, name, path, expires_utc, is_secure, is_httponly, samesite, has_expires, \
         value, encrypted_value FROM cookies WHERE lower(host_key) IN ({placeholders}) \
         ORDER BY host_key, path, name"
    );

    let mut statement = connection.prepare(&sql).map_err(map_database_error)?;
    let mut rows = statement
        .query(rusqlite::params_from_iter(patterns.iter()))
        .map_err(map_database_error)?;

    let mut collected: Vec<BrowserCookie> = Vec::new();
    let mut matched_rows = 0usize;
    let mut undecryptable = 0usize;
    let mut skipped = 0usize;

    while let Some(row) = rows.next().map_err(map_database_error)? {
        // 单行脏数据（NULL 主机/名称）只跳过该行，不能连带整库读取失败。
        let Some(host_key) = row.get::<_, Option<String>>(0).map_err(map_row_error)? else {
            skipped += 1;
            continue;
        };
        if !matcher.matches_cookie(&host_key, !host_key.starts_with('.')) {
            continue;
        }
        matched_rows += 1;

        let Some(name) = row.get::<_, Option<String>>(1).map_err(map_row_error)? else {
            skipped += 1;
            continue;
        };
        if name.is_empty() {
            skipped += 1;
            continue;
        }

        let some_value = match resolve_cookie_value(row, decryptor) {
            Ok(Some(value)) => value,
            Ok(None) => {
                skipped += 1;
                continue;
            }
            Err(()) => {
                undecryptable += 1;
                continue;
            }
        };

        let path: String = row
            .get::<_, Option<String>>(2)
            .map_err(map_row_error)?
            .unwrap_or_else(|| "/".to_string());
        // 第三方导出库可能把布尔列写成 NULL，按 false 处理而不是整库报错。
        let is_secure = row
            .get::<_, Option<i64>>(4)
            .map_err(map_row_error)?
            .unwrap_or(0);
        let is_httponly = row
            .get::<_, Option<i64>>(5)
            .map_err(map_row_error)?
            .unwrap_or(0);
        let same_site: Option<i64> = row.get(6).map_err(map_row_error)?;
        let has_expires: Option<i64> = row.get(7).map_err(map_row_error)?;
        let expires_utc: Option<i64> = row.get(3).map_err(map_row_error)?;

        let expiry = match has_expires {
            Some(0) | None => None,
            _ => expires_utc.and_then(chromium_expiry_to_datetime),
        };

        let cookie = BrowserCookie::new(name, some_value, host_key.clone(), path).map(|cookie| {
            cookie
                .with_host_only(!host_key.starts_with('.'))
                .with_security(
                    is_httponly != 0,
                    is_secure != 0,
                    CookieSameSite::from_chromium(same_site.unwrap_or(-1)),
                )
                .with_expiry(expiry)
                .enforce_prefix_constraints()
        });

        match cookie {
            Ok(cookie) => collected.push(cookie),
            Err(_) => skipped += 1,
        }
    }

    Ok(CookieReadOutcome {
        cookies: CookieJar::new(collected),
        matched_rows,
        undecryptable,
        skipped,
    })
}

/// `Ok(Some(value))` 可用值；`Ok(None)` 空值；`Err(())` 解密失败。
fn resolve_cookie_value(
    row: &Row<'_>,
    decryptor: &dyn CookieDecryptor,
) -> Result<Option<String>, ()> {
    let plain: Option<String> = row.get(8).map_err(|_| ())?;
    if let Some(value) = plain.as_deref().filter(|value| !value.is_empty()) {
        return Ok(Some(value.to_string()));
    }

    let encrypted: Option<Vec<u8>> = row.get(9).map_err(|_| ())?;
    let Some(encrypted) = encrypted.as_deref().filter(|bytes| !bytes.is_empty()) else {
        return Ok(None);
    };

    match decryptor.decrypt(encrypted) {
        Ok(value) => Ok(Some(value)),
        Err(_) => Err(()),
    }
}

/// Chromium 微秒时间戳 → UTC 时间；越界或未设置时返回 `None`。
pub fn chromium_expiry_to_datetime(microseconds: i64) -> Option<DateTime<Utc>> {
    if microseconds <= 0 {
        return None;
    }
    let seconds = microseconds / 1_000_000 - CHROMIUM_EPOCH_OFFSET_SECONDS;
    Utc.timestamp_opt(seconds, 0).single()
}

fn map_row_error(_error: rusqlite::Error) -> BrowserReadError {
    BrowserReadError::CookieDatabaseUnreadable {
        reason: "unexpected column layout in the cookie database".to_string(),
    }
}

fn map_database_error(error: rusqlite::Error) -> BrowserReadError {
    match error.sqlite_error_code() {
        Some(ErrorCode::DatabaseBusy) | Some(ErrorCode::DatabaseLocked) => {
            BrowserReadError::CookieDatabaseLocked
        }
        Some(ErrorCode::CannotOpen)
        | Some(ErrorCode::PermissionDenied)
        | Some(ErrorCode::ReadOnly) => BrowserReadError::PermissionDenied,
        Some(ErrorCode::NotADatabase) => BrowserReadError::CookieDatabaseUnreadable {
            reason: "file is not a SQLite cookie database".to_string(),
        },
        _ => BrowserReadError::CookieDatabaseUnreadable {
            reason: format!("sqlite reported {:?}", error.sqlite_error_code()),
        },
    }
}

#[cfg(test)]
#[path = "cookie_db_tests.rs"]
mod tests;

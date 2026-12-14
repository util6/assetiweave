//! Read-only index readers for the Cockpit Tools data root.
//!
//! One account store can expose two index generations, and this module reads both without
//! touching either: a SQLite summary index and a legacy JSON index. When a store has no index
//! at all the caller falls back to a directory scan, which lives here too.
//!
//! The SQLite reader is the load-bearing part. `SQLITE_OPEN_READ_ONLY` alone is not enough
//! for a WAL-mode database: SQLite still tries to create `-wal` and `-shm` sidecars inside
//! the source directory on open. [`sqlite_immutable_uri`] therefore builds an `immutable=1`
//! URI, which disables locking, journaling and sidecar creation outright, so a discovery pass
//! leaves the external directory byte-identical.

use std::{
    fs,
    path::{Path, PathBuf},
};

use serde_json::{Map, Value};

use super::envelope::encode_base64;

/// Reads a legacy JSON index; `None` means "absent or unusable".
pub(super) fn read_json_index(path: &Path) -> Option<Vec<Value>> {
    if !path.is_file() {
        return None;
    }
    let raw = fs::read_to_string(path).ok()?;
    let index: Value = serde_json::from_str(&raw).ok()?;
    let rows = match &index {
        Value::Array(rows) => rows.clone(),
        Value::Object(map) => ["accounts", "items", "rows", "data"]
            .iter()
            .find_map(|field| map.get(*field).and_then(Value::as_array))
            .cloned()?,
        _ => return None,
    };
    Some(rows)
}

/// Builds an `immutable=1` SQLite `file:` URI for `path` so WAL-mode databases never create
/// `-wal` or `-shm` sidecars in the external source directory.
fn sqlite_immutable_uri(path: &Path) -> Option<String> {
    let canonical = fs::canonicalize(path).ok()?;
    let raw = canonical.to_str()?;
    let normalized = raw.strip_prefix(r"\\?\").unwrap_or(raw).replace('\\', "/");
    let mut encoded = String::with_capacity(normalized.len());
    for byte in normalized.as_bytes() {
        let keep = matches!(
            byte,
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b'/' | b':'
        );
        if keep {
            encoded.push(*byte as char);
        } else {
            use std::fmt::Write as _;
            let _ = write!(encoded, "%{byte:02X}");
        }
    }
    if encoded.starts_with('/') {
        Some(format!("file://{encoded}?mode=ro&immutable=1"))
    } else {
        Some(format!("file:///{encoded}?mode=ro&immutable=1"))
    }
}

/// Opens a SQLite summary index **read-only** (`mode=ro&immutable=1`) and returns every row as a
/// JSON object.
///
/// A table is only accepted when it actually yields rows carrying an account id. The real
/// store keeps its accounts in `summaries` and parks a one-row `account_index_state`
/// bookkeeping table beside it; picking a table by name alone therefore reads the bookkeeping
/// table, finds no id column, and silently discovers nothing at all.
pub(super) fn read_sqlite_index(path: &Path) -> Option<Vec<Value>> {
    if !path.is_file() {
        return None;
    }
    let uri = sqlite_immutable_uri(path)?;
    use rusqlite::{Connection, OpenFlags};
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY
        | OpenFlags::SQLITE_OPEN_URI
        | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let connection = Connection::open_with_flags(&uri, flags).ok()?;
    account_table_candidates(&connection)
        .into_iter()
        .find_map(|table| read_table_rows(&connection, &table))
}

/// Every table that could hold accounts, account-named tables first.
fn account_table_candidates(connection: &rusqlite::Connection) -> Vec<String> {
    let Ok(mut statement) = connection.prepare(
        "SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%'",
    ) else {
        return Vec::new();
    };
    let Ok(rows) = statement.query_map([], |row| row.get::<_, String>(0)) else {
        return Vec::new();
    };
    let mut names: Vec<String> = rows.filter_map(Result::ok).collect();
    names.sort_by_key(|name| !name.to_ascii_lowercase().contains("account"));
    names
}

/// Reads every row of `table` as a JSON object, or `None` when it holds no identifiable account.
fn read_table_rows(connection: &rusqlite::Connection, table: &str) -> Option<Vec<Value>> {
    let quoted = table.replace('"', "\"\"");
    let mut statement = connection
        .prepare(&format!("SELECT * FROM \"{quoted}\""))
        .ok()?;
    let column_names: Vec<String> = statement
        .column_names()
        .iter()
        .map(|name| (*name).to_string())
        .collect();
    let rows = statement
        .query_map([], |row| {
            let mut map = Map::new();
            for (index, name) in column_names.iter().enumerate() {
                map.insert(name.clone(), sqlite_value(row.get_ref(index)?));
            }
            Ok(Value::Object(map))
        })
        .ok()?
        .filter_map(Result::ok)
        .collect::<Vec<_>>();
    rows.iter().any(|row| row_id(row).is_some()).then_some(rows)
}

fn sqlite_value(value: rusqlite::types::ValueRef<'_>) -> Value {
    use rusqlite::types::ValueRef;
    match value {
        ValueRef::Null => Value::Null,
        ValueRef::Integer(number) => Value::from(number),
        ValueRef::Real(number) => Value::from(number),
        ValueRef::Text(bytes) => Value::String(String::from_utf8_lossy(bytes).to_string()),
        ValueRef::Blob(bytes) => Value::String(encode_base64(bytes)),
    }
}

/// Lists `<dir>/*.json` deterministically.
pub(super) fn scan_account_ids(dir: &Path) -> Vec<String> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut paths: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().and_then(|ext| ext.to_str()) == Some("json"))
        .collect();
    paths.sort();
    paths
        .iter()
        .filter_map(|path| path.file_stem().and_then(|stem| stem.to_str()))
        .map(str::to_string)
        .collect()
}

/// The id column spellings the real stores use.
const ID_FIELDS: [&str; 4] = ["id", "account_id", "accountId", "uid"];

/// Reads an account id out of one index row or account record.
pub(super) fn row_id(row: &Value) -> Option<String> {
    ID_FIELDS
        .iter()
        .find_map(|field| row.get(*field).and_then(Value::as_str))
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
}

//! Private, read-only adapters for third-party on-disk account stores.
//!
//! Everything vendor-specific about *where* and *how* an external tool keeps its accounts
//! lives here and nowhere else. The rest of `account_import` only ever sees the neutral
//! [`ExternalAccountCandidate`] this module produces.
//!
//! Three invariants are absolute:
//!
//! 1. **Read-only.** Nothing below opens a file for writing, renames, or deletes. A discovery
//!    pass over a source directory must leave it byte-identical — SQLite indexes are opened
//!    with `SQLITE_OPEN_READ_ONLY` and no keychain API is ever called.
//! 2. **No credential leaks into diagnostics.** The raw snapshot is carried in memory on the
//!    candidate and is redacted by its `Debug` impl; only the neutral fingerprint is ever
//!    persisted in SQLite.
//! 3. **No guessing at other products.** Only the four first-party engines are mapped; any
//!    other platform present in the store (notably `zcode`) is ignored outright.

use std::{
    fs,
    path::{Path, PathBuf},
};

use serde_json::{Map, Value};
use sha2::{Digest, Sha256};

use super::{
    envelope::{decrypt_envelope, load_local_key, LocalKey},
    is_safe_identifier, normalize_auth_mode, sanitize_instance_id, AccountImportService,
    AccountImportSourceKind, AccountImportUnreadable, ExternalAccountCandidate,
};
use crate::error::ProviderServiceError;

/// One index generation a source may expose.
#[derive(Clone, Copy, Debug)]
struct SourceLayout {
    kind: AccountImportSourceKind,
    /// Index file stems probed in order, without extension.
    stems: &'static [&'static str],
    /// Region stamped onto every candidate this layout produces.
    region: Option<&'static str>,
    /// Instance-id prefix that keeps two regions of one engine from colliding.
    id_prefix: &'static str,
}

/// Every source layout this build reads.
///
/// `zcode` is deliberately absent: the store ships `zcode_accounts.*` indexes and this build
/// never opens them. Records that *declare* another platform are dropped too, so a shared
/// `accounts/` directory cannot smuggle one in.
const SOURCE_LAYOUTS: [SourceLayout; 5] = [
    SourceLayout {
        kind: AccountImportSourceKind::Antigravity,
        stems: &["antigravity_accounts", "accounts"],
        region: None,
        id_prefix: "",
    },
    SourceLayout {
        kind: AccountImportSourceKind::Codex,
        stems: &["codex_accounts"],
        region: None,
        id_prefix: "",
    },
    SourceLayout {
        kind: AccountImportSourceKind::Claude,
        stems: &["claude_accounts"],
        region: None,
        id_prefix: "",
    },
    SourceLayout {
        kind: AccountImportSourceKind::CodeBuddy,
        stems: &["codebuddy_accounts"],
        region: Some("international"),
        id_prefix: "",
    },
    SourceLayout {
        kind: AccountImportSourceKind::CodeBuddy,
        stems: &["codebuddy_cn_accounts"],
        region: Some("china"),
        id_prefix: "cn-",
    },
];

/// Field names that may carry an encrypted envelope.
const ENVELOPE_FIELDS: [&str; 4] = [
    "secure_account_envelope",
    "secureAccountEnvelope",
    "envelope",
    "token_encrypted",
];

/// Field names whose value names the owning platform.
const PLATFORM_FIELDS: [&str; 6] = ["platform", "source", "engine", "app", "product", "kind"];

/// Reads every account one source root exposes, for every layout of that kind.
pub(super) fn read_source_root(
    service: &AccountImportService,
    kind: AccountImportSourceKind,
    root: &Path,
) -> Result<Discovery, ProviderServiceError> {
    let mut discovery = Discovery::default();
    if !root.is_dir() {
        return Ok(discovery);
    }
    let key = load_local_key(root);
    for layout in SOURCE_LAYOUTS.iter().filter(|layout| layout.kind == kind) {
        read_layout(service, layout, root, key.as_ref(), &mut discovery)?;
    }
    Ok(discovery)
}

/// What one root produced.
#[derive(Default)]
pub(super) struct Discovery {
    pub candidates: Vec<ExternalAccountCandidate>,
    pub unreadable: Vec<AccountImportUnreadable>,
}

fn read_layout(
    service: &AccountImportService,
    layout: &SourceLayout,
    root: &Path,
    key: Option<&LocalKey>,
    discovery: &mut Discovery,
) -> Result<(), ProviderServiceError> {
    let mut rows: Vec<Value> = Vec::new();
    let mut index_origin: Option<String> = None;
    for stem in layout.stems {
        let sqlite = root.join(format!("{stem}.sqlite"));
        if let Some(read) = read_sqlite_index(&sqlite) {
            rows = read;
            index_origin = Some(format!("{}:{}", layout.kind, sqlite.display()));
            break;
        }
        let json = root.join(format!("{stem}.json"));
        if let Some(read) = read_json_index(&json) {
            rows = read;
            index_origin = Some(format!("{}:{}", layout.kind, json.display()));
            break;
        }
    }

    // The legacy Antigravity layout is an unindexed `accounts/` directory; the scan is the
    // index of last resort and only ever runs for a layout that has no index file at all.
    let entries: Vec<(String, Value)> = if !rows.is_empty() {
        rows.iter()
            .filter_map(|row| row_id(row).map(|id| (id, row.clone())))
            .collect()
    } else if layout.stems.contains(&"accounts") {
        scan_account_ids(&root.join("accounts"))
            .into_iter()
            .map(|id| (id, Value::Null))
            .collect()
    } else {
        Vec::new()
    };

    for (account_id, row) in entries {
        if !is_safe_identifier(&account_id) {
            continue;
        }
        let detail_path = detail_path_for(root, layout, &account_id);
        let snapshot = match read_snapshot(detail_path.as_deref(), &account_id, &row) {
            Some(snapshot) => snapshot,
            None => continue,
        };
        if is_pending_oauth(&snapshot) || declares_foreign_platform(&snapshot) {
            continue;
        }

        let source = index_origin
            .clone()
            .unwrap_or_else(|| format!("{}:{}", layout.kind, root.display()));
        match build_candidate(service, layout, &account_id, &snapshot, key, source)? {
            Ok(candidate) => discovery.candidates.push(candidate),
            Err(reason) => discovery.unreadable.push(AccountImportUnreadable {
                source_kind: layout.kind,
                account_identifier: account_email(&snapshot),
                source: format!("{}:{}", layout.kind, root.display()),
                reason,
            }),
        }
    }
    Ok(())
}

/// Builds one candidate, or the reason it cannot be imported read-only.
#[allow(clippy::too_many_lines)]
fn build_candidate(
    service: &AccountImportService,
    layout: &SourceLayout,
    account_id: &str,
    snapshot: &Value,
    key: Option<&LocalKey>,
    source: String,
) -> Result<Result<ExternalAccountCandidate, String>, ProviderServiceError> {
    let secret = extract_secret(snapshot, key);
    let Some(secret) = secret else {
        return Ok(Err(
            "凭证无法在只读且不触碰系统钥匙串的前提下解码（缺少本地密钥或信封格式不受支持）"
                .to_string(),
        ));
    };
    let raw = serde_json::to_vec(snapshot).unwrap_or_default();
    let fingerprint = fingerprint(&raw);

    let region = snapshot
        .get("region")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
        .or_else(|| layout.region.map(str::to_string));

    let shared_home_dir = snapshot
        .get("home_path")
        .or_else(|| snapshot.get("homePath"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(|raw| service.fold_path(raw))
        .transpose()?;

    let driver = layout.kind.driver();
    let instance_id = sanitize_instance_id(&format!("{}{account_id}", layout.id_prefix), &driver);

    Ok(Ok(ExternalAccountCandidate {
        source_kind: layout.kind,
        driver: driver.clone(),
        instance_id,
        display_name: account_display_name(snapshot),
        account_identifier: account_email(snapshot),
        auth_method: snapshot
            .get("auth_mode")
            .or_else(|| snapshot.get("authMode"))
            .or_else(|| snapshot.get("auth_method"))
            .and_then(Value::as_str)
            .map(normalize_auth_mode)
            .map(|mode| normalize_driver_auth_mode(layout.kind, &mode)),
        shared_home_dir,
        isolated_dir: None,
        binary_override_path: None,
        default_model: None,
        accent_color: None,
        launch_args: Vec::new(),
        env_overrides: Vec::new(),
        region,
        plan_label: account_plan(snapshot),
        source_fingerprint: fingerprint,
        credential: Some(raw),
        secret: Some(secret),
        source,
    }))
}

/// Maps the neutral auth vocabulary onto a driver's own wire spelling.
///
/// Antigravity's `AntigravityAuthMethod::parse` rejects the generic `oauth`, so an imported
/// Antigravity account has to land on the driver's own identifier or the profile settings it
/// needs can never be written.
fn normalize_driver_auth_mode(kind: AccountImportSourceKind, mode: &str) -> String {
    match kind {
        AccountImportSourceKind::Antigravity if mode == "oauth" => "oauth-personal".to_string(),
        _ => mode.to_string(),
    }
}

/// Extracts the usable credential payload from one snapshot.///
/// An encrypted envelope wins; a snapshot that already carries plaintext token fields is used
/// as-is. Anything else is `None`, which the caller reports as unreadable rather than
/// importing an account with no credential.
fn extract_secret(snapshot: &Value, key: Option<&LocalKey>) -> Option<Value> {
    for field in ENVELOPE_FIELDS {
        let Some(envelope) = snapshot.get(field) else {
            continue;
        };
        let Some(key) = key else {
            continue;
        };
        if let Some(plaintext) = decrypt_envelope(envelope, key) {
            return Some(plaintext_to_value(&plaintext));
        }
    }
    if has_plaintext_token(snapshot) {
        return Some(snapshot.clone());
    }
    None
}

fn plaintext_to_value(plaintext: &[u8]) -> Value {
    if let Ok(value) = serde_json::from_slice::<Value>(plaintext) {
        return value;
    }
    let text = String::from_utf8_lossy(plaintext).to_string();
    let mut map = Map::new();
    map.insert("access_token".to_string(), Value::String(text));
    Value::Object(map)
}

fn has_plaintext_token(snapshot: &Value) -> bool {
    [
        "access_token",
        "accessToken",
        "refresh_token",
        "refreshToken",
        "api_key",
        "apiKey",
    ]
    .iter()
    .any(|name| {
        snapshot
            .get(*name)
            .and_then(Value::as_str)
            .is_some_and(|value| !value.trim().is_empty())
    })
}

/// True when the record declares a platform this build must never import.
fn declares_foreign_platform(snapshot: &Value) -> bool {
    PLATFORM_FIELDS.iter().any(|field| {
        snapshot
            .get(*field)
            .and_then(Value::as_str)
            .is_some_and(|value| value.trim().eq_ignore_ascii_case("zcode"))
    })
}

/// True when the record is an unfinished authorization card.
fn is_pending_oauth(snapshot: &Value) -> bool {
    ["pending_oauth", "pendingOauth", "pending"]
        .iter()
        .any(|field| snapshot.get(*field).and_then(Value::as_bool) == Some(true))
}

fn row_id(row: &Value) -> Option<String> {
    ["id", "account_id", "accountId", "uid"]
        .iter()
        .find_map(|field| row.get(*field).and_then(Value::as_str))
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
}

fn account_email(snapshot: &Value) -> Option<String> {
    ["email", "account_email", "accountEmail", "user_email"]
        .iter()
        .find_map(|field| snapshot.get(*field).and_then(Value::as_str))
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
}

fn account_display_name(snapshot: &Value) -> Option<String> {
    ["display_name", "displayName", "name", "label", "nickname"]
        .iter()
        .find_map(|field| snapshot.get(*field).and_then(Value::as_str))
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
        .or_else(|| account_email(snapshot))
}

fn account_plan(snapshot: &Value) -> Option<String> {
    [
        "plan",
        "plan_type",
        "planType",
        "subscription",
        "subscription_type",
        "tier",
    ]
    .iter()
    .find_map(|field| snapshot.get(*field).and_then(Value::as_str))
    .map(str::trim)
    .filter(|value| !value.is_empty())
    .map(str::to_string)
}

/// Resolves the per-account detail file for `account_id`.
fn detail_path_for(root: &Path, layout: &SourceLayout, account_id: &str) -> Option<PathBuf> {
    let mut candidates: Vec<PathBuf> =
        vec![root.join("accounts").join(format!("{account_id}.json"))];
    for stem in layout.stems {
        candidates.push(root.join(stem).join(format!("{account_id}.json")));
    }
    candidates.into_iter().find(|path| path.is_file())
}

/// Reads one account snapshot, preferring the detail file over the index row.
///
/// A corrupt primary file falls back to its read-only `.bak` sibling, and the fallback is only
/// accepted when the backup still describes **the same account id** — a stale backup from a
/// different account must never be adopted silently.
fn read_snapshot(detail: Option<&Path>, account_id: &str, row: &Value) -> Option<Value> {
    let from_detail = detail.and_then(|path| read_json_with_backup(path, account_id));
    match from_detail {
        Some(detail) => Some(merge_objects(row, &detail)),
        None if row.is_object() => Some(row.clone()),
        None => None,
    }
}

/// Shallow merge: `overlay` wins per field, `base` supplies the summary fields.
fn merge_objects(base: &Value, overlay: &Value) -> Value {
    let (Some(base), Some(overlay)) = (base.as_object(), overlay.as_object()) else {
        return overlay.clone();
    };
    let mut merged = base.clone();
    for (key, value) in overlay {
        merged.insert(key.clone(), value.clone());
    }
    Value::Object(merged)
}

/// Parses `path`, falling back to `path.bak` when the primary is corrupt or mismatched.
fn read_json_with_backup(path: &Path, expected_id: &str) -> Option<Value> {
    let primary = fs::read(path).ok().and_then(|bytes| {
        serde_json::from_slice::<Value>(&bytes)
            .ok()
            .filter(|value| id_matches(value, expected_id))
    });
    if primary.is_some() {
        return primary;
    }
    let mut backup_name = path.file_name()?.to_os_string();
    backup_name.push(".bak");
    let backup = path.with_file_name(backup_name);
    fs::read(&backup).ok().and_then(|bytes| {
        serde_json::from_slice::<Value>(&bytes)
            .ok()
            .filter(|value| id_matches(value, expected_id))
    })
}

fn id_matches(value: &Value, expected: &str) -> bool {
    match row_id(value) {
        Some(id) => id == expected,
        // A snapshot with no id of its own is identified by the file it was read from.
        None => true,
    }
}

/// Reads a legacy JSON index; `None` means "absent or unusable".
fn read_json_index(path: &Path) -> Option<Vec<Value>> {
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

/// Opens a SQLite summary index **read-only** and returns every row as a JSON object.
///
/// `SQLITE_OPEN_READ_ONLY` is the whole contract: SQLite cannot create a journal, a WAL frame
/// or a `-shm` file on this connection, so the source directory stays byte-identical. A file
/// that cannot be opened (for example a WAL database whose shared-memory file is absent) is
/// reported as `None` so the caller falls back to the JSON generation.
fn read_sqlite_index(path: &Path) -> Option<Vec<Value>> {
    if !path.is_file() {
        return None;
    }
    use rusqlite::{Connection, OpenFlags};
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let connection = Connection::open_with_flags(path, flags).ok()?;
    let table = pick_account_table(&connection)?;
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
    if rows.is_empty() {
        return None;
    }
    Some(rows)
}

/// Picks the table that holds accounts, preferring one whose name mentions `account`.
fn pick_account_table(connection: &rusqlite::Connection) -> Option<String> {
    let mut statement = connection
        .prepare("SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%'")
        .ok()?;
    let names: Vec<String> = statement
        .query_map([], |row| row.get::<_, String>(0))
        .ok()?
        .filter_map(Result::ok)
        .collect();
    names
        .iter()
        .find(|name| name.to_ascii_lowercase().contains("account"))
        .or_else(|| names.first())
        .cloned()
}

fn sqlite_value(value: rusqlite::types::ValueRef<'_>) -> Value {
    use rusqlite::types::ValueRef;
    match value {
        ValueRef::Null => Value::Null,
        ValueRef::Integer(number) => Value::from(number),
        ValueRef::Real(number) => Value::from(number),
        ValueRef::Text(bytes) => Value::String(String::from_utf8_lossy(bytes).to_string()),
        ValueRef::Blob(bytes) => Value::String(super::envelope::encode_base64(bytes)),
    }
}

/// Lists `<dir>/*.json` deterministically.
fn scan_account_ids(dir: &Path) -> Vec<String> {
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

/// Hex SHA-256 of the raw upstream snapshot.
///
/// A digest, never the bytes: it is persisted in `import_source` so a later import can tell an
/// unchanged account from one whose upstream snapshot moved.
fn fingerprint(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut key = String::with_capacity(digest.len() * 2);
    for byte in digest {
        use std::fmt::Write as _;
        let _ = write!(key, "{byte:02x}");
    }
    key
}

#[cfg(test)]
#[path = "sources_tests.rs"]
mod tests;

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
//!    with `SQLITE_OPEN_READ_ONLY | SQLITE_OPEN_URI` and `immutable=1`, and no keychain API is
//!    ever called.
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

/// Fields a **sealed record** — a per-account file that *is* the envelope rather than holding
/// one — declares its sealed bytes and nonce under.
const SEALED_BYTES_FIELDS: [&str; 4] = ["ciphertext", "cipherText", "data", "payload"];
const SEALED_NONCE_FIELDS: [&str; 4] = ["nonce", "iv", "ivB64", "iv_b64"];

/// Nested objects the real stores keep their OAuth material under.
const NESTED_CREDENTIAL_FIELDS: [&str; 2] = ["tokens", "token"];

/// Credential field spellings the real stores use that the native renderers do not know.
const SECRET_ALIASES: [(&str, &str); 1] = [("openai_api_key", "api_key")];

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
        let snapshot = match read_snapshot(detail_path.as_deref(), &account_id, &row, key) {
            Some(snapshot) => snapshot,
            None => continue,
        };
        if is_pending_oauth(&snapshot.record) || declares_foreign_platform(&snapshot.record) {
            continue;
        }

        let source = index_origin
            .clone()
            .unwrap_or_else(|| format!("{}:{}", layout.kind, root.display()));
        match build_candidate(service, layout, &account_id, &snapshot, key, source)? {
            Ok(candidate) => discovery.candidates.push(candidate),
            Err(reason) => discovery.unreadable.push(AccountImportUnreadable {
                source_kind: layout.kind,
                account_identifier: account_email(&snapshot.record),
                source: format!("{}:{}", layout.kind, root.display()),
                reason,
            }),
        }
    }
    Ok(())
}

/// What one account read from a source root looks like.
struct Snapshot {
    /// Index summary merged with the decoded account record.
    record: Value,
    /// Credential already opened out of a sealed per-account file, when the file was one.
    sealed_secret: Option<Value>,
}

/// Builds one candidate, or the reason it cannot be imported read-only.
#[allow(clippy::too_many_lines)]
fn build_candidate(
    service: &AccountImportService,
    layout: &SourceLayout,
    account_id: &str,
    snapshot: &Snapshot,
    key: Option<&LocalKey>,
    source: String,
) -> Result<Result<ExternalAccountCandidate, String>, ProviderServiceError> {
    let secret = snapshot
        .sealed_secret
        .clone()
        .or_else(|| extract_secret(&snapshot.record, key));
    let Some(secret) = secret else {
        return Ok(Err(
            "凭证无法在只读且不触碰系统钥匙串的前提下解码（缺少本地密钥或信封格式不受支持）"
                .to_string(),
        ));
    };
    let record = &snapshot.record;
    let raw = serde_json::to_vec(record).unwrap_or_default();
    let fingerprint = fingerprint(&raw);

    let region = record
        .get("region")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
        .or_else(|| layout.region.map(str::to_string));

    let shared_home_dir = record
        .get("home_path")
        .or_else(|| record.get("homePath"))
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
        display_name: account_display_name(record),
        account_identifier: account_email(record),
        auth_method: record
            .get("auth_mode")
            .or_else(|| record.get("authMode"))
            .or_else(|| record.get("auth_method"))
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
        plan_label: account_plan(record),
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
    let direct = [
        "plan",
        "plan_type",
        "planType",
        "subscription",
        "subscription_type",
        "subscriptionType",
        "subscription_tier",
        "tier",
    ]
    .iter()
    .find_map(|field| snapshot.get(*field).and_then(Value::as_str));

    direct
        .or_else(|| {
            [
                &["quota", "subscription_tier"][..],
                &["quota", "plan_type"][..],
                &["quota", "plan"][..],
                &["account", "plan_type"][..],
                &["account", "subscription_type"][..],
                &["account", "subscriptionType"][..],
                &["account", "plan"][..],
                &["claudeAiOauth", "subscriptionType"][..],
                &["claudeAiOauth", "subscription_type"][..],
            ]
            .iter()
            .find_map(|path| nested_str(snapshot, path))
        })
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
}

fn nested_str<'a>(root: &'a Value, path: &[&str]) -> Option<&'a str> {
    let mut current = root;
    for segment in path {
        current = current.get(*segment)?;
    }
    current.as_str()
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
fn read_snapshot(
    detail: Option<&Path>,
    account_id: &str,
    row: &Value,
    key: Option<&LocalKey>,
) -> Option<Snapshot> {
    let from_detail = detail.and_then(|path| read_record_with_backup(path, account_id, key));
    match from_detail {
        Some((record, sealed_secret)) => Some(Snapshot {
            record: merge_objects(row, &record),
            sealed_secret: sealed_secret.map(normalize_sealed_secret),
        }),
        None if row.is_object() => Some(Snapshot {
            record: row.clone(),
            sealed_secret: None,
        }),
        None => None,
    }
}

/// True when `value` is a **sealed record**: a per-account file that is itself the envelope
/// instead of carrying one under [`ENVELOPE_FIELDS`].
///
/// The real store writes every per-account file in this shape, so the detail file's own
/// `ciphertext` + `nonce` pair — never a nested field — is what has to be recognised.
fn is_sealed_record(value: &Value) -> bool {
    let Some(map) = value.as_object() else {
        return false;
    };
    let carries = |names: &[&str]| {
        names.iter().any(|name| {
            map.get(*name)
                .and_then(Value::as_str)
                .is_some_and(|text| !text.trim().is_empty())
        })
    };
    carries(&SEALED_BYTES_FIELDS) && carries(&SEALED_NONCE_FIELDS)
}

/// Opens a sealed record with the local key, returning the account record it protects.
///
/// A record that is not sealed, a missing key and a tag that does not verify all return the
/// value untouched: the caller then reports the account as unreadable rather than importing
/// something it could not read.
fn open_sealed_record(value: Value, key: Option<&LocalKey>) -> (Value, Option<Value>) {
    if !is_sealed_record(&value) {
        return (value, None);
    }
    let Some(key) = key else {
        return (value, None);
    };
    match decrypt_envelope(&value, key) {
        Some(plaintext) => {
            let record = plaintext_to_value(&plaintext);
            (record.clone(), Some(record))
        }
        None => (value, None),
    }
}

/// Lifts the credential the real stores keep nested or spelled differently onto the flat shape
/// the native credential renderers read.
///
/// Nothing is dropped or renamed in place: a nested field is only added when the record does
/// not already declare it, so the decoded record stays a faithful copy of the upstream one.
fn normalize_sealed_secret(record: Value) -> Value {
    let Value::Object(mut map) = record else {
        return record;
    };
    for container in NESTED_CREDENTIAL_FIELDS {
        let Some(Value::Object(inner)) = map.get(container).cloned() else {
            continue;
        };
        for (name, value) in inner {
            map.entry(name).or_insert(value);
        }
    }
    for (from, to) in SECRET_ALIASES {
        if map.contains_key(to) {
            continue;
        }
        if let Some(value) = map.get(from).cloned() {
            map.insert(to.to_string(), value);
        }
    }
    Value::Object(map)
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
fn read_record_with_backup(
    path: &Path,
    expected_id: &str,
    key: Option<&LocalKey>,
) -> Option<(Value, Option<Value>)> {
    let parse = |candidate: &Path| {
        let bytes = fs::read(candidate).ok()?;
        let value = serde_json::from_slice::<Value>(&bytes).ok()?;
        let (record, sealed) = open_sealed_record(value, key);
        id_matches(&record, expected_id).then_some((record, sealed))
    };
    if let Some(found) = parse(path) {
        return Some(found);
    }
    let mut backup_name = path.file_name()?.to_os_string();
    backup_name.push(".bak");
    parse(&path.with_file_name(backup_name))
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
/// `SQLITE_OPEN_READ_ONLY` alone is not enough when the external database is in WAL mode: SQLite
/// still attempts to create `-wal` and `-shm` sidecar files in the source directory on read-only
/// open. Opening an `immutable=1` URI disables locking, journaling and WAL/SHM creation
/// altogether, so the source directory stays byte-identical. Unreadable files fall back to `None`
/// so the caller tries the JSON generation.
///
/// A table is only accepted when it actually yields rows carrying an account id. The real
/// store keeps its accounts in `summaries` and parks a one-row `account_index_state` bookkeeping
/// table beside it; picking a table by name alone therefore reads the bookkeeping table, finds
/// no id column, and silently discovers nothing at all.
fn read_sqlite_index(path: &Path) -> Option<Vec<Value>> {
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

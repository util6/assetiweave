//! Reading one account out of the Cockpit Tools data root.
//!
//! A per-account file is preferred over its index row, and the two shapes the real store
//! writes are both handled here: a file that *carries* an envelope under a known field, and
//! a file that **is itself** the envelope. A corrupt primary file falls back to its read-only
//! `.bak` sibling, and the fallback is only accepted when the backup still describes the same
//! account id — a stale backup from a different account must never be adopted silently.
//!
//! Nothing in this module opens a file for writing, and no keychain API is called: a
//! credential is opened with the local key that sits beside the data, so an import can never
//! raise a permission dialog.

use std::{fs, path::Path};

use serde_json::{Map, Value};

use super::{
    envelope::{decrypt_envelope, LocalKey},
    index::row_id,
};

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

/// What one account read from a source root looks like.
pub(super) struct Snapshot {
    /// Index summary merged with the decoded account record.
    pub(super) record: Value,
    /// Credential already opened out of a sealed per-account file, when the file was one.
    pub(super) sealed_secret: Option<Value>,
}

/// Reads one account snapshot, preferring the detail file over the index row.
pub(super) fn read_snapshot(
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

/// Extracts the usable credential payload from one snapshot.
///
/// An encrypted envelope wins; a snapshot that already carries plaintext token fields is used
/// as-is. Anything else is `None`, which the caller reports as unreadable rather than
/// importing an account with no credential.
pub(super) fn extract_secret(snapshot: &Value, key: Option<&LocalKey>) -> Option<Value> {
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

pub(super) fn plaintext_to_value(plaintext: &[u8]) -> Value {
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
pub(super) fn declares_foreign_platform(snapshot: &Value) -> bool {
    PLATFORM_FIELDS.iter().any(|field| {
        snapshot
            .get(*field)
            .and_then(Value::as_str)
            .is_some_and(|value| value.trim().eq_ignore_ascii_case("zcode"))
    })
}

/// True when the record is an unfinished authorization card.
pub(super) fn is_pending_oauth(snapshot: &Value) -> bool {
    ["pending_oauth", "pendingOauth", "pending"]
        .iter()
        .any(|field| snapshot.get(*field).and_then(Value::as_bool) == Some(true))
}

pub(super) fn account_email(snapshot: &Value) -> Option<String> {
    ["email", "account_email", "accountEmail", "user_email"]
        .iter()
        .find_map(|field| snapshot.get(*field).and_then(Value::as_str))
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
}

pub(super) fn account_display_name(snapshot: &Value) -> Option<String> {
    ["display_name", "displayName", "name", "label", "nickname"]
        .iter()
        .find_map(|field| snapshot.get(*field).and_then(Value::as_str))
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
        .or_else(|| account_email(snapshot))
}

pub(super) fn account_plan(snapshot: &Value) -> Option<String> {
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

//! The built-in `cockpit_tools` import adapter.
//!
//! Everything vendor-specific about *where* Cockpit Tools keeps its accounts and *how* those
//! accounts are shaped lives under this directory and nowhere else. The rest of
//! `account_import` only ever sees the neutral candidate this adapter produces.
//!
//! Three invariants are absolute:
//!
//! 1. **Read-only.** Nothing below opens a file for writing, renames, or deletes. SQLite
//!    indexes are opened through an `immutable=1` URI so no `-wal`/`-shm` sidecar is ever
//!    created, and no keychain API is called — the local key sits beside the data.
//! 2. **No credential leaks into diagnostics.** The raw snapshot is carried in memory on the
//!    candidate and is redacted by its `Debug` impl; only neutral digests are persisted.
//! 3. **No guessing at other products.** Only the four first-party engines are mapped; any
//!    other platform present in the store (notably `zcode`) is ignored outright.
//!
//! # Schema status: validated against a real store, with known gaps
//!
//! The on-disk contract was confirmed against a real `~/.cockpit_tools` root, which corrected
//! two assumptions this adapter was originally written on:
//!
//! * a per-account file is **itself** a top-level `SecureAccountEnvelope` (`version` / `kind` /
//!   `algorithm` / `nonce` / `ciphertext`), so the account record is the envelope's
//!   *plaintext* and not a field beside an embedded envelope;
//! * a `<source>_accounts.sqlite` index keeps its accounts in `summaries` (keyed by
//!   `account_id`) and parks a one-row `account_index_state` bookkeeping table beside it.
//!
//! Field names that are still **inferred** (`region`, `home_path`, plan labels, the auth-mode
//! vocabulary) keep their tolerant multi-alias parsing: a spelling this build does not list
//! degrades to a missing badge, never to a wrong import.

mod envelope;
mod index;
mod roots;
mod snapshot;

use std::path::{Path, PathBuf};

use serde_json::Value;
use sha2::{Digest, Sha256};

use super::super::{
    is_safe_identifier, normalize_auth_mode, sanitize_instance_id, AccountImportAdapter,
    AccountImportAdapterDescriptor, AccountImportCapabilities, AccountImportDiscovery,
    AccountImportRoot, AccountImportSourceKind, AccountImportUnreadable, ExternalAccountCandidate,
};
use crate::{error::ProviderServiceError, paths::PathAnchors};

use envelope::{load_local_key, LocalKey};
use index::{read_json_index, read_sqlite_index, row_id, scan_account_ids};
use roots::AccountImportSourceRoots;
use snapshot::{
    account_display_name, account_email, account_plan, declares_foreign_platform, extract_secret,
    is_pending_oauth, read_snapshot, Snapshot,
};

/// The persisted namespace for provenance written by this adapter.
pub const ADAPTER_ID: &str = "cockpit_tools";

/// The built-in adapter for an existing Cockpit Tools data root.
#[derive(Clone, Copy, Debug, Default)]
pub struct CockpitToolsAdapter;

impl AccountImportAdapter for CockpitToolsAdapter {
    fn descriptor(&self) -> AccountImportAdapterDescriptor {
        AccountImportAdapterDescriptor {
            adapter_id: ADAPTER_ID,
            display_name: "Cockpit Tools",
            summary: "从本机已有的 Cockpit Tools 数据目录只读导入账号凭证",
            supported_drivers: AccountImportSourceKind::ALL
                .iter()
                .map(|kind| kind.driver())
                .collect(),
            capabilities: AccountImportCapabilities {
                read_only: true,
                // Neither extension seam is implemented for this store yet; the defaults on
                // the trait keep the boundary stable for the phase that adds them.
                quota_observations: false,
                totp_entries: false,
            },
        }
    }

    fn probe_root(&self, home: &Path, explicit: Option<&Path>) -> AccountImportRoot {
        let roots = AccountImportSourceRoots::probe(home, explicit);
        let detail = match roots.origin {
            Some(origin) => format!("Cockpit Tools 数据根（{}）", origin.as_str()),
            None => "未在本机发现 Cockpit Tools 数据根".to_string(),
        };
        AccountImportRoot::new(
            roots.shared.clone(),
            roots.origin.map(|origin| origin.as_str().to_string()),
            detail,
        )
        .with_state(Box::new(roots))
    }

    fn discover(
        &self,
        root: &AccountImportRoot,
        anchors: &PathAnchors,
    ) -> Result<AccountImportDiscovery, ProviderServiceError> {
        // A root the caller built by hand (or a probe that found nothing) still has to be
        // readable when the operator points at one directory directly.
        let roots = root
            .state::<AccountImportSourceRoots>()
            .cloned()
            .unwrap_or_else(|| match root.root.as_deref() {
                Some(path) => AccountImportSourceRoots::shared(path),
                None => AccountImportSourceRoots::default(),
            });

        let mut discovery = AccountImportDiscovery::default();
        for kind in AccountImportSourceKind::ALL {
            let Some(source_root) = roots.root_for(kind) else {
                continue;
            };
            let read = read_source_root(kind, source_root, anchors)?;
            discovery.candidates.extend(read.candidates);
            discovery.unreadable.extend(read.unreadable);
        }
        Ok(discovery)
    }
}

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

/// Every source layout this adapter reads.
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

/// Reads every account one source root exposes, for every layout of that kind.
fn read_source_root(
    kind: AccountImportSourceKind,
    root: &Path,
    anchors: &PathAnchors,
) -> Result<Discovery, ProviderServiceError> {
    let mut discovery = Discovery::default();
    if !root.is_dir() {
        return Ok(discovery);
    }
    let key = load_local_key(root);
    for layout in SOURCE_LAYOUTS.iter().filter(|layout| layout.kind == kind) {
        read_layout(layout, root, key.as_ref(), anchors, &mut discovery)?;
    }
    Ok(discovery)
}

/// What one root produced.
#[derive(Default)]
struct Discovery {
    candidates: Vec<ExternalAccountCandidate>,
    unreadable: Vec<AccountImportUnreadable>,
}

fn read_layout(
    layout: &SourceLayout,
    root: &Path,
    key: Option<&LocalKey>,
    anchors: &PathAnchors,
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
        match build_candidate(layout, &account_id, &snapshot, key, anchors, source)? {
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

/// Builds one candidate, or the reason it cannot be imported read-only.
#[allow(clippy::too_many_lines)]
fn build_candidate(
    layout: &SourceLayout,
    account_id: &str,
    snapshot: &Snapshot,
    key: Option<&LocalKey>,
    anchors: &PathAnchors,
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
        .map(|raw| anchors.fold_portable(Path::new(raw)))
        .transpose()?;

    let driver = layout.kind.driver();
    let instance_id = sanitize_instance_id(&format!("{}{account_id}", layout.id_prefix), &driver);

    Ok(Ok(ExternalAccountCandidate {
        adapter_id: ADAPTER_ID.to_string(),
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
        external_account_key: Some(account_id.to_string()),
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

/// Resolves the per-account detail file for `account_id`.
fn detail_path_for(root: &Path, layout: &SourceLayout, account_id: &str) -> Option<PathBuf> {
    let mut candidates: Vec<PathBuf> =
        vec![root.join("accounts").join(format!("{account_id}.json"))];
    for stem in layout.stems {
        candidates.push(root.join(stem).join(format!("{account_id}.json")));
    }
    candidates.into_iter().find(|path| path.is_file())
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
#[path = "cockpit_tools_tests.rs"]
mod tests;

use std::collections::HashSet;

use agent_contracts::{DriverKind, ProviderInstanceId};

use super::identity::{self, parse_import_source};
use super::types::{AccountImportItemStatus, ExternalAccountCandidate};
use crate::domain::ProviderInstanceRecord;

/// The identity key an already-persisted row presents, or `None` when it carries no anchor.
fn record_identity_key(record: &ProviderInstanceRecord) -> Option<String> {
    identity::credential_fingerprint(
        record.config.account_identifier.as_deref(),
        record.config.auth_method.as_deref(),
        None,
    )
    .map(|fingerprint| identity::identity_key(&record.config.driver, &fingerprint))
}

pub(super) fn find_existing_by_identity<'a>(
    existing: &'a [ProviderInstanceRecord],
    candidate: &ExternalAccountCandidate,
) -> Option<&'a ProviderInstanceRecord> {
    let fingerprint = candidate.credential_fingerprint()?;
    let key = identity::identity_key(&candidate.driver, &fingerprint);
    existing
        .iter()
        .find(|record| record_identity_key(record).as_deref() == Some(key.as_str()))
}

/// Locates the persisted instance record matching `candidate`, preferring the
/// engine+credential identity anchor before falling back to `instance_id`
/// (only when [`same_driver_and_account`] holds).
pub(crate) fn find_matching_existing<'a>(
    existing: &'a [ProviderInstanceRecord],
    candidate: &ExternalAccountCandidate,
) -> Option<&'a ProviderInstanceRecord> {
    find_existing_by_identity(existing, candidate).or_else(|| {
        existing.iter().find(|record| {
            record.config.instance_id == candidate.instance_id
                && same_driver_and_account(record, candidate)
        })
    })
}

/// True when `record` already describes exactly this candidate's engine and credential.
pub(super) fn same_driver_and_account(
    record: &ProviderInstanceRecord,
    candidate: &ExternalAccountCandidate,
) -> bool {
    if record.config.driver != candidate.driver {
        return false;
    }
    if regions_conflict(record.config.region.as_deref(), candidate.region.as_deref()) {
        return false;
    }
    match (
        candidate.credential_fingerprint(),
        record_identity_key(record),
    ) {
        (Some(left), Some(right)) => identity::identity_key(&candidate.driver, &left) == right,
        (None, None) => true,
        (Some(_), None) => record.config.import_source.is_some(),
        (None, Some(_)) => false,
    }
}

/// Reports the conflict that arises when two sources both claim one credential.
pub(super) fn cross_source_conflict(
    record: &ProviderInstanceRecord,
    candidate: &ExternalAccountCandidate,
) -> Option<(AccountImportItemStatus, Option<String>)> {
    let stored = record.config.import_source.as_deref()?;
    let parsed = parse_import_source(stored)?;
    let adapter_id = parsed.adapter_id?;
    if adapter_id == candidate.adapter_id {
        return None;
    }
    Some((
        AccountImportItemStatus::Conflict,
        Some(format!(
            "instance '{}' already holds this credential from import source '{}'",
            record.config.instance_id, adapter_id
        )),
    ))
}

/// Decides between "unchanged" and "moved upstream" for an already-imported candidate.
pub(super) fn classify_existing(
    record: &ProviderInstanceRecord,
    candidate: &ExternalAccountCandidate,
    template: &str,
    argument: &str,
) -> (AccountImportItemStatus, Option<String>) {
    let expected = candidate.import_source();
    let unchanged = record.config.import_source.as_deref() == Some(expected.as_str());
    let status = if unchanged {
        AccountImportItemStatus::AlreadyUpToDate
    } else {
        AccountImportItemStatus::Refreshable
    };
    let suffix = if unchanged {
        ""
    } else {
        "; the upstream snapshot has changed"
    };
    (
        status,
        Some(format!("{}{suffix}", template.replace("{}", argument))),
    )
}

/// The vendor-native home an imported account projects from, as an ADR-0020 anchor.
pub(crate) fn native_home_anchor(driver: &DriverKind) -> Option<String> {
    match driver {
        DriverKind::Codex => Some("~/.codex".to_string()),
        DriverKind::Claude => Some("~/.claude".to_string()),
        DriverKind::Antigravity => Some("~/.gemini".to_string()),
        DriverKind::CodeBuddy => Some("~/.codebuddy".to_string()),
        _ => None,
    }
}

/// The app-owned `AuthOverlay` directory an imported account writes its private credential to.
pub(crate) fn overlay_anchor(
    driver: &DriverKind,
    instance_id: &ProviderInstanceId,
) -> Option<String> {
    match driver {
        DriverKind::Codex
        | DriverKind::Claude
        | DriverKind::Antigravity
        | DriverKind::CodeBuddy => Some(format!(
            "@local-data/provider-accounts/{}/{}",
            driver.as_str(),
            instance_id.as_str()
        )),
        _ => None,
    }
}

/// True when both sides declare a region and the two disagree.
fn regions_conflict(left: Option<&str>, right: Option<&str>) -> bool {
    match (left, right) {
        (Some(left), Some(right)) => !left.eq_ignore_ascii_case(right),
        _ => false,
    }
}

pub(super) fn dedupe_candidates(
    candidates: Vec<ExternalAccountCandidate>,
) -> Vec<ExternalAccountCandidate> {
    let mut seen_ids = HashSet::new();
    let mut seen_accounts = HashSet::new();
    let mut deduped = Vec::new();
    for candidate in candidates {
        let id = candidate.instance_id.to_string();
        if seen_ids.contains(&id) {
            continue;
        }
        if let Some(identity) = candidate.identity_key() {
            if !seen_accounts.insert(identity) {
                continue;
            }
        }
        seen_ids.insert(id);
        deduped.push(candidate);
    }
    deduped
}

/// Normalizes an external auth-mode spelling onto the control plane's vocabulary.
pub(in crate::account_import) fn normalize_auth_mode(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "chatgpt" | "oauth" | "oauth_personal" | "oauth-personal" | "clerk" => "oauth".to_string(),
        "api_key" | "api-key" | "apikey" => "api_key".to_string(),
        "" => "oauth".to_string(),
        other => other.to_string(),
    }
}

/// Rejects account identifiers that could escape the source directory.
pub(in crate::account_import) fn is_safe_identifier(raw: &str) -> bool {
    !raw.is_empty()
        && raw.len() <= 128
        && !raw.contains(['/', '\\'])
        && !raw.contains("..")
        && raw
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-' | '.'))
}

/// Derives a safe instance id from an external account id.
pub(in crate::account_import) fn sanitize_instance_id(
    raw: &str,
    driver: &DriverKind,
) -> ProviderInstanceId {
    let mut normalized = String::new();
    for ch in raw.trim().chars() {
        if ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_') {
            normalized.push(ch);
        } else if !normalized.ends_with('-') {
            normalized.push('-');
        }
    }
    let normalized = normalized.trim_matches('-');
    let mut candidate = if normalized.is_empty() {
        driver.as_str().to_string()
    } else if normalized.starts_with(|ch: char| ch.is_ascii_alphabetic()) {
        normalized.to_string()
    } else {
        format!("p-{normalized}")
    };
    candidate.truncate(64);
    ProviderInstanceId::parse(candidate)
        .unwrap_or_else(|_| ProviderInstanceId::default_for_driver(driver))
}

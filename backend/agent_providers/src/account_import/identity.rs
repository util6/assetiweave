//! Credential-anchored identity for imported accounts.
//!
//! The anchor a candidate is de-duplicated and conflicted on is **target engine + credential
//! identity fingerprint**, never the mailbox alone. Three consequences follow directly from
//! that choice and are the reason the fingerprint is a digest rather than a readable key:
//!
//! * the same mailbox on two engines is two independent accounts, because the engine is part
//!   of [`identity_key`];
//! * the same mailbox on one engine with two credential shapes (OAuth and API key) is two
//!   coexisting accounts, because the shape is part of the fingerprint;
//! * only two accounts that agree on engine *and* credential fingerprint can ever collide,
//!   which is what makes "same anchor, different source" a meaningful conflict instead of a
//!   false alarm.
//!
//! [`import_source`] is a separate, narrower concept: it is the **provenance** of one
//! instance row and exists so a re-import can tell "unchanged upstream" from "moved
//! upstream". Identity decides *whether two candidates are the same account*; provenance
//! decides *whether one account needs refreshing*.

use agent_contracts::DriverKind;
use sha2::{Digest, Sha256};

/// Classifies an `auth_method` spelling onto a credential-shape key.
///
/// The vocabulary is deliberately tiny and derived from the control plane's own `auth_method`
/// spellings, because the key only has to separate *shapes* from each other. A spelling this
/// build does not recognise keeps its own lower-cased form instead of collapsing into OAuth,
/// so two genuinely different unknown shapes never merge into one account.
///
/// An absent method is `oauth`: every first-party engine's default account is an interactive
/// login, and treating "unknown" as a third shape would split a single account in two the
/// moment one store started spelling its field.
///
/// `oauth-personal` is folded into `oauth` on purpose. It is Antigravity's driver-local wire
/// spelling for the very same interactive login, and an adapter that hands the control plane
/// `oauth` must not read as a different credential from one that hands it `oauth-personal`.
pub fn credential_shape(auth_method: Option<&str>) -> String {
    let Some(raw) = auth_method.map(str::trim).filter(|value| !value.is_empty()) else {
        return "oauth".to_string();
    };
    match raw.to_ascii_lowercase().as_str() {
        "chatgpt" | "oauth" | "oauth_personal" | "oauth-personal" | "clerk" => "oauth".to_string(),
        "api_key" | "api-key" | "apikey" => "api_key".to_string(),
        other => other.to_string(),
    }
}

/// Hex SHA-256 over the credential anchor, or `None` when the account has no identity at all.
///
/// The subject is the account identifier the store declared, falling back to the store's own
/// external account key so an account whose snapshot carries no mailbox still has a stable
/// anchor. The shape is folded in so one engine can hold an OAuth and an API-key account for
/// the same mailbox side by side.
///
/// A digest rather than a readable string: the anchor is persisted next to instance rows and
/// must not become a second place an account identifier leaks into diagnostics.
pub fn credential_fingerprint(
    account_identifier: Option<&str>,
    auth_method: Option<&str>,
    external_account_key: Option<&str>,
) -> Option<String> {
    let subject = account_identifier
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_lowercase)
        .or_else(|| {
            external_account_key
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(str::to_lowercase)
        })?;
    let shape = credential_shape(auth_method);
    let mut hasher = Sha256::new();
    hasher.update(shape.as_bytes());
    hasher.update(b"|");
    hasher.update(subject.as_bytes());
    Some(hex(&hasher.finalize()))
}

/// The de-duplication key: an account is unique per `(engine, credential fingerprint)`.
pub fn identity_key(driver: &DriverKind, fingerprint: &str) -> String {
    format!("{}:{}", driver.as_str(), fingerprint)
}

/// A parsed `import_source` provenance string.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ParsedImportSource<'a> {
    /// The adapter namespace, absent for the historical two-segment format.
    pub adapter_id: Option<&'a str>,
    /// The engine segment.
    pub engine: &'a str,
    /// The snapshot fingerprint segment.
    pub fingerprint: &'a str,
}

/// Formats the three-segment provenance `<adapter_id>:<engine>:<fingerprint>`.
pub fn format_import_source(adapter_id: &str, engine: &str, fingerprint: &str) -> String {
    format!("{adapter_id}:{engine}:{fingerprint}")
}

/// Parses either the current three-segment provenance or the historical two-segment one.
///
/// Every segment is colon-free by construction (an adapter id is a slug, an engine is a
/// `DriverKind` slug, a fingerprint is hex), so a plain split is unambiguous. A string that
/// is neither shape parses to `None`, which callers read as "not ours" rather than "matches".
pub fn parse_import_source(raw: &str) -> Option<ParsedImportSource<'_>> {
    let mut segments = raw.splitn(3, ':');
    let first = segments.next()?.trim();
    let second = segments.next()?.trim();
    match segments.next().map(str::trim) {
        Some(third) => Some(ParsedImportSource {
            adapter_id: Some(first),
            engine: second,
            fingerprint: third,
        }),
        None => Some(ParsedImportSource {
            adapter_id: None,
            engine: first,
            fingerprint: second,
        }),
    }
}

fn hex(digest: &[u8]) -> String {
    let mut key = String::with_capacity(digest.len() * 2);
    for byte in digest {
        use std::fmt::Write as _;
        let _ = write!(key, "{byte:02x}");
    }
    key
}

#[cfg(test)]
#[path = "identity_tests.rs"]
mod tests;

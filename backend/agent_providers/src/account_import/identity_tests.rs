//! Credential-fingerprint identity and `import_source` provenance compatibility.

use super::*;

fn fingerprint(account: Option<&str>, method: Option<&str>, external: Option<&str>) -> String {
    credential_fingerprint(account, method, external).expect("anchored")
}

#[test]
fn the_same_mailbox_on_two_engines_is_two_independent_identities() {
    let codex = fingerprint(Some("one@example.com"), Some("oauth"), None);
    let claude = fingerprint(Some("one@example.com"), Some("oauth"), None);

    assert_eq!(
        codex, claude,
        "the fingerprint itself is engine-neutral; the engine is folded in by identity_key"
    );
    assert_ne!(
        identity_key(&DriverKind::Codex, &codex),
        identity_key(&DriverKind::Claude, &claude),
        "one mailbox across two engines must never collide"
    );
}

#[test]
fn one_engine_may_hold_an_oauth_and_an_api_key_account_for_the_same_mailbox() {
    let oauth = fingerprint(Some("one@example.com"), Some("oauth"), None);
    let api_key = fingerprint(Some("one@example.com"), Some("api_key"), None);

    assert_ne!(
        oauth, api_key,
        "two credential shapes on one engine are two accounts that must coexist"
    );
}

#[test]
fn an_antigravity_oauth_personal_account_is_the_same_shape_as_a_plain_oauth_one() {
    assert_eq!(
        fingerprint(Some("one@example.com"), Some("oauth-personal"), None),
        fingerprint(Some("one@example.com"), Some("oauth"), None),
        "the driver-local spelling names the same interactive login"
    );
}

#[test]
fn the_mailbox_is_matched_case_insensitively_and_ignores_surrounding_space() {
    assert_eq!(
        fingerprint(Some("  One@Example.COM "), Some("oauth"), None),
        fingerprint(Some("one@example.com"), Some("oauth"), None)
    );
}

#[test]
fn an_account_without_a_mailbox_anchors_on_the_stores_own_key() {
    let anchored = credential_fingerprint(None, Some("oauth"), Some("acc_one"))
        .expect("the external account key is a valid anchor");
    assert!(!anchored.is_empty());
}

#[test]
fn an_account_with_no_identity_at_all_has_no_fingerprint() {
    assert!(credential_fingerprint(None, Some("oauth"), None).is_none());
    assert!(credential_fingerprint(Some("   "), Some("oauth"), None).is_none());
}

#[test]
fn an_unrecognised_auth_spelling_keeps_its_own_shape() {
    assert_ne!(
        fingerprint(Some("one@example.com"), Some("device_code"), None),
        fingerprint(Some("one@example.com"), Some("oauth"), None),
        "two different unknown shapes must not merge into one account"
    );
}

#[test]
fn an_absent_auth_method_reads_as_an_interactive_login() {
    assert_eq!(
        fingerprint(Some("one@example.com"), None, None),
        fingerprint(Some("one@example.com"), Some("oauth"), None)
    );
}

#[test]
fn the_fingerprint_is_a_digest_that_never_echoes_the_mailbox() {
    let value = fingerprint(Some("one@example.com"), Some("oauth"), None);
    assert_eq!(value.len(), 64, "hex SHA-256");
    assert!(!value.contains("one@example.com"));
}

#[test]
fn the_current_provenance_is_three_segments_namespaced_by_adapter() {
    let raw = format_import_source("cockpit_tools", "codex", "abc123");
    assert_eq!(raw, "cockpit_tools:codex:abc123");

    let parsed = parse_import_source(&raw).expect("parses");
    assert_eq!(parsed.adapter_id, Some("cockpit_tools"));
    assert_eq!(parsed.engine, "codex");
    assert_eq!(parsed.fingerprint, "abc123");
}

#[test]
fn the_historical_two_segment_provenance_still_parses_without_an_adapter_namespace() {
    let parsed = parse_import_source("codex:abc123").expect("legacy parses");
    assert_eq!(parsed.adapter_id, None);
    assert_eq!(parsed.engine, "codex");
    assert_eq!(parsed.fingerprint, "abc123");
}

#[test]
fn a_provenance_string_that_is_neither_shape_parses_to_nothing() {
    assert!(parse_import_source("codex").is_none());
    assert!(parse_import_source("").is_none());
}

use chrono::TimeZone;
use chrono::Utc;

use crate::error::PluginErrorKind;

use super::*;

fn at(day: u32) -> chrono::DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, day, 9, 30, 0).unwrap()
}

fn evaluate(local: &str, remote: &str) -> UpdateStatus {
    UpdateStatus::evaluate(local, remote).expect("both versions are strict SemVer")
}

#[test]
fn newer_remote_is_an_available_update() {
    let status = evaluate("1.2.3", "1.3.0");

    assert_eq!(status.latest(), Some(&Version::new(1, 3, 0)));
    assert!(matches!(
        &status,
        UpdateStatus::UpdateAvailable { latest } if *latest == Version::new(1, 3, 0)
    ));
    assert!(status.is_actionable());
}

#[test]
fn equal_versions_are_up_to_date() {
    assert_eq!(evaluate("1.2.3", "1.2.3"), UpdateStatus::UpToDate);
    assert_eq!(evaluate("0.0.0", "0.0.0"), UpdateStatus::UpToDate);
    assert!(!UpdateStatus::UpToDate.is_actionable());
}

#[test]
fn newer_local_is_ahead_of_remote() {
    let status = evaluate("2.0.0", "1.9.9");

    assert_eq!(
        status,
        UpdateStatus::AheadOfRemote {
            local: Version::new(2, 0, 0)
        }
    );
    assert!(status.is_actionable());
}

#[test]
fn ordering_is_semver_not_lexicographic() {
    // "10.0.0" < "9.0.0" as strings; SemVer says the opposite.
    assert!(matches!(
        evaluate("9.0.0", "10.0.0"),
        UpdateStatus::UpdateAvailable { .. }
    ));
    // A prerelease sorts *below* its release.
    assert_eq!(
        evaluate("1.2.3-rc.1", "1.2.3"),
        UpdateStatus::UpdateAvailable {
            latest: Version::parse("1.2.3").unwrap()
        }
    );
    assert_eq!(
        evaluate("1.2.3", "1.2.3-rc.1"),
        UpdateStatus::AheadOfRemote {
            local: Version::new(1, 2, 3)
        }
    );
}

#[test]
fn build_metadata_does_not_create_an_update() {
    assert_eq!(evaluate("1.2.3+abc", "1.2.3+def"), UpdateStatus::UpToDate);
    assert_eq!(evaluate("1.2.3", "1.2.3+def"), UpdateStatus::UpToDate);
}

#[test]
fn malformed_versions_are_errors_never_updates() {
    for (local, remote) in [
        ("1.2", "1.3.0"),
        ("1.2.3.4", "1.3.0"),
        ("v1.2.3", "1.3.0"),
        ("", "1.3.0"),
        (" 1.2.3 ", "1.3.0"),
        ("1.2.3", "1.3"),
        ("1.2.3", "latest"),
    ] {
        let error = UpdateStatus::evaluate(local, remote)
            .expect_err(&format!("`{local}` vs `{remote}` must not parse"));
        assert_eq!(error.kind(), PluginErrorKind::InvalidVersion, "{error:?}");
        assert_eq!(error.code(), "plugin_invalid_version");
    }
}

#[test]
fn the_failing_side_is_named() {
    let local_error = UpdateStatus::evaluate("1.2", "1.3.0").unwrap_err();
    assert!(
        matches!(&local_error, PluginError::InvalidVersion { field, input, .. }
            if *field == "local" && input == "1.2"),
        "{local_error:?}"
    );

    let remote_error = UpdateStatus::evaluate("1.2.3", "1.3").unwrap_err();
    assert!(
        matches!(&remote_error, PluginError::InvalidVersion { field, input, .. }
            if *field == "remote" && input == "1.3"),
        "{remote_error:?}"
    );
}

#[test]
fn offline_carries_the_cache_timestamp() {
    let status = UpdateStatus::offline(at(2));

    assert_eq!(status, UpdateStatus::Offline { cached_at: at(2) });
    assert_eq!(status.title_key(), "plugin_status_offline");
    assert!(!status.is_actionable());
}

#[test]
fn every_state_has_a_stable_title_key() {
    assert_eq!(
        UpdateStatus::UpToDate.title_key(),
        "plugin_status_up_to_date"
    );
    assert_eq!(
        evaluate("1.0.0", "2.0.0").title_key(),
        "plugin_status_update_available"
    );
    assert_eq!(
        evaluate("2.0.0", "1.0.0").title_key(),
        "plugin_status_ahead_of_remote"
    );
}

#[test]
fn serialises_to_a_tagged_envelope_for_the_frontend() {
    let cases = [
        (UpdateStatus::UpToDate, r#"{"state":"upToDate"}"#),
        (
            evaluate("1.0.0", "2.0.0"),
            r#"{"state":"updateAvailable","latest":"2.0.0"}"#,
        ),
        (
            evaluate("2.0.0", "1.0.0"),
            r#"{"state":"aheadOfRemote","local":"2.0.0"}"#,
        ),
    ];

    for (status, expected) in cases {
        assert_eq!(serde_json::to_string(&status).unwrap(), expected);
        let round_tripped: UpdateStatus = serde_json::from_str(expected).unwrap();
        assert_eq!(round_tripped, status);
    }
}

#[test]
fn offline_envelope_round_trips() {
    let encoded = serde_json::to_string(&UpdateStatus::offline(at(2))).unwrap();
    assert_eq!(
        encoded,
        r#"{"state":"offline","cachedAt":"2026-12-02T09:30:00Z"}"#
    );
    assert_eq!(
        serde_json::from_str::<UpdateStatus>(&encoded).unwrap(),
        UpdateStatus::offline(at(2))
    );
}

#[test]
fn accessors_expose_only_the_present_version() {
    assert_eq!(UpdateStatus::UpToDate.latest(), None);
    assert_eq!(UpdateStatus::UpToDate.local(), None);
    assert_eq!(evaluate("1.0.0", "2.0.0").local(), None);
    assert_eq!(
        evaluate("2.0.0", "1.0.0").local(),
        Some(&Version::new(2, 0, 0))
    );
    assert_eq!(UpdateStatus::offline(at(1)).latest(), None);
}

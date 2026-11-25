use super::LocalState;
use crate::backend::infrastructure::system_browser::engine::BrowserEngine;
use crate::backend::infrastructure::system_browser::error::BrowserReadError;
use std::path::PathBuf;

const FIXTURE: &str = r#"{
  "os_crypt": { "encrypted_key": "RFBBUEkBAAAA0Iyd3wEV0RGMegDAT8KX6wEAAAB" },
  "profile": {
    "last_used": "Profile 1",
    "info_cache": {
      "Default": {
        "name": "Personal",
        "user_name": "personal@example.com",
        "avatar_icon": "chrome://theme/IDR_PROFILE_AVATAR_1"
      },
      "Profile 1": {
        "name": "Work",
        "account_info": [{ "email": "work@example.com" }],
        "gaia_name": "Work User",
        "avatar_icon": "chrome://theme/IDR_PROFILE_AVATAR_2"
      }
    }
  }
}"#;

fn temp_dir(label: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!(
        "assetiweave-browser-local-state-{label}-{}",
        uuid::Uuid::new_v4()
    ));
    std::fs::create_dir_all(&path).expect("create temp dir");
    path
}

#[test]
fn parses_every_profile_with_name_email_and_avatar() {
    let state = LocalState::parse(FIXTURE, BrowserEngine::Chrome).expect("parse");

    assert_eq!(state.profiles.len(), 2);
    assert_eq!(state.last_used_profile.as_deref(), Some("Profile 1"));

    let personal = state.profile("Default").expect("personal profile");
    assert_eq!(personal.profile_name, "Personal");
    assert_eq!(
        personal.account_email.as_deref(),
        Some("personal@example.com")
    );
    assert_eq!(
        personal.avatar_hint.as_deref(),
        Some("chrome://theme/IDR_PROFILE_AVATAR_1")
    );

    let work = state.profile("Profile 1").expect("work profile");
    assert_eq!(work.profile_name, "Work");
    assert_eq!(work.account_email.as_deref(), Some("work@example.com"));
}

#[test]
fn os_crypt_key_is_carried_separately_for_the_second_step() {
    let state = LocalState::parse(FIXTURE, BrowserEngine::Chrome).expect("parse");
    assert_eq!(
        state.encrypted_key(),
        Some("RFBBUEkBAAAA0Iyd3wEV0RGMegDAT8KX6wEAAAB")
    );
}

#[test]
fn metadata_only_parsing_drops_the_key_material() {
    let state = LocalState::parse_metadata(FIXTURE, BrowserEngine::Chrome).expect("parse");

    assert_eq!(state.encrypted_key(), None);
    // 普通元数据照常可用：第一步只放弃密钥材料。
    assert_eq!(state.profiles.len(), 2);
    assert_eq!(state.last_used_profile.as_deref(), Some("Profile 1"));
}

#[test]
fn account_info_email_wins_over_user_name() {
    let raw = r#"{
      "profile": {
        "info_cache": {
          "Default": {
            "name": "Work",
            "user_name": "legacy@example.com",
            "account_info": [{ "email": "canonical@example.com" }]
          }
        }
      }
    }"#;
    let state = LocalState::parse(raw, BrowserEngine::Edge).expect("parse");
    assert_eq!(
        state.profiles[0].account_email.as_deref(),
        Some("canonical@example.com")
    );
}

#[test]
fn non_email_identity_values_are_ignored() {
    let raw = r#"{
      "profile": {
        "info_cache": {
          "Default": { "name": "Local", "user_name": "Local User" }
        }
      }
    }"#;
    let state = LocalState::parse(raw, BrowserEngine::Chrome).expect("parse");
    assert_eq!(state.profiles[0].account_email, None);
}

#[test]
fn missing_profile_name_falls_back_to_the_directory_name() {
    let raw = r#"{
      "profile": { "info_cache": { "Profile 3": { "name": "   " } } }
    }"#;
    let state = LocalState::parse(raw, BrowserEngine::Chrome).expect("parse");
    assert_eq!(state.profiles[0].profile_name, "Profile 3");
}

#[test]
fn entries_with_path_like_identifiers_are_skipped() {
    let raw = r#"{
      "profile": {
        "info_cache": {
          "../escape": { "name": "Bad" },
          "Default": { "name": "Good" }
        }
      }
    }"#;
    let state = LocalState::parse(raw, BrowserEngine::Chrome).expect("parse");
    assert_eq!(state.profiles.len(), 1);
    assert_eq!(state.profiles[0].profile_id, "Default");
}

#[test]
fn invalid_json_reports_position_without_echoing_contents() {
    let error = LocalState::parse("{\"profile\": {", BrowserEngine::Chrome).expect_err("error");
    let message = error.to_string();

    assert_eq!(error.code(), "local_state_invalid");
    assert!(message.contains("line"), "message: {message}");
    assert!(!message.contains("profile"));
}

#[test]
fn missing_sections_are_reported_as_structured_errors() {
    let missing_profile = LocalState::parse("{}", BrowserEngine::Edge).expect_err("error");
    assert_eq!(missing_profile.code(), "local_state_invalid");

    let missing_cache =
        LocalState::parse(r#"{"profile":{}}"#, BrowserEngine::Edge).expect_err("error");
    assert_eq!(missing_cache.code(), "local_state_invalid");
}

#[test]
fn read_reports_missing_metadata_file_without_panicking() {
    let dir = temp_dir("missing");
    let error = LocalState::read_metadata(&dir.join("Local State"), BrowserEngine::Chrome)
        .expect_err("err");
    assert_eq!(error.code(), "local_state_unreadable");

    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn read_parses_metadata_from_disk() {
    let dir = temp_dir("disk");
    let path = dir.join("Local State");
    std::fs::write(&path, FIXTURE).expect("write fixture");

    let metadata = LocalState::read_metadata(&path, BrowserEngine::Chrome).expect("metadata");
    assert_eq!(metadata.profiles.len(), 2);
    assert_eq!(metadata.encrypted_key(), None);

    let importable = LocalState::read_for_import(&path, BrowserEngine::Chrome).expect("import");
    assert!(importable.encrypted_key().is_some());

    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn last_used_profile_with_invalid_identifier_is_dropped() {
    let raw = r#"{
      "profile": {
        "last_used": "../escape",
        "info_cache": { "Default": { "name": "Personal" } }
      }
    }"#;
    let state = LocalState::parse(raw, BrowserEngine::Chrome).expect("parse");
    assert_eq!(state.last_used_profile, None);
}

#[test]
fn unreadable_metadata_maps_permission_errors() {
    let error = super::map_io_error(
        std::io::Error::from(std::io::ErrorKind::PermissionDenied),
        BrowserEngine::Edge,
        &PathBuf::from("/tmp/Local State"),
    );
    assert_eq!(error, BrowserReadError::PermissionDenied);
}

#[test]
fn debug_output_redacts_the_os_crypt_key_material() {
    let state = LocalState::parse(FIXTURE, BrowserEngine::Chrome).expect("parse");
    let rendered = format!("{state:?}");

    assert!(!rendered.contains("RFBBUEkB"));
    assert!(rendered.contains("[redacted]"));
    assert!(rendered.contains("Personal"));
}

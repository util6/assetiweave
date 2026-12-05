use super::{BrowserCookieSnapshot, BrowserProfileTarget};
use crate::backend::infrastructure::system_browser::cookie::{BrowserCookie, CookieJar};
use crate::backend::infrastructure::system_browser::engine::BrowserEngine;
use crate::backend::infrastructure::system_browser::error::BrowserReadError;

#[test]
fn profile_target_accepts_real_chromium_profile_names() {
    for profile_id in ["Default", "Profile 1", "Profile 12", "工作区"] {
        let target = BrowserProfileTarget::new(BrowserEngine::Chrome, profile_id).expect("target");
        assert_eq!(target.profile_id(), profile_id);
        assert_eq!(target.engine(), BrowserEngine::Chrome);
        assert_eq!(target.to_string(), format!("chrome:{profile_id}"));
    }
}

#[test]
fn profile_target_rejects_path_traversal_and_separators() {
    for profile_id in [
        "",
        "  ",
        "..",
        ".",
        "../Default",
        "a/b",
        "a\\b",
        "C:Default",
        "a*b",
    ] {
        let result = BrowserProfileTarget::new(BrowserEngine::Edge, profile_id);
        assert_eq!(
            result,
            Err(BrowserReadError::InvalidProfileId),
            "profile_id: {profile_id}"
        );
    }
}

#[test]
fn profile_target_rejects_oversized_identifiers() {
    let oversized = "a".repeat(200);
    assert_eq!(
        BrowserProfileTarget::new(BrowserEngine::Chrome, oversized),
        Err(BrowserReadError::InvalidProfileId)
    );
}

#[test]
fn snapshot_debug_never_exposes_cookie_values() {
    let jar = CookieJar::new(vec![BrowserCookie::new(
        "sid",
        "do-not-log-me",
        "chatgpt.com",
        "/",
    )
    .expect("cookie")]);
    let snapshot = BrowserCookieSnapshot::new(BrowserEngine::Chrome, "Default", jar, 2);

    let rendered = format!("{snapshot:?}");
    assert!(!rendered.contains("do-not-log-me"));
    assert!(rendered.contains("Default"));
    assert!(rendered.contains("undecryptable"));
    assert_eq!(snapshot.expires_at(), None);
}

#[test]
fn snapshot_expiry_reflects_the_earliest_persistent_cookie() {
    use chrono::{TimeZone, Utc};

    let expiry = Utc.timestamp_opt(1_800_000_000, 0).single().expect("ts");
    let jar = CookieJar::new(vec![BrowserCookie::new("sid", "v", "chatgpt.com", "/")
        .expect("cookie")
        .with_expiry(Some(expiry))]);
    let snapshot = BrowserCookieSnapshot::new(BrowserEngine::Edge, "Profile 1", jar, 0);
    assert_eq!(snapshot.expires_at(), Some(expiry));
}

use super::*;
use crate::backend::infrastructure::browser_host::test_support::TestDir;

#[test]
fn each_account_gets_a_distinct_profile_directory() {
    let dir = TestDir::new("profile-layout");
    let layout = BrowserProfileLayout::new(dir.path());

    let first = layout.account_dir("account-a").expect("路径应合法");
    let second = layout.account_dir("account-b").expect("路径应合法");

    assert_ne!(first, second);
    assert!(first.starts_with(layout.root()));
    assert!(second.starts_with(layout.root()));
    assert_eq!(first.file_name().unwrap(), "account-a");
}

#[test]
fn ensure_account_dir_creates_directory_on_disk() {
    let dir = TestDir::new("profile-ensure");
    let layout = BrowserProfileLayout::new(dir.path());

    let created = layout.ensure_account_dir("acct-123").expect("应创建目录");

    assert!(created.is_dir());
    assert_eq!(created, dir.path().join("acct-123"));
}

#[test]
fn uuid_like_account_ids_are_accepted() {
    let id = uuid::Uuid::new_v4().to_string();
    assert_eq!(sanitize_account_segment(&id).unwrap(), id);
    assert_eq!(
        sanitize_account_segment("6f1c_9a.b-2").unwrap(),
        "6f1c_9a.b-2"
    );
}

#[test]
fn traversal_and_separator_segments_are_rejected() {
    for invalid in ["../escape", "a/b", "a\\b", ".", "..", "", "   ", "acct\nX"] {
        assert!(
            sanitize_account_segment(invalid).is_err(),
            "账号 ID {invalid:?} 必须被拒绝"
        );
    }
}

#[test]
fn oversized_account_id_is_rejected() {
    let long = "a".repeat(MAX_ACCOUNT_SEGMENT_LEN + 1);
    let error = sanitize_account_segment(&long).expect_err("超长账号 ID 必须被拒绝");
    assert_eq!(error.code(), "browser_profile_unavailable");
}

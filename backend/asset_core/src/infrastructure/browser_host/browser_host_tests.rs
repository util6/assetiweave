use super::*;

#[test]
fn default_profiles_root_lives_under_web_profiles() {
    let root = default_profiles_root();
    assert_eq!(
        root.file_name().and_then(|name| name.to_str()),
        Some("web-profiles")
    );
}

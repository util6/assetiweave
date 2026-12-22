use super::*;

#[test]
fn accepts_portable_stream_ids() {
    for valid in [
        "codex-live",
        "claude-code-live",
        "chatgpt-web-export",
        "gemini-web-export",
        "qwen-web-export",
        "provider-account:inst-1",
        "chatgpt-web-acc-123",
    ] {
        assert!(
            validate_portable_stream_id(valid).is_ok(),
            "expected {valid:?} to be accepted"
        );
    }
}

#[test]
fn rejects_host_paths_slugified_paths_and_usernames() {
    for invalid in [
        "",
        "   ",
        "chatgpt web",
        "/Users/alice/chats",
        "C:\\Users\\alice\\chats",
        "C:chats",
        "file:///Users/alice/chats",
        "~/.assetiweave/harvesters/chatgpt-web",
        "chatgpt-web-users-alice-assetiweave-harvesters-chatgpt-web",
        LEGACY_POLLUTED_CHATGPT_WEB_SOURCE_ID,
        "users-alice-export",
        "home-bob-export",
        "web-home-bob-export",
        "web-var-folders-tmp",
        "web-appdata-roaming",
        "web-local-temp-foo",
        "web-private-tmp-foo",
        "foo..bar",
    ] {
        assert!(
            validate_portable_stream_id(invalid).is_err(),
            "expected {invalid:?} to be rejected"
        );
    }
}

#[test]
fn rejects_os_username_segment_for_supplied_usernames() {
    let mid = "chatgpt-web-alice-export";
    let tail = "chatgpt-web-alice";
    assert!(validate_portable_stream_id_with_os_usernames(mid, &["alice"]).is_err());
    assert!(validate_portable_stream_id_with_os_usernames(tail, &["alice"]).is_err());
    assert!(validate_portable_stream_id_with_os_usernames(mid, &[]).is_ok());
    assert!(validate_portable_stream_id_with_os_usernames(mid, &["root"]).is_ok());
}

#[test]
fn normalizes_only_polluted_chatgpt_web_source_ids() {
    assert_eq!(
        normalize_polluted_chatgpt_web_source_id(
            "chatgpt-web",
            LEGACY_POLLUTED_CHATGPT_WEB_SOURCE_ID
        ),
        Some(CANONICAL_CHATGPT_WEB_EXPORT_SOURCE_ID)
    );
    assert_eq!(
        normalize_polluted_chatgpt_web_source_id("chatgpt-web", "chatgpt-web-users-bob-chats"),
        Some(CANONICAL_CHATGPT_WEB_EXPORT_SOURCE_ID)
    );
    assert_eq!(
        normalize_polluted_chatgpt_web_source_id("chatgpt-web", "chatgpt-web-export"),
        None
    );
    assert_eq!(
        normalize_polluted_chatgpt_web_source_id("gemini-web", "gemini-web-users-bob-chats"),
        None
    );
}

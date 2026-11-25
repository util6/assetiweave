use super::BrowserEngine;

#[test]
fn engine_slugs_and_display_names_are_stable() {
    assert_eq!(BrowserEngine::Chrome.as_str(), "chrome");
    assert_eq!(BrowserEngine::Edge.as_str(), "edge");
    assert_eq!(BrowserEngine::Chrome.display_name(), "Google Chrome");
    assert_eq!(BrowserEngine::Edge.display_name(), "Microsoft Edge");
    assert_eq!(BrowserEngine::ALL.len(), 2);
}

#[test]
fn engine_parses_tolerant_identifiers() {
    for (input, expected) in [
        ("chrome", BrowserEngine::Chrome),
        ("  Chrome ", BrowserEngine::Chrome),
        ("google-chrome", BrowserEngine::Chrome),
        ("Google Chrome", BrowserEngine::Chrome),
        ("edge", BrowserEngine::Edge),
        ("Microsoft Edge", BrowserEngine::Edge),
        ("msedge", BrowserEngine::Edge),
    ] {
        assert_eq!(
            BrowserEngine::parse(input),
            Some(expected),
            "input: {input}"
        );
    }
}

#[test]
fn engine_rejects_unsupported_browsers() {
    for input in ["", "safari", "firefox", "brave", "arc", "unknown"] {
        assert_eq!(BrowserEngine::parse(input), None, "input: {input}");
    }
}

#[test]
fn engine_exposes_platform_safe_storage_names() {
    assert_eq!(
        BrowserEngine::Chrome.safe_storage_service(),
        "Chrome Safe Storage"
    );
    assert_eq!(
        BrowserEngine::Edge.safe_storage_service(),
        "Microsoft Edge Safe Storage"
    );
    assert_eq!(BrowserEngine::Chrome.safe_storage_account(), "Chrome");
    assert_eq!(BrowserEngine::Edge.safe_storage_account(), "Microsoft Edge");
}

#[test]
fn engine_serializes_as_snake_case_slug() {
    let encoded = serde_json::to_string(&BrowserEngine::Edge).expect("serialize");
    assert_eq!(encoded, "\"edge\"");
    let decoded: BrowserEngine = serde_json::from_str("\"chrome\"").expect("deserialize");
    assert_eq!(decoded, BrowserEngine::Chrome);
}

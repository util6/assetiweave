use super::*;

#[test]
fn accepts_chrome_extension_ids() {
    assert!(is_valid_extension_origin(
        "chrome-extension://abcdefghijklmnopabcdefghijklmnop"
    ));
}

#[test]
fn rejects_chrome_extension_ids_with_wrong_length_or_alphabet() {
    assert!(!is_valid_extension_origin("chrome-extension://abc"));
    assert!(!is_valid_extension_origin(
        "chrome-extension://abcdefghijklmnopabcdefghijklmnoq"
    ));
    assert!(!is_valid_extension_origin(
        "chrome-extension://ABCDEFGHIJKLMNOPABCDEFGHIJKLMNOP"
    ));
}

#[test]
fn accepts_mozilla_extension_uuids() {
    assert!(is_valid_extension_origin(
        "moz-extension://6c7c1f0e-4a2b-4c3d-9e5f-0a1b2c3d4e5f"
    ));
}

#[test]
fn rejects_malformed_origins() {
    assert!(!is_valid_extension_origin("https://example.com"));
    assert!(!is_valid_extension_origin("moz-extension://not-a-uuid"));
    assert!(!is_valid_extension_origin(
        "moz-extension://6c7c1f0e4a2b4c3d9e5f0a1b2c3d4e5f"
    ));
    assert!(!is_valid_extension_origin(
        "chrome-extension://abcdefghijklmnopabcdefghijklmnop/"
    ));
    assert!(!is_valid_extension_origin(""));
}

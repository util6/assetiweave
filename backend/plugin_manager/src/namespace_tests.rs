use super::*;

#[test]
fn accepts_branded_namespace() {
    assert!(validate_namespace("com.assetiweave.conversation-adapter").is_ok());
}

#[test]
fn accepts_legacy_github_namespace() {
    assert!(validate_namespace("io.github.util6.claude_code").is_ok());
}

#[test]
fn rejects_parent_directory_traversal() {
    assert!(validate_namespace("..").is_err());
    assert!(validate_namespace("../etc").is_err());
    assert!(validate_namespace("io..github").is_ok());
}

#[test]
fn rejects_current_directory_reference() {
    assert!(validate_namespace(".").is_err());
}

#[test]
fn rejects_path_separators() {
    assert!(validate_namespace("foo/bar").is_err());
    assert!(validate_namespace("foo\\bar").is_err());
}

#[test]
fn rejects_uppercase_and_spaces() {
    assert!(validate_namespace("Com.Assetiweave").is_err());
    assert!(validate_namespace("two words").is_err());
}

#[test]
fn rejects_empty_namespace() {
    assert!(validate_namespace("").is_err());
    assert!(validate_namespace("   ").is_err());
}

#[test]
fn rejects_namespace_without_alphanumeric_edges() {
    assert!(validate_namespace(".hidden").is_err());
    assert!(validate_namespace("trailing.").is_err());
    assert!(validate_namespace("-leading").is_err());
}

#[test]
fn rejects_overlong_namespace() {
    assert!(validate_namespace(&"a".repeat(129)).is_err());
    assert!(validate_namespace(&"a".repeat(128)).is_ok());
}

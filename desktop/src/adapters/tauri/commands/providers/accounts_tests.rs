use super::*;

#[test]
fn blank_text_fields_collapse_to_unset() {
    assert_eq!(clean_text(None), None);
    assert_eq!(clean_text(Some("   ".to_string())), None);
    assert_eq!(
        clean_text(Some("  Codex Work ".to_string())),
        Some("Codex Work".to_string())
    );
}

#[test]
fn a_blank_directory_collapses_to_unset_instead_of_an_empty_anchor() {
    assert!(clean_path(None).expect("none").is_none());
    assert!(clean_path(Some("  ".to_string())).expect("blank").is_none());
    assert_eq!(
        clean_path(Some("@local-data/provider-accounts/codex/work".to_string()))
            .expect("anchor")
            .map(|path| path.as_str().to_string()),
        Some("@local-data/provider-accounts/codex/work".to_string())
    );
}

#[test]
fn the_layout_token_is_parsed_and_a_retired_one_is_refused() {
    assert_eq!(
        parse_layout("native_primary").expect("native"),
        StorageLayout::NativePrimary
    );
    assert_eq!(
        parse_layout(" auth_overlay ").expect("overlay"),
        StorageLayout::AuthOverlay
    );
    assert_eq!(
        parse_layout("isolated_data").expect("isolated"),
        StorageLayout::IsolatedData
    );

    let error = parse_layout("t3_isolated").expect_err("the retired token must be refused");
    assert!(
        error.to_string().contains("unknown storage layout"),
        "unexpected error: {error}"
    );
}

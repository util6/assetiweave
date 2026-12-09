use super::*;

fn catalog_row() -> BrandIconCatalogEntry {
    BrandIconCatalogEntry {
        brand_key: "claude".to_string(),
        display_name: "Claude Code".to_string(),
        aliases: vec!["claude-code".to_string()],
        accent_color: Some("#d97757".to_string()),
        legacy_icon: "C".to_string(),
        svg_content: "<svg/>".to_string(),
        source: BrandIconSource::Builtin,
        source_url: None,
        content_hash: "hash".to_string(),
        updated_at: "2026-12-09T00:00:00Z".to_string(),
    }
}

fn override_row() -> BrandIconOverride {
    BrandIconOverride {
        tenant_id: "default".to_string(),
        brand_key: "claude".to_string(),
        display_icon: Some("CC".to_string()),
        svg_content: Some("<svg id=\"custom\"/>".to_string()),
        accent_color: Some("#00ff00".to_string()),
        updated_at: "2026-12-09T01:00:00Z".to_string(),
    }
}

#[test]
fn normalize_brand_key_matches_the_cross_end_contract() {
    assert_eq!(normalize_brand_key("  Claude_Code "), "claude-code");
    assert_eq!(normalize_brand_key("OPEN_CODE"), "open-code");
    assert_eq!(normalize_brand_key("workbuddy"), "workbuddy");
}

#[test]
fn monogram_takes_one_or_two_uppercase_characters() {
    assert_eq!(monogram_for("Claude Code"), "CL");
    assert_eq!(monogram_for("Goose"), "GO");
    assert_eq!(monogram_for("Q"), "Q");
    assert_eq!(monogram_for("  "), "?");
}

#[test]
fn catalog_only_merge_keeps_the_catalog_layer() {
    let entry = merge_brand_icon("Claude", Some(&catalog_row()), None);

    assert_eq!(entry.brand_key, "claude");
    assert_eq!(entry.display_name, "Claude Code");
    assert_eq!(entry.aliases, vec!["claude-code".to_string()]);
    assert_eq!(entry.accent_color.as_deref(), Some("#d97757"));
    assert_eq!(entry.legacy_icon, "C");
    assert_eq!(entry.svg_content, "<svg/>");
    assert_eq!(entry.source, BrandIconSource::Builtin);
    assert!(!entry.customized);
}

#[test]
fn override_wins_over_every_catalog_field() {
    let entry = merge_brand_icon("claude", Some(&catalog_row()), Some(&override_row()));

    assert_eq!(entry.svg_content, "<svg id=\"custom\"/>");
    assert_eq!(entry.accent_color.as_deref(), Some("#00ff00"));
    assert_eq!(entry.legacy_icon, "CC");
    assert_eq!(entry.source, BrandIconSource::User);
    assert!(entry.customized);
    assert_eq!(entry.display_name, "Claude Code");
    assert_eq!(entry.updated_at, "2026-12-09T01:00:00Z");
}

#[test]
fn override_only_key_still_appears_as_a_user_entry() {
    let entry = merge_brand_icon("Custom_Agent", None, Some(&override_row()));

    assert_eq!(entry.brand_key, "custom-agent");
    assert_eq!(entry.display_name, "custom-agent");
    assert!(entry.aliases.is_empty());
    assert_eq!(entry.source, BrandIconSource::User);
    assert!(entry.customized);
    assert_eq!(entry.svg_content, "<svg id=\"custom\"/>");
}

#[test]
fn empty_override_svg_falls_back_to_the_catalog_layer() {
    let mut row = override_row();
    row.svg_content = Some("   ".to_string());
    let entry = merge_brand_icon("claude", Some(&catalog_row()), Some(&row));

    assert_eq!(entry.svg_content, "<svg/>");
    assert!(entry.customized, "the override row still exists");
}

#[test]
fn source_identifiers_round_trip_through_the_wire_contract() {
    for source in [
        BrandIconSource::Builtin,
        BrandIconSource::Remote,
        BrandIconSource::AcpMarket,
        BrandIconSource::User,
    ] {
        assert_eq!(BrandIconSource::parse(source.as_str()), Some(source));
    }
    assert_eq!(BrandIconSource::parse("nope"), None);
    let json = serde_json::to_string(&BrandIconSource::AcpMarket).expect("serialize");
    assert_eq!(json, "\"acp_market\"");
}

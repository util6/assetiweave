use super::*;

#[test]
fn generation_skill_frontmatter_normalizes_bom_crlf_and_lone_cr() {
    let fixtures = [
        "\u{feff}---\r\nname: gen\r\ndescription: Generation skill\r\n---\r\n# Body\r\n",
        "---\rname: gen\rdescription: Generation skill\r---\r# Body",
        "\u{feff}---\r\nname: gen\ndescription: Generation skill\r---\n# Body",
    ];
    for fixture in fixtures {
        assert!(
            validate_generation_skill_frontmatter_text(fixture).is_ok(),
            "mixed line endings should validate: {fixture:?}"
        );
    }
    assert!(
        validate_generation_skill_frontmatter_text("\u{feff}---\r\nname: gen\r\n---\r\n# Body")
            .is_err(),
        "missing description must still be rejected"
    );
}

use super::*;

#[test]
fn slugify_instance_id_derives_provider_instance_grammar() {
    assert_eq!(slugify_instance_id("My Custom ACP"), "custom-my-custom-acp");

    let from_digits = slugify_instance_id("1123");
    assert!(from_digits.starts_with("custom-"));
    assert!(from_digits.len() <= 64);

    for name in ["My Custom ACP", "1123", "   ", "!!!@@@", "本地自研 ACP"] {
        let slug = slugify_instance_id(name);
        assert!(
            slug.chars()
                .next()
                .is_some_and(|ch| ch.is_ascii_alphabetic()),
            "slug must start with a letter: {slug}"
        );
        assert!(
            slug.chars()
                .all(|ch| ch.is_ascii_alphanumeric() || ch == '-' || ch == '_'),
            "slug must satisfy ProviderInstanceId grammar: {slug}"
        );
        assert!(
            ProviderInstanceId::parse(&slug).is_ok(),
            "slug must parse as a ProviderInstanceId: {slug}"
        );
    }
}

#[test]
fn distinct_non_ascii_names_do_not_collide_on_slug() {
    let first = slugify_instance_id("本地自研工具甲");
    let second = slugify_instance_id("本地自研工具乙");
    assert!(first.starts_with("custom-acp-"), "{first}");
    assert!(second.starts_with("custom-acp-"), "{second}");
    assert_ne!(first, second);
    assert!(ProviderInstanceId::parse(&first).is_ok());
    assert!(ProviderInstanceId::parse(&second).is_ok());
}

#[test]
fn suffixed_instance_id_respects_length_limit() {
    let long_base = format!("custom-{}", "a".repeat(57));
    let disambiguated = suffixed_instance_id(&long_base, 12);
    assert!(disambiguated.len() <= 64);
    assert!(disambiguated.ends_with("-12"));
    assert!(ProviderInstanceId::parse(&disambiguated).is_ok());
}

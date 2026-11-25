use super::*;

fn canonical(raw: &str) -> String {
    canonical_base_model(raw).unwrap_or_else(|| panic!("expected canonical base for {raw:?}"))
}

#[test]
fn paren_thinking_suffixes_collapse_to_one_base() {
    for variant in [
        "Gemini 4 Neon (High)",
        "Gemini 4 Neon (Medium)",
        "Gemini 4 Neon (Low)",
        "Gemini 4 Neon (Minimal)",
        "Gemini 4 Neon (XHigh)",
        "Gemini 4 Neon (Thinking)",
        "Gemini 4 Neon (Reasoning)",
        "Gemini 4 Neon (Fast)",
        "Gemini 4 Neon (Default)",
        "Gemini 4 Neon (Effort: High)",
        "Gemini 4 Neon (Thinking: High)",
    ] {
        assert_eq!(canonical(variant), "gemini-4-neon", "variant {variant:?}");
    }
}

#[test]
fn hyphen_thinking_suffixes_collapse_to_one_base() {
    for variant in [
        "gemini-4-neon-high",
        "gemini-4-neon-medium",
        "gemini-4-neon-med",
        "gemini-4-neon-low",
        "gemini-4-neon-minimal",
        "gemini-4-neon-min",
        "gemini-4-neon-xhigh",
        "gemini-4-neon-extra-high",
        "gemini-4-neon-thinking",
        "gemini-4-neon-think",
        "gemini-4-neon-reasoning",
    ] {
        assert_eq!(canonical(variant), "gemini-4-neon", "variant {variant:?}");
    }
}

#[test]
fn chained_structural_suffixes_are_stripped_in_a_loop() {
    assert_eq!(canonical("gemini-3.8-flash-tail-free"), "gemini-3.8-flash");
    assert_eq!(canonical("gemini-3.8-flash-n (High)"), "gemini-3.8-flash");
    assert_eq!(canonical("gemini-4-neon-xhigh-20250219"), "gemini-4-neon");
    assert_eq!(canonical("gemini-4-neon:batch"), "gemini-4-neon");
    assert_eq!(canonical("gemini-4-neon-free"), "gemini-4-neon");
}

#[test]
fn gateway_prefixes_resolve_to_the_real_tail_segment() {
    assert_eq!(canonical("models/gemini-4-neon"), "gemini-4-neon");
    assert_eq!(
        canonical("openrouter/anthropic/claude-3-7-sonnet"),
        "claude-3-7-sonnet"
    );
    assert_eq!(
        canonical("  OpenRouter/Google/Gemini-4-Neon-High  "),
        "gemini-4-neon"
    );
}

#[test]
fn date_and_numeric_version_stamps_are_stripped() {
    assert_eq!(canonical("claude-3-5-sonnet-20250219"), "claude-3-5-sonnet");
    assert_eq!(
        canonical("claude-3-5-sonnet-2024-08-06"),
        "claude-3-5-sonnet"
    );
    assert_eq!(canonical("gemini-4-neon-001"), "gemini-4-neon");
}

#[test]
fn vendor_hyphen_style_is_normalized() {
    assert_eq!(canonical("glm5"), "glm-5");
    assert_eq!(canonical("glm5.2"), "glm-5.2");
    assert_eq!(canonical("qwen3"), "qwen-3");
    assert_eq!(canonical("qwen2.5-coder"), "qwen-2.5-coder");
}

#[test]
fn established_family_names_keep_their_distinctive_tail() {
    // `-chat` / `-turbo` / `-max` are price-neutral only on multi-segment ids; a
    // vendor-plus-version id such as `deepseek-chat` / `gpt-3.5-turbo` / `qwen-max`
    // must not collapse into a bare vendor token.
    assert_eq!(canonical("deepseek-chat"), "deepseek-chat");
    assert_eq!(canonical("gpt-3.5-turbo"), "gpt-3.5-turbo");
    assert_eq!(canonical("qwen-max"), "qwen-max");
    assert_eq!(canonical("qwen3-max"), "qwen-3-max");
    assert_eq!(canonical("gemini-4-neon-chat"), "gemini-4-neon");
}

#[test]
fn whitespace_and_duplicate_hyphens_are_collapsed() {
    assert_eq!(canonical("Gemini   4   Neon"), "gemini-4-neon");
    assert_eq!(canonical("gemini--4--neon"), "gemini-4-neon");
}

#[test]
fn dirty_text_is_never_merged() {
    for dirty in [
        r#"model "gpt-4o""#,
        "model 'gpt-4o'",
        "{gpt-4o}",
        "gpt-4o\nextra",
        "https://openrouter.ai/api/v1/gpt-4o",
        &"a".repeat(97),
    ] {
        assert!(
            canonical_base_model(dirty).is_none(),
            "expected no canonical base for {dirty:?}"
        );
    }
    assert!(canonical_base_model("   ").is_none());
}

#[test]
fn canonicalization_is_idempotent() {
    for raw in [
        "Gemini 4 Neon (XHigh)",
        "gemini-3.8-flash-tail-free",
        "openrouter/anthropic/claude-3-7-sonnet-20250219",
        "glm5",
        "qwen3-max",
    ] {
        let once = canonical(raw);
        assert_eq!(canonical(&once), once, "not idempotent for {raw:?}");
    }
}

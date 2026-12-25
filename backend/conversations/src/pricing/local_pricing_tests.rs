use super::*;

fn row(base: &str, provider: &str) -> LocalPricingRow {
    LocalPricingRow {
        base_model_id: base.to_string(),
        provider: provider.to_string(),
        ..Default::default()
    }
}

fn usd_api(mut row: LocalPricingRow, input: f64, output: f64) -> LocalPricingRow {
    row.api_raw_currency = Some("USD".to_string());
    row.api_raw_input_per_million = Some(input);
    row.api_raw_cache_read_per_million = Some(input * 0.1);
    row.api_raw_cache_write_per_million = Some(input);
    row.api_raw_reasoning_per_million = Some(output);
    row.api_raw_output_per_million = Some(output);
    row
}

fn custom_cny(mut row: LocalPricingRow, input: f64, output: f64) -> LocalPricingRow {
    row.custom_currency = Some("CNY".to_string());
    row.custom_input_per_million = Some(input);
    row.custom_cache_read_per_million = Some(0.0);
    row.custom_cache_write_per_million = Some(0.0);
    row.custom_reasoning_per_million = Some(output);
    row.custom_output_per_million = Some(output);
    row
}

fn custom_usd(mut row: LocalPricingRow, input: f64, output: f64) -> LocalPricingRow {
    row.custom_currency = Some("USD".to_string());
    row.custom_input_per_million = Some(input);
    row.custom_cache_read_per_million = Some(input * 0.1);
    row.custom_cache_write_per_million = Some(input);
    row.custom_reasoning_per_million = Some(output);
    row.custom_output_per_million = Some(output);
    row
}

fn rebind(raw: &str, target: &str) -> LocalBindingRule {
    LocalBindingRule {
        raw_model_norm: normalize_raw_model(raw),
        action: LocalBindingAction::Rebind(target.to_string()),
    }
}

fn ignore(raw: &str) -> LocalBindingRule {
    LocalBindingRule {
        raw_model_norm: normalize_raw_model(raw),
        action: LocalBindingAction::Ignore,
    }
}

fn auto(raw: &str, target: Option<&str>) -> LocalBindingRule {
    LocalBindingRule {
        raw_model_norm: normalize_raw_model(raw),
        action: LocalBindingAction::Auto(target.map(str::to_string)),
    }
}

#[test]
fn ignored_binding_wins_even_for_dirty_names() {
    let resolver = LocalPricingResolver::new(
        7.0,
        vec![usd_api(row("gpt-4o", "openai"), 2.5, 10.0)],
        vec![ignore("Weird \"quoted\" {model}")],
    );
    let custom = resolver
        .resolve_custom("Weird \"quoted\" {model}")
        .expect("ignored models still resolve on custom track");
    assert_eq!(custom.match_source, MatchSource::Ignored);
    assert_eq!(custom.prices, EffectivePrices::default());

    let api = resolver
        .resolve_api("openai", "Weird \"quoted\" {model}")
        .expect("ignored models still resolve on api track");
    assert_eq!(api.match_source, MatchSource::Ignored);
    assert_eq!(api.prices, EffectivePrices::default());
}

#[test]
fn manual_rebind_reads_target_custom_and_api_tracks_independently() {
    let mut target = usd_api(row("claude-3-5-sonnet", "anthropic"), 3.0, 15.0);
    target = custom_cny(target, 5.0, 6.0);
    let resolver = LocalPricingResolver::new(
        7.0,
        vec![target],
        vec![rebind("my-proxy-model", "claude-3-5-sonnet")],
    );

    let custom = resolver
        .resolve_custom("my-proxy-model")
        .expect("rebound model resolves custom track");
    assert_eq!(custom.match_source, MatchSource::ManualRebind);
    assert_eq!(custom.base_model_id.as_deref(), Some("claude-3-5-sonnet"));
    assert!(custom.is_custom);
    assert!((custom.prices.input_per_million - 5.0).abs() < 1e-9);
    assert!((custom.prices.output_per_million - 6.0).abs() < 1e-9);

    let api = resolver
        .resolve_api("proxy", "my-proxy-model")
        .expect("rebound model resolves api track");
    assert_eq!(api.match_source, MatchSource::ManualRebind);
    assert_eq!(api.base_model_id.as_deref(), Some("claude-3-5-sonnet"));
    assert!(!api.is_custom);
    assert!((api.prices.input_per_million - 21.0).abs() < 1e-9);
    assert!((api.prices.output_per_million - 105.0).abs() < 1e-9);
}

#[test]
fn manual_rebind_falls_back_to_bundled_target_on_api_track_only() {
    let resolver = LocalPricingResolver::new(7.0, vec![], vec![rebind("my-gpt", "gpt-4o")]);
    assert!(
        resolver.resolve_custom("my-gpt").is_none(),
        "custom track must not fall back to bundled api price"
    );
    let api = resolver
        .resolve_api("openai", "my-gpt")
        .expect("bundled target resolves on api track");
    assert_eq!(api.match_source, MatchSource::ManualRebind);
    assert_eq!(api.base_model_id.as_deref(), Some("gpt-4o"));
    // bundled gpt-4o input is 2.5 USD -> 17.5 CNY at rate 7.0
    assert!((api.prices.input_per_million - 17.5).abs() < 1e-6);
}

#[test]
fn custom_zero_is_explicit_free_and_does_not_mask_api_track() {
    let mut free = usd_api(row("free-model", "custom"), 2.0, 8.0);
    free = custom_cny(free, 0.0, 0.0);
    let resolver = LocalPricingResolver::new(7.0, vec![free], vec![]);

    let custom = resolver
        .resolve_custom("free-model")
        .expect("explicit free custom model resolves");
    assert_eq!(custom.match_source, MatchSource::UserOverride);
    assert!(custom.is_custom);
    assert_eq!(custom.prices, EffectivePrices::default());
    let usage = TokenUsage {
        input: 1_000_000,
        output: 1_000_000,
        ..Default::default()
    };
    assert_eq!(custom.prices.cost_cny(&usage), 0.0);

    let api = resolver
        .resolve_api("custom", "free-model")
        .expect("api track remains independent");
    assert!(!api.is_custom);
    assert!((api.prices.cost_cny(&usage) - 70.0).abs() < 1e-6);
}

#[test]
fn exchange_rate_drives_usd_on_both_tracks_and_leaves_cny_unchanged() {
    let mut usd_model = usd_api(row("dual-usd", "openai"), 2.0, 10.0);
    usd_model = custom_usd(usd_model, 1.0, 5.0);

    let mut cny_api = row("dual-cny", "deepseek");
    cny_api.api_raw_currency = Some("CNY".to_string());
    cny_api.api_raw_input_per_million = Some(1.0);
    cny_api.api_raw_output_per_million = Some(2.0);
    cny_api = custom_cny(cny_api, 0.5, 1.5);

    let rows = vec![usd_model, cny_api];
    let at_7 = LocalPricingResolver::new(7.0, rows.clone(), vec![]);
    let at_8 = LocalPricingResolver::new(8.0, rows, vec![]);

    let u_custom_7 = at_7.resolve_custom("dual-usd").unwrap();
    let u_custom_8 = at_8.resolve_custom("dual-usd").unwrap();
    assert!((u_custom_7.prices.input_per_million - 7.0).abs() < 1e-9);
    assert!((u_custom_8.prices.input_per_million - 8.0).abs() < 1e-9);
    assert_eq!(u_custom_7.raw_currency.as_deref(), Some("USD"));
    assert_eq!(u_custom_7.raw_input_per_million, Some(1.0));

    let u_api_7 = at_7.resolve_api("openai", "dual-usd").unwrap();
    let u_api_8 = at_8.resolve_api("openai", "dual-usd").unwrap();
    assert!((u_api_7.prices.input_per_million - 14.0).abs() < 1e-9);
    assert!((u_api_8.prices.input_per_million - 16.0).abs() < 1e-9);
    assert_eq!(u_api_7.raw_currency.as_deref(), Some("USD"));

    let c_custom_7 = at_7.resolve_custom("dual-cny").unwrap();
    let c_custom_8 = at_8.resolve_custom("dual-cny").unwrap();
    assert!((c_custom_7.prices.input_per_million - 0.5).abs() < 1e-9);
    assert!((c_custom_8.prices.input_per_million - 0.5).abs() < 1e-9);

    let c_api_7 = at_7.resolve_api("deepseek", "dual-cny").unwrap();
    let c_api_8 = at_8.resolve_api("deepseek", "dual-cny").unwrap();
    assert!((c_api_7.prices.input_per_million - 1.0).abs() < 1e-9);
    assert!((c_api_8.prices.input_per_million - 1.0).abs() < 1e-9);
}

#[test]
fn bundled_seed_is_read_only_api_fallback() {
    let resolver = LocalPricingResolver::new(7.0, vec![], vec![]);
    assert!(resolver.resolve_custom("claude-3-5-sonnet").is_none());
    let resolved = resolver
        .resolve_api("anthropic", "claude-3-5-sonnet")
        .expect("bundled resolves on api track");
    assert_eq!(resolved.match_source, MatchSource::AutoMatched);
    assert!((resolved.prices.input_per_million - 21.0).abs() < 1e-6);
    assert!(resolved.raw_prices.is_some());
}

#[test]
fn unpriced_models_still_merge_into_their_canonical_base() {
    let resolver = LocalPricingResolver::new(7.0, vec![], vec![]);
    for raw in [
        "Brand New Model (High)",
        "brand-new-model-xhigh",
        "brand-new-model",
    ] {
        assert_eq!(
            resolver.resolve_base_model_id(raw).as_deref(),
            Some("brand-new-model")
        );
        assert!(resolver.resolve_custom(raw).is_none());
        assert!(resolver.resolve_api("acme", raw).is_none());
    }
}

#[test]
fn dirty_text_without_a_binding_stays_unmatched() {
    let resolver = LocalPricingResolver::new(7.0, vec![], vec![]);
    assert!(resolver.resolve_custom(r#"model "quoted" {x}"#).is_none());
    assert!(resolver
        .resolve_api("acme", r#"model "quoted" {x}"#)
        .is_none());
}

#[test]
fn remote_reference_exact_match_wins() {
    let entries = vec![RemoteReferenceEntry {
        base_model_id: "gpt-4o".to_string(),
        provider: "openai".to_string(),
        raw_currency: "USD".to_string(),
        raw_input_per_million: 2.5,
        raw_output_per_million: 10.0,
        ..Default::default()
    }];
    let (base, entry) = match_remote_reference(&entries, "openai", "openai/gpt-4o").unwrap();
    assert_eq!(base, "gpt-4o");
    assert!((entry.raw_input_per_million - 2.5).abs() < 1e-9);
}

#[test]
fn remote_reference_prefers_first_party_over_third_party_gateways() {
    let entries = vec![
        RemoteReferenceEntry {
            base_model_id: "claude-sonnet-4-6".to_string(),
            provider: "coralbricks".to_string(),
            raw_currency: "USD".to_string(),
            raw_input_per_million: 99.0,
            raw_output_per_million: 199.0,
            ..Default::default()
        },
        RemoteReferenceEntry {
            base_model_id: "claude-sonnet-4-6".to_string(),
            provider: "vercel_ai_gateway".to_string(),
            raw_currency: "USD".to_string(),
            raw_input_per_million: 50.0,
            raw_output_per_million: 100.0,
            ..Default::default()
        },
        RemoteReferenceEntry {
            base_model_id: "claude-sonnet-4-6".to_string(),
            provider: "perplexity".to_string(),
            raw_currency: "USD".to_string(),
            raw_input_per_million: 40.0,
            raw_output_per_million: 80.0,
            ..Default::default()
        },
        RemoteReferenceEntry {
            base_model_id: "claude-sonnet-4-6".to_string(),
            provider: "deepinfra".to_string(),
            raw_currency: "USD".to_string(),
            raw_input_per_million: 20.0,
            raw_output_per_million: 40.0,
            ..Default::default()
        },
        RemoteReferenceEntry {
            base_model_id: "claude-sonnet-4-6".to_string(),
            provider: "anthropic".to_string(),
            raw_currency: "USD".to_string(),
            raw_input_per_million: 3.0,
            raw_output_per_million: 15.0,
            ..Default::default()
        },
    ];
    // Even if a polluted gateway hint is passed, first-party anthropic wins deterministically.
    let (base, entry) =
        match_remote_reference(&entries, "coralbricks", "claude-sonnet-4-6").unwrap();
    assert_eq!(base, "claude-sonnet-4-6");
    assert_eq!(entry.provider, "anthropic");
    assert!((entry.raw_input_per_million - 3.0).abs() < 1e-9);
}

#[test]
fn remote_reference_reverse_dates_newest_key() {
    let entries = vec![
        RemoteReferenceEntry {
            base_model_id: "claude-3-5-sonnet-20241022".to_string(),
            provider: "anthropic".to_string(),
            raw_currency: "USD".to_string(),
            raw_input_per_million: 3.0,
            raw_output_per_million: 15.0,
            ..Default::default()
        },
        RemoteReferenceEntry {
            base_model_id: "claude-3-5-sonnet-20250219".to_string(),
            provider: "anthropic".to_string(),
            raw_currency: "USD".to_string(),
            raw_input_per_million: 3.5,
            raw_output_per_million: 16.0,
            ..Default::default()
        },
    ];
    let (base, entry) = match_remote_reference(&entries, "anthropic", "claude-3-5-sonnet").unwrap();
    assert_eq!(base, "claude-3-5-sonnet");
    assert_eq!(entry.base_model_id, "claude-3-5-sonnet-20250219");
    assert!((entry.raw_input_per_million - 3.5).abs() < 1e-9);
}

#[test]
fn remote_reference_skips_zero_price_and_dirty_targets() {
    let entries = vec![RemoteReferenceEntry {
        base_model_id: "gpt-4o".to_string(),
        raw_currency: "USD".to_string(),
        ..Default::default()
    }];
    assert!(match_remote_reference(&entries, "openai", "gpt-4o").is_none());
    assert!(match_remote_reference(&entries, "openai", "   ").is_none());
}

#[test]
fn canonical_base_is_shared_by_paren_and_hyphen_thinking_variants() {
    let resolver = LocalPricingResolver::new(
        7.0,
        vec![usd_api(row("gemini-4-neon", "google"), 2.0, 8.0)],
        vec![],
    );
    for raw in [
        "Gemini 4 Neon (High)",
        "Gemini 4 Neon (XHigh)",
        "gemini-4-neon-high",
        "gemini-4-neon-xhigh",
    ] {
        let resolved = resolver
            .resolve_api("google", raw)
            .unwrap_or_else(|| panic!("{raw:?} should resolve"));
        assert_eq!(
            resolved.base_model_id.as_deref(),
            Some("gemini-4-neon"),
            "raw {raw:?}"
        );
        assert_eq!(resolved.match_source, MatchSource::AutoMatched);
        assert!((resolved.prices.input_per_million - 14.0).abs() < 1e-9);
    }
}

#[test]
fn canonical_rebind_single_hop_inheritance_and_conflict_handling() {
    let mut target_a = usd_api(row("target-alpha", "openai"), 2.0, 8.0);
    target_a.tag_ids = vec!["tag_a".to_string()];
    let target_b = usd_api(row("target-beta", "openai"), 5.0, 20.0);

    // Unambiguous sibling rebind: `gemini-4-neon-high` -> `target-alpha`.
    let resolver = LocalPricingResolver::new(
        7.0,
        vec![target_a.clone(), target_b.clone()],
        vec![
            rebind("gemini-4-neon-high", "target-alpha"),
            ignore("gemini-4-neon-low"),
            auto("gemini-4-neon-medium", Some("gemini-4-neon")),
        ],
    );

    // Direct rebind stays ManualRebind.
    let (_, direct_src, _) = resolver.resolve_raw_binding("gemini-4-neon-high");
    assert_eq!(direct_src, Some(MatchSource::ManualRebind));
    assert_eq!(
        resolver
            .resolve_base_model_id("gemini-4-neon-high")
            .as_deref(),
        Some("target-alpha")
    );

    // Sibling variants inherit `target-alpha` single-hop and stay AutoMatched.
    for sibling in [
        "gemini-4-neon-xhigh",
        "Gemini 4 Neon (XHigh)",
        "gemini-4-neon-medium",
    ] {
        let (base, src, ignored) = resolver.resolve_raw_binding(sibling);
        assert!(!ignored, "{sibling}");
        assert_eq!(base.as_deref(), Some("target-alpha"), "{sibling}");
        assert_eq!(src, Some(MatchSource::AutoMatched), "{sibling}");
        assert_eq!(resolver.resolve_tag_ids(sibling), &["tag_a".to_string()]);
    }

    // Exact Ignore always wins over sibling canonical rebind.
    let (base, src, ignored) = resolver.resolve_raw_binding("gemini-4-neon-low");
    assert!(ignored);
    assert_eq!(base, None);
    assert_eq!(src, Some(MatchSource::Ignored));

    // Conflicting rebinds under the same canonical base mark inheritance Ambiguous.
    let conflicting = LocalPricingResolver::new(
        7.0,
        vec![target_a, target_b],
        vec![
            rebind("gemini-4-neon-high", "target-alpha"),
            rebind("gemini-4-neon-xhigh", "target-beta"),
        ],
    );
    let (base, src, _) = conflicting.resolve_raw_binding("gemini-4-neon-medium");
    assert_eq!(base.as_deref(), Some("gemini-4-neon"));
    assert_eq!(src, Some(MatchSource::AutoMatched));
}

#[test]
fn identity_merge_is_not_hijacked_by_non_canonical_pricing_rows() {
    let resolver = LocalPricingResolver::new(
        7.0,
        vec![
            usd_api(row("Gemini 4 Neon (High)", "google"), 9.0, 9.0),
            usd_api(row("gemini-4-neon-high", "google"), 8.0, 8.0),
        ],
        vec![],
    );
    for raw in ["Gemini 4 Neon (XHigh)", "gemini-4-neon-xhigh"] {
        assert_eq!(
            resolver.resolve_base_model_id(raw).as_deref(),
            Some("gemini-4-neon")
        );
        assert!(resolver.resolve_api("google", raw).is_none());
        assert!(resolver.resolve_custom(raw).is_none());
    }
}

#[test]
fn auto_binding_targets_drive_stage_two_lookup() {
    let resolver = LocalPricingResolver::new(
        7.0,
        vec![usd_api(row("gpt-4o", "openai"), 2.5, 10.0)],
        vec![auto("my-gateway-model", Some("gpt-4o"))],
    );
    let resolved = resolver
        .resolve_api("proxy", "my-gateway-model")
        .expect("auto binding resolves");
    assert_eq!(resolved.base_model_id.as_deref(), Some("gpt-4o"));
    assert_eq!(resolved.match_source, MatchSource::AutoMatched);
    assert!((resolved.prices.input_per_million - 17.5).abs() < 1e-9);
}

#[test]
fn auto_binding_without_target_is_left_unmerged() {
    let resolver = LocalPricingResolver::new(7.0, vec![], vec![auto("dirty-model", None)]);
    assert!(resolver.resolve_api("proxy", "dirty-model").is_none());
    assert!(resolver.resolve_custom("dirty-model").is_none());
}

#[test]
fn explicit_bindings_outrank_canonical_merging() {
    let resolver = LocalPricingResolver::new(
        7.0,
        vec![
            usd_api(row("gemini-4-neon", "google"), 1.0, 1.0),
            usd_api(row("claude-3-5-sonnet", "anthropic"), 3.0, 15.0),
        ],
        vec![
            ignore("gemini-4-neon-low"),
            rebind("gemini-4-neon-high", "claude-3-5-sonnet"),
        ],
    );

    let ignored = resolver
        .resolve_api("google", "gemini-4-neon-low")
        .expect("ignore still resolves");
    assert_eq!(ignored.match_source, MatchSource::Ignored);
    assert!(ignored.base_model_id.is_none());

    let rebound = resolver
        .resolve_api("google", "gemini-4-neon-high")
        .expect("rebind resolves");
    assert_eq!(rebound.match_source, MatchSource::ManualRebind);
    assert_eq!(rebound.base_model_id.as_deref(), Some("claude-3-5-sonnet"));
    assert!((rebound.prices.input_per_million - 21.0).abs() < 1e-9);
}

#[test]
fn stage_two_only_prices_the_canonical_base_not_the_raw_name() {
    let resolver = LocalPricingResolver::new(
        7.0,
        vec![
            usd_api(row("gpt-4o", "openai"), 2.5, 10.0),
            usd_api(row("gpt-4o-tail", "openai"), 100.0, 100.0),
        ],
        vec![],
    );
    let resolved = resolver
        .resolve_api("openai", "gpt-4o-tail")
        .expect("merged");
    assert_eq!(resolved.base_model_id.as_deref(), Some("gpt-4o"));
    assert!((resolved.prices.input_per_million - 17.5).abs() < 1e-9);
}

#[test]
fn resolve_base_model_id_and_tags_preserve_bundled_pricing_and_ignore_dirty_or_ignored() {
    let mut tagged_bundled = row("claude-3-5-sonnet", "anthropic");
    tagged_bundled.tag_ids = vec!["tag_plan".to_string()];

    let mut tagged_unpriced = row("brand-new-model", "acme");
    tagged_unpriced.tag_ids = vec!["tag_exec".to_string()];

    assert!(!tagged_bundled.is_effective());
    assert!(!tagged_unpriced.is_effective());

    let resolver = LocalPricingResolver::new(
        7.0,
        vec![tagged_bundled, tagged_unpriced],
        vec![
            ignore("ignored-sonnet"),
            rebind("custom-alias", "claude-3-5-sonnet"),
            auto("dirty-raw", None),
            auto("mapped-raw", Some("brand-new-model")),
        ],
    );

    assert_eq!(resolver.resolve_base_model_id("   "), None);
    assert_eq!(resolver.resolve_base_model_id("ignored-sonnet"), None);
    assert_eq!(resolver.resolve_base_model_id("dirty-raw"), None);
    assert_eq!(resolver.resolve_base_model_id(r#"bad "raw" {x}"#), None);
    assert_eq!(
        resolver.resolve_base_model_id("custom-alias").as_deref(),
        Some("claude-3-5-sonnet")
    );
    assert_eq!(
        resolver.resolve_base_model_id("mapped-raw").as_deref(),
        Some("brand-new-model")
    );
    assert_eq!(
        resolver
            .resolve_base_model_id("claude-3-5-sonnet-20250219")
            .as_deref(),
        Some("claude-3-5-sonnet")
    );
    assert_eq!(
        resolver
            .resolve_base_model_id("Claude 3.5 Sonnet (High)")
            .as_deref(),
        Some("claude-3.5-sonnet")
    );

    assert_eq!(
        resolver.resolve_tag_ids("claude-3-5-sonnet-20250219"),
        &["tag_plan".to_string()]
    );
    assert_eq!(
        resolver.resolve_tag_ids("custom-alias"),
        &["tag_plan".to_string()]
    );
    assert_eq!(
        resolver.resolve_tag_ids("mapped-raw"),
        &["tag_exec".to_string()]
    );
    assert!(resolver.resolve_tag_ids("ignored-sonnet").is_empty());
    assert!(resolver.resolve_tag_ids("dirty-raw").is_empty());

    let bundled_resolved = resolver
        .resolve_api("anthropic", "claude-3-5-sonnet")
        .expect("bundled fallback still works");
    assert!(!bundled_resolved.is_custom);
    assert!((bundled_resolved.prices.input_per_million - 21.0).abs() < 1e-6);
    assert!(resolver.resolve_custom("claude-3-5-sonnet").is_none());
    assert!(resolver.resolve_api("acme", "brand-new-model").is_none());
}

use super::*;

fn row(base: &str, provider: &str) -> LocalPricingRow {
    LocalPricingRow {
        base_model_id: base.to_string(),
        provider: provider.to_string(),
        ..Default::default()
    }
}

fn usd_ref(mut row: LocalPricingRow, input: f64, output: f64) -> LocalPricingRow {
    row.ref_raw_currency = Some("USD".to_string());
    row.ref_raw_input_per_million = Some(input);
    row.ref_raw_cache_read_per_million = Some(input * 0.1);
    row.ref_raw_cache_write_per_million = Some(input);
    row.ref_raw_reasoning_per_million = Some(output);
    row.ref_raw_output_per_million = Some(output);
    row
}

fn locked(mut row: LocalPricingRow, input: f64, output: f64) -> LocalPricingRow {
    row.price_locked = true;
    row.override_input_per_million = Some(input);
    row.override_cache_read_per_million = Some(0.0);
    row.override_cache_write_per_million = Some(0.0);
    row.override_reasoning_per_million = Some(output);
    row.override_output_per_million = Some(output);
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
        vec![usd_ref(row("gpt-4o", "openai"), 2.5, 10.0)],
        vec![ignore("Weird \"quoted\" {model}")],
    );
    let resolved = resolver
        .resolve("openai", "Weird \"quoted\" {model}")
        .expect("ignored models still resolve");
    assert_eq!(resolved.match_source, MatchSource::Ignored);
    assert_eq!(resolved.prices, EffectivePrices::default());
}

#[test]
fn manual_rebind_prefers_target_locked_price() {
    let resolver = LocalPricingResolver::new(
        7.0,
        vec![locked(row("claude-3-5-sonnet", "anthropic"), 5.0, 6.0)],
        vec![rebind("my-proxy-model", "claude-3-5-sonnet")],
    );
    let resolved = resolver
        .resolve("proxy", "my-proxy-model")
        .expect("rebound model resolves");
    assert_eq!(resolved.match_source, MatchSource::ManualRebind);
    assert_eq!(resolved.base_model_id.as_deref(), Some("claude-3-5-sonnet"));
    assert!(resolved.price_locked);
    assert!((resolved.prices.input_per_million - 5.0).abs() < 1e-9);
    assert!((resolved.prices.output_per_million - 6.0).abs() < 1e-9);
}

#[test]
fn manual_rebind_falls_back_to_bundled_target() {
    let resolver = LocalPricingResolver::new(7.0, vec![], vec![rebind("my-gpt", "gpt-4o")]);
    let resolved = resolver
        .resolve("openai", "my-gpt")
        .expect("bundled target resolves");
    assert_eq!(resolved.match_source, MatchSource::ManualRebind);
    assert_eq!(resolved.base_model_id.as_deref(), Some("gpt-4o"));
    // bundled gpt-4o input is 2.5 USD → 17.5 CNY at rate 7.0
    assert!((resolved.prices.input_per_million - 17.5).abs() < 1e-6);
}

#[test]
fn user_override_keeps_locked_zero_as_free() {
    let resolver = LocalPricingResolver::new(
        7.0,
        vec![locked(row("free-model", "custom"), 0.0, 0.0)],
        vec![],
    );
    let resolved = resolver
        .resolve("custom", "free-model")
        .expect("locked free model resolves");
    assert_eq!(resolved.match_source, MatchSource::UserOverride);
    assert!(resolved.price_locked);
    assert_eq!(resolved.prices, EffectivePrices::default());
    let estimate = resolver
        .estimate_cost(
            "custom",
            "free-model",
            &TokenUsage {
                input: 1_000_000,
                output: 1_000_000,
                ..Default::default()
            },
        )
        .expect("free model still costed");
    assert_eq!(estimate.cost_cny, 0.0);
    assert_eq!(estimate.match_source, Some(MatchSource::UserOverride));
}

#[test]
fn auto_matched_reference_converts_usd_with_live_rate() {
    let rows = vec![usd_ref(row("claude-3-7-sonnet", "anthropic"), 3.0, 15.0)];
    let at_7 = LocalPricingResolver::new(7.0, rows.clone(), vec![]);
    let at_7_5 = LocalPricingResolver::new(7.5, rows, vec![]);

    let resolved = at_7
        .resolve("anthropic", "claude-3-7-sonnet")
        .expect("reference resolves");
    assert_eq!(resolved.match_source, MatchSource::AutoMatched);
    assert!(!resolved.price_locked);
    assert!((resolved.prices.input_per_million - 21.0).abs() < 1e-9);
    assert_eq!(resolved.raw_currency.as_deref(), Some("USD"));

    let resolved = at_7_5
        .resolve("anthropic", "claude-3-7-sonnet-20250219")
        .expect("dated variant resolves");
    assert!((resolved.prices.input_per_million - 22.5).abs() < 1e-9);
}

#[test]
fn cny_reference_is_not_multiplied() {
    let mut r = row("deepseek-chat", "deepseek");
    r.ref_raw_currency = Some("CNY".to_string());
    r.ref_raw_input_per_million = Some(1.0);
    r.ref_raw_output_per_million = Some(2.0);
    let resolver = LocalPricingResolver::new(7.0, vec![r], vec![]);
    let resolved = resolver
        .resolve("deepseek", "deepseek-chat")
        .expect("cny reference resolves");
    assert!((resolved.prices.input_per_million - 1.0).abs() < 1e-9);
    assert!((resolved.prices.output_per_million - 2.0).abs() < 1e-9);
}

#[test]
fn bundled_seed_is_read_only_fallback() {
    let resolver = LocalPricingResolver::new(7.0, vec![], vec![]);
    let resolved = resolver
        .resolve("anthropic", "claude-3-5-sonnet")
        .expect("bundled resolves");
    assert_eq!(resolved.match_source, MatchSource::AutoMatched);
    assert!((resolved.prices.input_per_million - 21.0).abs() < 1e-6);
}

#[test]
fn unpriced_models_still_merge_into_their_canonical_base() {
    let resolver = LocalPricingResolver::new(7.0, vec![], vec![]);
    for raw in [
        "Brand New Model (High)",
        "brand-new-model-xhigh",
        "brand-new-model",
    ] {
        let resolved = resolver
            .resolve("acme", raw)
            .unwrap_or_else(|| panic!("expected {raw:?} to merge"));
        assert_eq!(resolved.base_model_id.as_deref(), Some("brand-new-model"));
        assert_eq!(resolved.match_source, MatchSource::AutoMatched);
        assert!(!resolved.price_locked);
        assert_eq!(resolved.prices, EffectivePrices::default());
        assert!(!resolved.prices.has_price());
    }
}

#[test]
fn dirty_text_without_a_binding_stays_unmatched() {
    let resolver = LocalPricingResolver::new(7.0, vec![], vec![]);
    assert!(resolver.resolve("acme", r#"model "quoted" {x}"#).is_none());
    assert!(resolver
        .estimate_cost("acme", r#"model "quoted" {x}"#, &TokenUsage::default())
        .is_none());
}

#[test]
fn estimate_cost_uses_per_component_prices() {
    let resolver = LocalPricingResolver::new(
        7.0,
        vec![usd_ref(row("gpt-4o", "openai"), 2.5, 10.0)],
        vec![],
    );
    let estimate = resolver
        .estimate_cost(
            "openai",
            "gpt-4o",
            &TokenUsage {
                input: 1_000_000,
                output: 1_000_000,
                ..Default::default()
            },
        )
        .expect("cost estimate");
    // input 2.5*7=17.5, output 10*7=70
    assert!((estimate.cost_cny - 87.5).abs() < 1e-6);
    assert_eq!(estimate.base_model_id.as_deref(), Some("gpt-4o"));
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
        vec![usd_ref(row("gemini-4-neon", "google"), 2.0, 8.0)],
        vec![],
    );
    for raw in [
        "Gemini 4 Neon (High)",
        "Gemini 4 Neon (XHigh)",
        "gemini-4-neon-high",
        "gemini-4-neon-xhigh",
    ] {
        let resolved = resolver
            .resolve("google", raw)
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
fn identity_merge_is_not_hijacked_by_non_canonical_pricing_rows() {
    // A display-name row in `local_model_pricing` must never become the merge base.
    let resolver = LocalPricingResolver::new(
        7.0,
        vec![
            usd_ref(row("Gemini 4 Neon (High)", "google"), 9.0, 9.0),
            usd_ref(row("gemini-4-neon-high", "google"), 8.0, 8.0),
        ],
        vec![],
    );
    for raw in ["Gemini 4 Neon (XHigh)", "gemini-4-neon-xhigh"] {
        let resolved = resolver.resolve("google", raw).expect("merged");
        assert_eq!(resolved.base_model_id.as_deref(), Some("gemini-4-neon"));
        // No canonical row exists, so the display-name rows must not supply a price.
        assert_eq!(resolved.prices, EffectivePrices::default());
        assert!(!resolved.price_locked);
    }
}

#[test]
fn auto_binding_targets_drive_stage_two_lookup() {
    let resolver = LocalPricingResolver::new(
        7.0,
        vec![usd_ref(row("gpt-4o", "openai"), 2.5, 10.0)],
        vec![auto("my-gateway-model", Some("gpt-4o"))],
    );
    let resolved = resolver
        .resolve("proxy", "my-gateway-model")
        .expect("auto binding resolves");
    assert_eq!(resolved.base_model_id.as_deref(), Some("gpt-4o"));
    assert_eq!(resolved.match_source, MatchSource::AutoMatched);
    assert!((resolved.prices.input_per_million - 17.5).abs() < 1e-9);
}

#[test]
fn auto_binding_without_target_is_left_unmerged() {
    let resolver = LocalPricingResolver::new(7.0, vec![], vec![auto("dirty-model", None)]);
    assert!(resolver.resolve("proxy", "dirty-model").is_none());
}

#[test]
fn explicit_bindings_outrank_canonical_merging() {
    let resolver = LocalPricingResolver::new(
        7.0,
        vec![
            usd_ref(row("gemini-4-neon", "google"), 1.0, 1.0),
            usd_ref(row("claude-3-5-sonnet", "anthropic"), 3.0, 15.0),
        ],
        vec![
            ignore("gemini-4-neon-low"),
            rebind("gemini-4-neon-high", "claude-3-5-sonnet"),
        ],
    );

    let ignored = resolver
        .resolve("google", "gemini-4-neon-low")
        .expect("ignore still resolves");
    assert_eq!(ignored.match_source, MatchSource::Ignored);
    assert!(ignored.base_model_id.is_none());

    let rebound = resolver
        .resolve("google", "gemini-4-neon-high")
        .expect("rebind resolves");
    assert_eq!(rebound.match_source, MatchSource::ManualRebind);
    assert_eq!(rebound.base_model_id.as_deref(), Some("claude-3-5-sonnet"));
    assert!((rebound.prices.input_per_million - 21.0).abs() < 1e-9);
}

#[test]
fn stage_two_only_prices_the_canonical_base_not_the_raw_name() {
    // `gpt-4o-tail` and `gpt-4o` share a base, but only the canonical row is priced.
    let resolver = LocalPricingResolver::new(
        7.0,
        vec![
            usd_ref(row("gpt-4o", "openai"), 2.5, 10.0),
            usd_ref(row("gpt-4o-tail", "openai"), 100.0, 100.0),
        ],
        vec![],
    );
    let resolved = resolver.resolve("openai", "gpt-4o-tail").expect("merged");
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

    // 打标的无价行绝不能阻断内置 bundled 价回落，也不会被误判为锁定免费
    let bundled_resolved = resolver
        .resolve("anthropic", "claude-3-5-sonnet")
        .expect("bundled fallback still works");
    assert!(!bundled_resolved.price_locked);
    assert!((bundled_resolved.prices.input_per_million - 21.0).abs() < 1e-6);

    let unpriced_resolved = resolver
        .resolve("acme", "brand-new-model")
        .expect("unpriced base still resolves as auto");
    assert!(!unpriced_resolved.price_locked);
    assert_eq!(unpriced_resolved.prices, EffectivePrices::default());
}

#[test]
fn resolve_reference_ignores_locked_override_and_preserves_identity_rules() {
    let mut gpt_row = usd_ref(row("gpt-4o", "openai"), 2.5, 10.0);
    gpt_row = locked(gpt_row, 0.0, 0.0);

    let custom_only = locked(row("custom-only", "custom"), 12.0, 24.0);
    let bundled_locked = locked(row("claude-3-5-sonnet", "anthropic"), 1.0, 2.0);

    let resolver = LocalPricingResolver::new(
        7.0,
        vec![gpt_row, custom_only, bundled_locked],
        vec![
            rebind("my-proxy", "gpt-4o"),
            ignore("ignored-model"),
            auto("dirty-raw", None),
        ],
    );

    // 1. 锁价 ¥0 的模型，resolve 走覆写，resolve_reference 回到 ref_raw_*（2.5 USD * 7.0 = 17.5 CNY）
    let effective = resolver.resolve("openai", "gpt-4o").expect("effective");
    assert!(effective.price_locked);
    assert_eq!(effective.match_source, MatchSource::UserOverride);
    assert_eq!(effective.prices.input_per_million, 0.0);

    let reference = resolver
        .resolve_reference("openai", "gpt-4o")
        .expect("reference");
    assert!(!reference.price_locked);
    assert_eq!(reference.match_source, MatchSource::AutoMatched);
    assert!((reference.prices.input_per_million - 17.5).abs() < 1e-9);
    assert!((reference.prices.output_per_million - 70.0).abs() < 1e-9);

    // 2. 手动改绑仍沿用目标底座，同时读取目标底座的 API 参考价
    let rebound_ref = resolver
        .resolve_reference("proxy", "my-proxy")
        .expect("rebound reference");
    assert!(!rebound_ref.price_locked);
    assert_eq!(rebound_ref.match_source, MatchSource::ManualRebind);
    assert_eq!(rebound_ref.base_model_id.as_deref(), Some("gpt-4o"));
    assert!((rebound_ref.prices.input_per_million - 17.5).abs() < 1e-9);

    // 3. 本地锁价行无 ref_raw_* 但内置目录存在时，resolve_reference 回退到 bundled
    let bundled_ref = resolver
        .resolve_reference("anthropic", "claude-3-5-sonnet")
        .expect("bundled reference fallback");
    assert!(!bundled_ref.price_locked);
    assert!((bundled_ref.prices.input_per_million - 21.0).abs() < 1e-6);

    // 4. 纯手动锁价且无 ref_raw_*、无 bundled 时，resolve_reference 返回无价
    let custom_ref = resolver
        .resolve_reference("custom", "custom-only")
        .expect("custom unpriced reference");
    assert!(!custom_ref.price_locked);
    assert_eq!(custom_ref.prices, EffectivePrices::default());

    // 5. ignore / dirty 语义与 resolve 一致
    let ignored_ref = resolver
        .resolve_reference("openai", "ignored-model")
        .expect("ignored");
    assert_eq!(ignored_ref.match_source, MatchSource::Ignored);
    assert!(resolver.resolve_reference("openai", "dirty-raw").is_none());
}

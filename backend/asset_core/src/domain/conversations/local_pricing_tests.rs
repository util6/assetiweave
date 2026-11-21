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
fn unmatched_returns_none() {
    let resolver = LocalPricingResolver::new(7.0, vec![], vec![]);
    assert!(resolver
        .resolve("acme", "totally-unknown-model-xyz-999")
        .is_none());
    assert!(resolver
        .estimate_cost(
            "acme",
            "totally-unknown-model-xyz-999",
            &TokenUsage::default()
        )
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

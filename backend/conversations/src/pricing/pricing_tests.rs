use super::*;

#[test]
fn test_bundled_catalog_parses_successfully() {
    let catalog = PriceCatalog::bundled();
    assert!(!catalog.catalog_version.is_empty());
    assert!(!catalog.models.is_empty());
    assert_eq!(catalog.usd_to_cny_rate, 7.25);
    // All models in the active catalog must be normalized to CNY
    for model in &catalog.models {
        assert_eq!(model.currency, "CNY");
    }
}

#[test]
fn test_gemini_37_flash_pricing_converted_to_cny() {
    let rate = 7.0;
    let catalog = PriceCatalog::bundled_with_rate(rate);
    let calc = catalog
        .calculate_cost(
            "google",
            "gemini-3.7-flash",
            1_000_000, // input: 0.10 USD * 7.0 = 0.70 CNY
            0,
            0,
            0,
            1_000_000, // output: 0.40 USD * 7.0 = 2.80 CNY
        )
        .expect("should match gemini-3.7-flash");

    assert_eq!(calc.currency, "CNY");
    assert_eq!(calc.catalog_version, "2026-09-01");
    // total: 0.70 + 2.80 = 3.50 CNY
    assert!((calc.estimated_cost - 3.50).abs() < 1e-4);
}

#[test]
fn test_cny_pricing_deepseek_retains_native_cny() {
    let catalog = PriceCatalog::bundled_with_rate(7.25);
    let calc = catalog
        .calculate_cost("deepseek", "deepseek-chat", 1_000_000, 0, 0, 0, 1_000_000)
        .expect("should match deepseek-chat");
    assert_eq!(calc.currency, "CNY");
    // input 1.0 CNY + output 2.0 CNY = 3.0 CNY (unaffected by USD rate)
    assert_eq!(calc.estimated_cost, 3.00);
}

#[test]
fn test_date_suffixed_model_matches_base() {
    let catalog = PriceCatalog::bundled();
    // claude-3-7-sonnet-20250219 should match claude-3-7-sonnet*
    let calc = catalog.calculate_cost(
        "anthropic",
        "claude-3-7-sonnet-20250219",
        1_000_000,
        0,
        0,
        0,
        0,
    );
    assert!(calc.is_some());
    assert_eq!(calc.as_ref().unwrap().currency, "CNY");
    // input is 3.0 USD * 7.25 = 21.75 CNY
    assert!((calc.unwrap().estimated_cost - 21.75).abs() < 1e-4);

    // gpt-4o-2024-08-06 should match gpt-4o*
    let gpt_calc = catalog.calculate_cost("openai", "gpt-4o-2024-08-06", 1_000_000, 0, 0, 0, 0);
    assert!(gpt_calc.is_some());
}

#[test]
fn test_gateway_prefix_and_alias_matching() {
    let catalog = PriceCatalog::bundled();
    // openrouter/anthropic/claude-3-5-sonnet should match
    let calc1 = catalog.calculate_cost(
        "openrouter",
        "openrouter/anthropic/claude-3-5-sonnet",
        1_000_000,
        0,
        0,
        0,
        0,
    );
    assert!(calc1.is_some());

    // chatgpt-4o-latest or gpt-4o-latest should match gpt-4o
    let calc2 = catalog.calculate_cost("openai", "gpt-4o-latest", 1_000_000, 0, 0, 0, 0);
    assert!(calc2.is_some());

    // models/gemini-2.0-flash should match gemini-2.0-flash
    let calc3 = catalog.calculate_cost("google", "models/gemini-2.0-flash", 1_000_000, 0, 0, 0, 0);
    assert!(calc3.is_some());
}

#[test]
fn test_unknown_model_returns_none() {
    let catalog = PriceCatalog::bundled();
    let calc = catalog.calculate_cost("custom", "my-nonexistent-private-llm", 1000, 0, 0, 0, 1000);
    assert!(calc.is_none());
}

#[test]
fn test_real_world_user_models_matching() {
    let catalog = PriceCatalog::bundled();

    // 1. Google Gemini 3.8 / 2.5
    assert!(catalog.find_model("google", "gemini-3.8-flash").is_some());
    assert!(catalog.find_model("google", "gemini-3.8-flash-n").is_some());
    assert!(catalog.find_model("google", "gemini-2.5-pro").is_some());

    // 2. OpenAI Luna / Sol / Astra
    assert!(catalog.find_model("openai", "gpt-5.6-luna").is_some());
    assert!(catalog.find_model("openai", "gpt-5.6-sol").is_some());
    assert!(catalog.find_model("openai", "gpt-6-luna").is_some());
    assert!(catalog.find_model("openai", "gpt-6-sol").is_some());
    assert!(catalog.find_model("openai", "gpt-6-astra").is_some());

    // 3. Domestic models (Kimi, Hunyuan, Mimo, MiniMax, GLM, Ling)
    assert!(catalog.find_model("moonshot", "kimi-k3-1").is_some());
    assert!(catalog.find_model("tencent", "hy4-preview-f").is_some());
    assert!(catalog.find_model("tencent", "hy3-free").is_some());
    assert!(catalog.find_model("xiaomi", "mimo-v2.5-free").is_some());
    assert!(catalog.find_model("minimax", "minimax-m2.5-free").is_some());
    assert!(catalog.find_model("minimax", "minimax-m2.1-free").is_some());
    assert!(catalog.find_model("modelscope", "ZhipuAI/GLM-5").is_some());
    assert!(catalog.find_model("nvidia", "z-ai/glm5").is_some());
    assert!(catalog.find_model("nvidia", "z-ai/glm-5.3-flash").is_some());
    assert!(catalog.find_model("ling", "ling-2.6-flash-free").is_some());
    assert!(catalog.find_model("qwen", "qwen3.6-plus-free").is_some());
    assert!(catalog.find_model("google", "gemini-default").is_some());

    // Check pricing calculation
    let luna_calc = catalog
        .calculate_cost("openai", "gpt-5.6-luna", 1_000_000, 0, 0, 0, 1_000_000)
        .expect("luna cost");
    assert_eq!(luna_calc.currency, "CNY");
    // input: 0.20 USD * 7.25 = 1.45 CNY; output: 1.20 USD * 7.25 = 8.70 CNY; sum = 10.15 CNY
    assert!((luna_calc.estimated_cost - 10.15).abs() < 1e-4);

    // mimo-v2.5-free and mimo-v2.6-flash-free strips -free to mimo-v2.5 and uses genuine model pricing even under opencode provider
    let mimo_calc = catalog
        .calculate_cost("opencode", "mimo-v2.5-free", 1_000_000, 0, 0, 0, 1_000_000)
        .expect("mimo cost");
    assert_eq!(mimo_calc.currency, "CNY");
    assert!((mimo_calc.estimated_cost - 2.85).abs() < 1e-4);

    let mimo_flash_calc = catalog
        .calculate_cost(
            "opencode",
            "mimo-v2.6-flash-free",
            1_000_000,
            0,
            0,
            0,
            1_000_000,
        )
        .expect("mimo flash cost");
    assert_eq!(mimo_flash_calc.currency, "CNY");
    // input: 0.20 CNY; output: 0.40 CNY; sum = 0.60 CNY
    assert!((mimo_flash_calc.estimated_cost - 0.60).abs() < 1e-4);

    // ZhipuAI/GLM-5 strips vendor prefix and matches GLM-5
    let glm_calc = catalog
        .calculate_cost("modelscope", "ZhipuAI/GLM-5", 1_000_000, 0, 0, 0, 1_000_000)
        .expect("glm cost");
    assert_eq!(glm_calc.currency, "CNY");
    // input: 4.0 CNY; output: 12.0 CNY; sum = 16.0 CNY
    assert!((glm_calc.estimated_cost - 16.00).abs() < 1e-4);
}

#[test]
fn test_find_model_ignores_zero_priced_entries() {
    let zero_entry = ModelPriceEntry {
        provider: "xiaomi".to_string(),
        model_patterns: vec!["mimo-v2.5-free".to_string()],
        currency: "CNY".to_string(),
        input_per_million: 0.0,
        cache_read_per_million: 0.0,
        cache_write_per_million: 0.0,
        reasoning_per_million: 0.0,
        output_per_million: 0.0,
        raw_currency: Some("USD".to_string()),
        raw_input_per_million: Some(0.0),
        raw_output_per_million: Some(0.0),
        ..Default::default()
    };
    let real_entry = ModelPriceEntry {
        provider: "xiaomi".to_string(),
        model_patterns: vec!["mimo-v2.5*".to_string()],
        currency: "CNY".to_string(),
        input_per_million: 0.95,
        cache_read_per_million: 0.20,
        cache_write_per_million: 0.95,
        reasoning_per_million: 1.90,
        output_per_million: 1.90,
        raw_currency: Some("CNY".to_string()),
        raw_input_per_million: Some(0.95),
        raw_output_per_million: Some(1.90),
        ..Default::default()
    };

    let catalog = PriceCatalog::new(
        "test".to_string(),
        "".to_string(),
        7.25,
        vec![zero_entry, real_entry],
    );

    let found = catalog
        .find_model("opencode", "mimo-v2.5-free")
        .expect("must find non-zero entry");
    assert!(found.input_per_million > 0.0);
    assert_eq!(found.input_per_million, 0.95);
}

#[test]
fn test_dirty_model_name_guard_blocks_candidates_and_matching() {
    let dirty_samples = [
        r#"model "gpt-4o""#,
        "model 'gpt-4o'",
        "{gpt-4o}",
        "gpt-4o}",
        "gpt-4o\nextra",
        "gpt-4o\rextra",
        "https://openrouter.ai/api/v1/gpt-4o",
        "http://localhost:11434/v1",
        &"a".repeat(97),
        "one two three four five six seven eight nine",
    ];

    for sample in dirty_samples {
        assert!(
            is_dirty_model_name(sample),
            "expected dirty for sample: {sample:?}"
        );
        assert!(
            PriceCatalog::candidate_model_names(sample).is_empty(),
            "expected empty candidates for dirty sample: {sample:?}"
        );
    }

    assert!(!is_dirty_model_name("Gemini 3.8 Flash (High)"));
    assert!(!is_dirty_model_name("Flash -N"));
    assert!(!is_dirty_model_name(
        "openrouter/anthropic/claude-3-7-sonnet"
    ));
    assert!(!is_dirty_model_name("Claude 3.7 Sonnet (Effort: High)"));

    let catalog = PriceCatalog::bundled();
    assert!(catalog
        .find_model("openai", r#"called "gpt-4o" from error log"#)
        .is_none());
    assert!(catalog
        .find_model(
            "google",
            "https://generativelanguage.googleapis.com/gemini-2.5-pro"
        )
        .is_none());
}

#[test]
fn test_universal_structural_normalization_and_multipass_suffix_stripping() {
    for variant in [
        "Gemini 3.8 Flash (High)",
        "Gemini 3.8 Flash (Medium)",
        "Gemini 3.8 Flash (Low)",
        "Gemini 3.8 Flash (Minimal)",
        "Gemini 3.8 Flash (Thinking)",
        "Gemini 3.8 Flash (Reasoning)",
        "Gemini 3.8 Flash (Fast)",
        "Gemini 3.8 Flash (Default)",
        "Gemini 3.8 Flash (Auto)",
        "Gemini 3.8 Flash (XHigh)",
        "Gemini 3.8 Flash (Effort: High)",
    ] {
        let cands = PriceCatalog::candidate_model_names(variant);
        assert!(
            cands.contains(&"gemini-3.8-flash".to_string()),
            "expected gemini-3.8-flash in {cands:?} for {variant}"
        );
    }

    let flash_n_cands = PriceCatalog::candidate_model_names("Flash -N");
    assert!(flash_n_cands.contains(&"flash-n".to_string()));
    assert!(flash_n_cands.contains(&"flash".to_string()));

    let tail_free_cands = PriceCatalog::candidate_model_names("gemini-3.8-flash-tail-free");
    assert!(tail_free_cands.contains(&"gemini-3.8-flash-tail".to_string()));
    assert!(tail_free_cands.contains(&"gemini-3.8-flash".to_string()));

    let n_high_cands = PriceCatalog::candidate_model_names("gemini-3.8-flash-n (High)");
    assert!(n_high_cands.contains(&"gemini-3.8-flash-n".to_string()));
    assert!(n_high_cands.contains(&"gemini-3.8-flash".to_string()));

    let catalog = PriceCatalog::bundled();
    assert!(catalog
        .find_model("google", "Gemini 3.8 Flash (High)")
        .is_some());
    assert!(catalog
        .find_model("google", "Gemini 3.8 Flash -N (Medium)")
        .is_some());
    assert!(catalog
        .find_model("anthropic", "claude-3-7-sonnet-tail-free (Thinking)")
        .is_some());
    assert!(catalog.find_model("xiaomi", "mimo-v2.5-tail").is_some());
}

#[test]
fn test_dto_serde_backward_compatibility_and_camel_case() {
    use crate::pricing::usage::{ModelPriceEntryDto, UsageModelBreakdownDto};

    let legacy_price_json = r#"{
        "provider": "openai",
        "modelPatterns": ["gpt-4o"],
        "currency": "CNY",
        "inputPerMillion": 18.125,
        "cacheReadPerMillion": 9.0,
        "cacheWritePerMillion": 18.125,
        "outputPerMillion": 72.5,
        "reasoningPerMillion": 72.5,
        "rawCurrency": "USD",
        "rawInputPerMillion": 2.5,
        "rawOutputPerMillion": 10.0
    }"#;
    let price_dto: ModelPriceEntryDto =
        serde_json::from_str(legacy_price_json).expect("deserialize legacy ModelPriceEntryDto");
    assert_eq!(price_dto.raw_model, "");
    assert_eq!(price_dto.matched_model_id, None);
    assert_eq!(price_dto.match_source, "");
    assert!(!price_dto.has_custom_price);
    assert!(!price_dto.is_ignored);
    assert!(!price_dto.is_manual_rebind);
    assert!(price_dto.tag_ids.is_empty());

    let serialized_price = serde_json::to_value(&price_dto).expect("serialize ModelPriceEntryDto");
    assert!(serialized_price.get("rawModel").is_some());
    assert!(serialized_price.get("matchedModelId").is_some());
    assert!(serialized_price.get("matchSource").is_some());
    assert!(serialized_price.get("hasCustomPrice").is_some());
    assert!(serialized_price.get("priceLocked").is_none());
    assert!(serialized_price.get("isIgnored").is_some());
    assert!(serialized_price.get("isManualRebind").is_some());
    assert!(serialized_price.get("tagIds").is_some());

    let legacy_breakdown_json = r#"{
        "model": "gpt-4o",
        "provider": "openai",
        "requestsCount": 10,
        "totalTokens": 1000,
        "inputTokens": 600,
        "outputTokens": 400,
        "reasoningTokens": 0,
        "cacheTokens": 0,
        "cost": 1.25,
        "currency": "CNY",
        "costBasis": "catalog_estimated"
    }"#;
    let breakdown_dto: UsageModelBreakdownDto = serde_json::from_str(legacy_breakdown_json)
        .expect("deserialize legacy UsageModelBreakdownDto");
    assert!(breakdown_dto.raw_models.is_empty());
    assert_eq!(breakdown_dto.matched_model_id, None);
    assert_eq!(breakdown_dto.api_cost, None);
    assert_eq!(breakdown_dto.api_cost_basis, "");
    assert_eq!(breakdown_dto.api_unit_price_per_million, None);

    let serialized_breakdown =
        serde_json::to_value(&breakdown_dto).expect("serialize UsageModelBreakdownDto");
    assert!(serialized_breakdown.get("rawModels").is_some());
    assert!(serialized_breakdown.get("matchedModelId").is_some());
    assert!(serialized_breakdown.get("apiCost").is_some());
    assert!(serialized_breakdown.get("apiCostBasis").is_some());
    assert!(serialized_breakdown.get("apiUnitPricePerMillion").is_some());
}

#[test]
fn round_money_quantizes_to_six_decimals_without_dropping_sub_cent_prices() {
    assert_eq!(super::round_money(0.543_750_000_000_000_1), 0.54375);
    assert_eq!(super::round_money(0.000725), 0.000725);
    assert_eq!(super::round_money(0.005), 0.005);
    assert_eq!(super::round_money(1.234_567_4), 1.234567);
    assert_eq!(super::round_money(1.234_567_5), 1.234568);
}

#[test]
fn bundled_cny_prices_are_quantized_to_six_decimals() {
    let catalog = PriceCatalog::bundled_with_rate(7.25);
    let entry = catalog
        .find_model("google", "gemini-1.5-flash")
        .expect("bundled gemini flash entry");
    assert_eq!(entry.input_per_million, 0.54375);
    assert_eq!(entry.cache_read_per_million, 0.135938);
}

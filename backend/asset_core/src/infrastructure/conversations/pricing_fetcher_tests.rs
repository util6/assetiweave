use super::*;

#[test]
fn parse_litellm_keeps_original_currency() {
    let mock_json = r#"{
        "gpt-4o": {
            "input_cost_per_token": 0.0000025,
            "output_cost_per_token": 0.00001,
            "cache_read_input_token_cost": 0.00000125,
            "cache_creation_input_token_cost": 0.0000025,
            "litellm_provider": "openai"
        },
        "deepseek-chat": {
            "input_cost_per_token": 0.000001,
            "output_cost_per_token": 0.000002,
            "litellm_provider": "deepseek"
        }
    }"#;

    let entries = parse_litellm_json(mock_json).expect("parse litellm json");
    assert_eq!(entries.len(), 2);

    let gpt4o = entries
        .iter()
        .find(|e| e.base_model_id == "gpt-4o")
        .expect("gpt-4o entry");
    assert_eq!(gpt4o.raw_currency, "USD");
    assert!((gpt4o.raw_input_per_million - 2.5).abs() < 1e-6);
    assert!((gpt4o.raw_output_per_million - 10.0).abs() < 1e-6);
    assert!((gpt4o.raw_cache_read_per_million - 1.25).abs() < 1e-6);

    let ds = entries
        .iter()
        .find(|e| e.base_model_id == "deepseek-chat")
        .expect("deepseek entry");
    assert_eq!(ds.raw_currency, "CNY");
    assert!((ds.raw_input_per_million - 1.0).abs() < 1e-6);
    assert!((ds.raw_output_per_million - 2.0).abs() < 1e-6);
}

#[test]
fn parse_litellm_filters_zero_price_rows() {
    let mock_json = r#"{
        "free-model": {
            "input_cost_per_token": 0.0,
            "output_cost_per_token": 0.0,
            "litellm_provider": "custom"
        }
    }"#;
    let entries = parse_litellm_json(mock_json).expect("parse");
    assert!(entries.is_empty());
}

#[test]
fn parse_openrouter_keeps_usd() {
    let mock_json = r#"{
        "data": [
            {
                "id": "anthropic/claude-3.7-sonnet",
                "pricing": { "prompt": "0.000003", "completion": "0.000015" }
            }
        ]
    }"#;
    let entries = parse_openrouter_json(mock_json).expect("parse openrouter json");
    assert_eq!(entries.len(), 1);
    let claude = &entries[0];
    assert_eq!(claude.provider, "anthropic");
    assert_eq!(claude.raw_currency, "USD");
    assert!((claude.raw_input_per_million - 3.0).abs() < 1e-6);
    assert!((claude.raw_output_per_million - 15.0).abs() < 1e-6);
}

#[test]
fn fallback_chain_to_cache_and_bundled() {
    let cached = vec![RemoteReferenceEntry {
        base_model_id: "cached-model".to_string(),
        provider: "custom".to_string(),
        raw_currency: "CNY".to_string(),
        raw_input_per_million: 5.0,
        raw_output_per_million: 10.0,
        ..Default::default()
    }];

    let cache_outcome = fetch_tiered_pricing_catalog_inner(7.25, cached, || None);
    assert_eq!(cache_outcome.channel, PricingSourceChannel::Cache);
    assert!(cache_outcome.downgraded);
    assert_eq!(cache_outcome.entries.len(), 1);

    let bundled_outcome = fetch_tiered_pricing_catalog_inner(7.25, vec![], || None);
    assert_eq!(bundled_outcome.channel, PricingSourceChannel::Bundled);
    assert!(bundled_outcome.downgraded);
    assert!(
        bundled_outcome.entries.is_empty(),
        "bundled fallback is handled by the resolver, not as raw entries"
    );
}

#[test]
fn cache_fallback_drops_zero_price_entries() {
    let cached = vec![RemoteReferenceEntry {
        base_model_id: "ghost".to_string(),
        raw_currency: "USD".to_string(),
        ..Default::default()
    }];
    let outcome = fetch_tiered_pricing_catalog_inner(7.25, cached, || None);
    assert_eq!(outcome.channel, PricingSourceChannel::Bundled);
    assert!(outcome.entries.is_empty());
}

#[test]
fn fetch_timeouts_keep_remote_budget_and_rate_budget_independent() {
    const {
        assert!(FETCH_TIMEOUT_SECS >= 15);
        assert!(RATE_FETCH_TIMEOUT_SECS < FETCH_TIMEOUT_SECS);
        assert!(RATE_FETCH_TIMEOUT_SECS <= 5);
    }
}

#[test]
fn extract_base_model_id_cleans_prefixes() {
    assert_eq!(
        extract_base_model_id_from_remote_key("azure_ai/FW-GLM-5"),
        "glm-5"
    );
    assert_eq!(
        extract_base_model_id_from_remote_key("openrouter/xiaomi/mimo-v2.5"),
        "mimo-v2.5"
    );
    assert_eq!(
        extract_base_model_id_from_remote_key("bedrock/ap-northeast-1/minimax.minimax-m2.5"),
        "minimax-m2.5"
    );
    assert_eq!(
        extract_base_model_id_from_remote_key("sail/zai-org/GLM-5.3-Flash"),
        "glm-5.3-flash"
    );
    assert_eq!(
        extract_base_model_id_from_remote_key("anthropic/claude-3.7-sonnet:free"),
        "claude-3.7-sonnet"
    );
}

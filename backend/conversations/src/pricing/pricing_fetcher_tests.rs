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
        },
        "qwencloud/glm-5.3": {
            "input_cost_per_token": 0.0000014,
            "output_cost_per_token": 0.0000044,
            "litellm_provider": "qwencloud"
        },
        "qwencloud/kimi-k3": {
            "input_cost_per_token": 0.000003,
            "output_cost_per_token": 0.000015,
            "litellm_provider": "qwencloud"
        },
        "qwen-max": {
            "input_cost_per_token": 0.0000016,
            "output_cost_per_token": 0.0000064,
            "litellm_provider": "qwen"
        }
    }"#;

    let entries = parse_litellm_json(mock_json).expect("parse litellm json");
    assert_eq!(entries.len(), 5);

    let gpt4o = entries
        .iter()
        .find(|e| e.base_model_id == "gpt-4o")
        .expect("gpt-4o entry");
    assert_eq!(gpt4o.raw_currency, "USD");
    assert!((gpt4o.raw_input_per_million - 2.5).abs() < 1e-6);
    assert!((gpt4o.raw_output_per_million - 10.0).abs() < 1e-6);
    assert!((gpt4o.raw_cache_read_per_million - 1.25).abs() < 1e-6);

    for id in ["deepseek-chat", "glm-5.3", "kimi-k3", "qwen-max"] {
        let entry = entries
            .iter()
            .find(|e| e.base_model_id == id)
            .unwrap_or_else(|| panic!("missing entry {id}"));
        assert_eq!(entry.raw_currency, "USD", "LiteLLM {id} must be USD");
    }
    let ds = entries
        .iter()
        .find(|e| e.base_model_id == "deepseek-chat")
        .expect("deepseek entry");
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

fn spawn_single_response_server(status_line: &str, body: &str) -> String {
    use std::io::{Read, Write};
    use std::net::TcpListener;

    let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
    let addr = listener.local_addr().expect("local addr");
    let response = format!(
        "HTTP/1.1 {status_line}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    std::thread::spawn(move || {
        if let Ok((mut stream, _)) = listener.accept() {
            let mut buf = [0u8; 2048];
            let _ = stream.read(&mut buf);
            let _ = stream.write_all(response.as_bytes());
            let _ = stream.flush();
        }
    });
    format!("http://{addr}/pricing.json")
}

#[test]
fn custom_loopback_http_source_parses_litellm_and_openrouter() {
    let litellm_body = r#"{
        "gpt-4o": {
            "input_cost_per_token": 0.0000025,
            "output_cost_per_token": 0.00001,
            "litellm_provider": "openai"
        }
    }"#;
    let url_litellm = spawn_single_response_server("200 OK", litellm_body);
    let source_litellm = PricingCatalogSource::resolve(Some(&url_litellm), None, None);
    let outcome = fetch_pricing_catalog_for_source(&source_litellm, 7.25, vec![]);
    assert_eq!(outcome.channel, PricingSourceChannel::Custom);
    assert!(!outcome.downgraded);
    assert_eq!(outcome.entries.len(), 1);
    assert_eq!(outcome.entries[0].base_model_id, "gpt-4o");

    let openrouter_body = r#"{
        "data": [
            {
                "id": "anthropic/claude-3.7-sonnet",
                "pricing": { "prompt": "0.000003", "completion": "0.000015" }
            }
        ]
    }"#;
    let url_openrouter = spawn_single_response_server("200 OK", openrouter_body);
    let source_openrouter = PricingCatalogSource::resolve(Some(&url_openrouter), None, None);
    let outcome = fetch_pricing_catalog_for_source(&source_openrouter, 7.25, vec![]);
    assert_eq!(outcome.channel, PricingSourceChannel::Custom);
    assert!(!outcome.downgraded);
    assert_eq!(outcome.entries.len(), 1);
    assert_eq!(outcome.entries[0].provider, "anthropic");
}

#[test]
fn custom_loopback_http_500_downgrades_to_cache_with_diagnostic_warning() {
    let url = spawn_single_response_server("500 Internal Server Error", r#"{"error":"boom"}"#);
    let source = PricingCatalogSource::resolve(Some(&url), None, None);
    let cached = vec![RemoteReferenceEntry {
        base_model_id: "cached-model".to_string(),
        provider: "openai".to_string(),
        raw_currency: "USD".to_string(),
        raw_input_per_million: 1.0,
        raw_output_per_million: 2.0,
        ..Default::default()
    }];

    let outcome = fetch_pricing_catalog_for_source(&source, 7.25, cached);
    assert_eq!(outcome.channel, PricingSourceChannel::Cache);
    assert!(outcome.downgraded);
    assert_eq!(outcome.entries.len(), 1);
    assert!(
        outcome
            .warning
            .as_deref()
            .is_some_and(|w| w.contains("HTTP 500")),
        "expected HTTP 500 warning, got {:?}",
        outcome.warning
    );
}

#[test]
fn custom_local_file_source_parses_without_network() {
    let dir = std::env::temp_dir().join(format!(
        "assetiweave-pricing-file-src-{}",
        uuid::Uuid::new_v4()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let file_path = dir.join("custom-prices.json");
    std::fs::write(
        &file_path,
        r#"{
            "deepseek-chat": {
                "input_cost_per_token": 0.000001,
                "output_cost_per_token": 0.000002,
                "litellm_provider": "deepseek"
            }
        }"#,
    )
    .unwrap();

    let source = PricingCatalogSource::resolve(file_path.to_str(), None, None);
    let outcome = fetch_pricing_catalog_for_source(&source, 7.25, vec![]);
    assert_eq!(outcome.channel, PricingSourceChannel::Custom);
    assert!(!outcome.downgraded);
    assert_eq!(outcome.entries.len(), 1);
    assert_eq!(outcome.entries[0].base_model_id, "deepseek-chat");

    let _ = std::fs::remove_dir_all(&dir);
}

use super::*;

fn tokens(input: i64, output: i64) -> TurnUsage {
    TurnUsage {
        input_tokens: input,
        output_tokens: output,
        ..Default::default()
    }
}

#[test]
fn zero_token_usage_encodes_to_null() {
    assert!(!TurnUsage::default().has_tokens());
    assert_eq!(TurnUsage::default().encode_json(), None);
    // 只有费用、没有 Token：契约要求整列 NULL（费用随 Token 一起丢弃）。
    let cost_only = TurnUsage {
        host_reported_cost: Some(1.5),
        host_reported_currency: Some("USD".to_string()),
        ..Default::default()
    };
    assert_eq!(cost_only.encode_json(), None);
}

#[test]
fn encode_uses_compact_short_keys() {
    let usage = TurnUsage {
        input_tokens: 1200,
        cache_read_tokens: 8000,
        cache_write_tokens: 500,
        reasoning_tokens: 300,
        output_tokens: 400,
        provider: Some("anthropic".to_string()),
        host_reported_cost: Some(1.23),
        host_reported_currency: Some("USD".to_string()),
    };
    let raw = usage.encode_json().expect("encoded");
    let value: serde_json::Value = serde_json::from_str(&raw).expect("valid json");
    assert_eq!(value["in"], 1200);
    assert_eq!(value["cr"], 8000);
    assert_eq!(value["cw"], 500);
    assert_eq!(value["re"], 300);
    assert_eq!(value["out"], 400);
    assert_eq!(value["p"], "anthropic");
    assert_eq!(value["hc"], 1.23);
    assert_eq!(value["hcur"], "USD");
    // 短键契约：不得泄漏长名键。
    assert!(value.get("input_tokens").is_none());
}

#[test]
fn encode_omits_optional_keys_when_absent() {
    let raw = tokens(10, 20).encode_json().expect("encoded");
    let value: serde_json::Value = serde_json::from_str(&raw).expect("valid json");
    assert!(value.get("p").is_none());
    assert!(value.get("hc").is_none());
    assert!(value.get("hcur").is_none());

    // 空白 provider 等同缺失。
    let blank_provider = TurnUsage {
        provider: Some("   ".to_string()),
        ..tokens(1, 1)
    };
    let raw = blank_provider.encode_json().expect("encoded");
    let value: serde_json::Value = serde_json::from_str(&raw).expect("valid json");
    assert!(value.get("p").is_none());
}

#[test]
fn encode_round_trips_through_decode() {
    let usage = TurnUsage {
        input_tokens: 7,
        cache_read_tokens: 11,
        cache_write_tokens: 13,
        reasoning_tokens: 17,
        output_tokens: 19,
        provider: Some("openai".to_string()),
        host_reported_cost: Some(0.5),
        host_reported_currency: Some("CNY".to_string()),
    };
    let raw = usage.encode_json().expect("encoded");
    assert_eq!(TurnUsage::decode_json(&raw), Some(usage));
}

#[test]
fn decode_tolerates_unknown_and_missing_keys() {
    let usage =
        TurnUsage::decode_json(r#"{"in":5,"out":6,"future_key":"ignored"}"#).expect("decodable");
    assert_eq!(usage.input_tokens, 5);
    assert_eq!(usage.output_tokens, 6);
    assert_eq!(usage.cache_read_tokens, 0);
    assert_eq!(usage.provider, None);
    assert_eq!(usage.host_reported_cost, None);

    assert_eq!(TurnUsage::decode_json("not json"), None);
    assert_eq!(TurnUsage::decode_json("[]"), None);
    // 负值不进入领域模型。
    let clamped = TurnUsage::decode_json(r#"{"in":-3,"out":4}"#).expect("decodable");
    assert_eq!(clamped.input_tokens, 0);
    assert_eq!(clamped.output_tokens, 4);
}

#[test]
fn decode_rejects_all_zero_usage() {
    // 契约：全零轮次即 NULL，不能靠解码复活成一条「有用量」的事实。
    assert_eq!(
        TurnUsage::decode_json(r#"{"in":0,"cr":0,"cw":0,"re":0,"out":0}"#),
        None
    );
    assert_eq!(TurnUsage::decode_json("{}"), None);
    // 只有宿主费用、没有 Token：同样按 NULL 处理（费用随 Token 丢弃）。
    assert_eq!(
        TurnUsage::decode_json(r#"{"in":0,"hc":1.5,"hcur":"USD"}"#),
        None
    );
}

#[test]
fn merge_sums_tokens_and_same_currency_cost() {
    let mut host = TurnUsage {
        input_tokens: 10,
        output_tokens: 5,
        provider: Some("anthropic".to_string()),
        host_reported_cost: Some(0.25),
        host_reported_currency: Some("USD".to_string()),
        ..Default::default()
    };
    let merged = TurnUsage {
        input_tokens: 100,
        output_tokens: 50,
        provider: Some("openai".to_string()),
        host_reported_cost: Some(0.75),
        host_reported_currency: Some("usd".to_string()),
        ..Default::default()
    };
    host.merge_from(&merged);
    assert_eq!(host.input_tokens, 110);
    assert_eq!(host.output_tokens, 55);
    assert_eq!(host.host_reported_cost, Some(1.0));
    assert_eq!(host.host_reported_currency.as_deref(), Some("USD"));
    // 宿主轮的 provider 不被被并轮次覆盖。
    assert_eq!(host.provider.as_deref(), Some("anthropic"));
}

#[test]
fn merge_drops_cost_on_currency_conflict_but_keeps_tokens() {
    let mut host = TurnUsage {
        input_tokens: 10,
        host_reported_cost: Some(1.0),
        host_reported_currency: Some("USD".to_string()),
        ..Default::default()
    };
    let merged = TurnUsage {
        input_tokens: 90,
        host_reported_cost: Some(2.0),
        host_reported_currency: Some("CNY".to_string()),
        ..Default::default()
    };
    host.merge_from(&merged);
    assert_eq!(host.input_tokens, 100);
    assert_eq!(host.host_reported_cost, None);
    assert_eq!(host.host_reported_currency, None);
}

#[test]
fn merge_adopts_cost_when_host_has_none() {
    let mut host = tokens(10, 0);
    let merged = TurnUsage {
        input_tokens: 1,
        host_reported_cost: Some(0.4),
        host_reported_currency: Some("CNY".to_string()),
        ..Default::default()
    };
    host.merge_from(&merged);
    assert_eq!(host.input_tokens, 11);
    assert_eq!(host.host_reported_cost, Some(0.4));
    assert_eq!(host.host_reported_currency.as_deref(), Some("CNY"));
}

#[test]
fn deserializes_long_adapter_keys() {
    let usage: TurnUsage = serde_json::from_str(
        r#"{"input_tokens":1,"cache_read_tokens":2,"cache_write_tokens":3,
            "reasoning_tokens":4,"output_tokens":5,"provider":"google",
            "host_reported_cost":0.1,"host_reported_currency":"USD"}"#,
    )
    .expect("deserialize adapter usage");
    assert_eq!(usage.total_tokens(), 15);
    assert_eq!(usage.provider.as_deref(), Some("google"));
    assert_eq!(usage.host_reported_cost, Some(0.1));
}

use serde_json::json;

use super::VerifyProviderInstanceModelParams;

#[test]
fn verify_params_deserialize_camel_case_payload() {
    let params: VerifyProviderInstanceModelParams = serde_json::from_value(json!({
        "instanceId": "codex-work",
        "model": "gpt-6-astra"
    }))
    .expect("deserialize verify params");

    assert_eq!(params.instance_id, "codex-work");
    assert_eq!(params.model, "gpt-6-astra");
}

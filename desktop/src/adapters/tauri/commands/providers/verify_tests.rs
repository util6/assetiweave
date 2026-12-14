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
    assert_eq!(params.model.as_deref(), Some("gpt-6-astra"));
}

#[test]
fn verify_params_accept_a_missing_model_as_follow_the_instance_default() {
    let params: VerifyProviderInstanceModelParams = serde_json::from_value(json!({
        "instanceId": "codex-work"
    }))
    .expect("deserialize verify params without a model");

    assert_eq!(params.instance_id, "codex-work");
    assert_eq!(params.model, None);
}

#[test]
fn verify_params_accept_an_explicit_null_model() {
    let params: VerifyProviderInstanceModelParams = serde_json::from_value(json!({
        "instanceId": "codex-work",
        "model": null
    }))
    .expect("deserialize verify params with a null model");

    assert_eq!(params.model, None);
}

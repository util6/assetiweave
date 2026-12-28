use super::*;
use serde_json::{json, Value};
use std::collections::BTreeSet;

#[test]
fn registry_methods_are_unique() {
    let methods = command_specs()
        .iter()
        .map(|spec| spec.method)
        .collect::<BTreeSet<_>>();
    assert_eq!(methods.len(), command_specs().len());
}

/// `aiwc account list` / `aiwc account verify` 有真实 CLI 子命令，必须在引擎表面
/// 契约里声明 `cli` verb（否则生成的 surface-matrix 会显示为 `—`，与 CLI 脱节）。
/// 语义与既有的「桌面可调 + CLI 可达」命令一致：exposure 保持
/// `App`（它们仍是 Tauri handler），仅补 `cli` 槽位。
#[test]
fn account_list_and_verify_declare_cli_verbs() {
    let list = find("list_accounts").expect("list_accounts spec");
    assert_eq!(list.exposure, CommandExposure::App);
    assert_eq!(list.cli, Some("aiwc account list"));

    let verify = find("verify_account").expect("verify_account spec");
    assert_eq!(verify.exposure, CommandExposure::App);
    assert_eq!(verify.cli, Some("aiwc account verify <account-id>"));
}

/// 其余 5 条账号命令没有 CLI 子命令，不得伪造 CLI verb。
#[test]
fn account_admin_commands_do_not_fake_cli_verbs() {
    for method in [
        "get_account",
        "create_account",
        "update_account",
        "set_account_enabled",
        "delete_account",
    ] {
        let spec = find(method).unwrap_or_else(|| panic!("{method} spec"));
        assert_eq!(spec.exposure, CommandExposure::App, "{method} 保持 App");
        assert_eq!(spec.cli, None, "{method} 无 CLI 子命令，不得伪造 CLI verb");
    }
}

#[test]
fn system_version_is_registered_as_system_command() {
    let spec = find("system.version").expect("system.version spec");
    assert_eq!(spec.exposure, CommandExposure::System);
    assert_eq!(spec.risk, CommandRisk::Read);
}

#[test]
fn high_risk_schema_includes_confirmation() {
    let contract = schema_get("delete_source");
    assert_eq!(contract["risk"], json!("high-risk-write"));
    assert_eq!(
        contract["params_schema"]["properties"]["yes"]["type"],
        json!("boolean")
    );
}

#[test]
fn dry_run_bypasses_high_risk_confirmation() {
    let spec = find("source.remove").expect("source.remove spec");
    assert!(!requires_confirmation(spec, &json!({ "dry_run": true })));
    assert!(requires_confirmation(spec, &json!({ "id": "source-id" })));
    assert!(!requires_confirmation(
        spec,
        &json!({ "id": "source-id", "yes": true })
    ));
}

#[test]
fn unsupported_dry_run_cannot_bypass_high_risk_confirmation() {
    let spec = find("delete_source").expect("delete_source spec");
    assert!(!spec.supports_dry_run);
    assert!(requires_confirmation(
        spec,
        &json!({ "id": "source-id", "dry_run": true })
    ));
}

#[test]
fn runtime_validation_accepts_aliases_and_rejects_unknown_or_invalid_values() {
    let spec = find("source.add").expect("source.add spec");
    let normalized = validate_params(
        spec,
        &json!({
            "name": "skills",
            "kind": "local",
            "rootPath": "/tmp/skills",
            "includeGlobs": [],
            "excludeGlobs": [],
            "enabled": true,
            "priority": 1
        }),
    )
    .expect("aliases should validate");
    assert_eq!(normalized["root_path"], json!("/tmp/skills"));
    assert!(normalized.get("rootPath").is_none());

    let violations = validate_params(
        spec,
        &json!({
            "name": "skills",
            "root_path": "/tmp/skills",
            "priority": "first",
            "typo": true
        }),
    )
    .expect_err("invalid params should fail");
    assert!(violations
        .iter()
        .any(|violation| violation.code == "unknown_param"));
    assert!(violations
        .iter()
        .any(|violation| violation.code == "invalid_type"));
}

#[test]
fn runtime_validation_accepts_implicit_confirmation_param_once() {
    let spec = find("delete_source").expect("delete_source spec");
    assert!(validate_params(spec, &json!({ "id": "source-id", "yes": true })).is_ok());
}

#[test]
fn source_add_contract_required_fields_match_deserialization_type() {
    let contract = schema_get("source.add");
    let required = contract["params_schema"]["required"]
        .as_array()
        .expect("source.add required fields");

    for field in [
        "name",
        "kind",
        "root_path",
        "include_globs",
        "exclude_globs",
        "enabled",
        "priority",
    ] {
        assert!(
            required.contains(&json!(field)),
            "source.add contract omitted required serde field {field}"
        );
    }
}

#[test]
fn deployment_strategy_contract_matches_backend_model() {
    let contract = schema_get("set_asset_mount");
    assert_eq!(
        contract["params_schema"]["properties"]["strategy"]["enum"],
        json!([
            "manifest_reference",
            "symlink_to_source",
            "copy_to_target",
            "render",
            "append",
            "config_merge"
        ])
    );
}

#[test]
fn canonical_translation_method_keeps_request_contract_and_shared_handler() {
    let spec = find("conversation.card.translation.run").expect("translation method");
    assert_eq!(spec.canonical_method, "conversation.card.translation.run");
    assert_eq!(spec.risk, CommandRisk::Write);
    let contract = schema_get("conversation.card.translation.run");
    let required = contract["params_schema"]["required"]
        .as_array()
        .expect("translation required fields");
    assert!(required.contains(&json!("text")), "missing field text");
    // #407 / ADR-0031: the instance and model come from the `translation.card` binding, and
    // provider/cli/model/agent_id selectors are retired.
    let properties = contract["params_schema"]["properties"]
        .as_object()
        .expect("translation properties");
    for field in [
        "text",
        "targetLanguage",
        "customInstructions",
        "partId",
        "recordKind",
        "persist",
    ] {
        assert!(properties.contains_key(field), "missing property {field}");
    }
    for retired in ["cli", "model", "agent_id", "provider"] {
        assert!(
            !properties.contains_key(retired),
            "retired translation parameter {retired} must be gone from the contract"
        );
    }
}

#[test]
fn prompt_optimization_has_a_dedicated_public_contract() {
    let spec = find("prompt.optimization.run").expect("prompt optimization method");
    assert_eq!(spec.canonical_method, "prompt.optimization.run");
    assert_eq!(spec.risk, CommandRisk::Write);
    assert_eq!(
        find("optimize_prompt")
            .expect("prompt optimization Tauri method")
            .canonical_method,
        "prompt.optimization.run"
    );
    assert_eq!(
        find("check_prompt_optimization_availability")
            .expect("prompt optimization availability Tauri method")
            .canonical_method,
        "prompt.optimization.availability"
    );
    let contract = schema_get("prompt.optimization.run");
    let required = contract["params_schema"]["required"]
        .as_array()
        .expect("prompt optimization required fields");
    assert!(required.contains(&json!("text")), "missing field text");
    let properties = contract["params_schema"]["properties"]
        .as_object()
        .expect("prompt optimization properties");
    for field in ["text", "customInstructions", "context"] {
        assert!(
            properties.contains_key(field),
            "missing property {field}"
        );
    }
    for retired in ["cli", "model", "agent_id", "provider"] {
        assert!(
            !properties.contains_key(retired),
            "retired prompt optimization parameter {retired} must be gone from the contract"
        );
    }
}

#[test]
fn conversation_turn_tauri_methods_expose_turn_contract() {
    let list = find("list_conversation_turns").expect("list_conversation_turns spec");
    assert_eq!(list.exposure, CommandExposure::App);
    let get = find("get_conversation_turn").expect("get_conversation_turn spec");
    assert_eq!(get.exposure, CommandExposure::App);

    let contract = schema_get("get_conversation_turn");
    let required = contract["params_schema"]["required"]
        .as_array()
        .expect("turn get required fields");
    assert!(required.contains(&json!("turn_id")));
    let properties = contract["params_schema"]["properties"]
        .as_object()
        .expect("turn get properties");
    assert!(!properties.contains_key("question_id"));
}

#[test]
fn committed_cli_contract_matches_registry() {
    let committed: Value = serde_json::from_str(include_str!(
        "../../../../../backend/cli/schema/contract.json"
    ))
    .expect("parse committed CLI contract");
    assert_eq!(
        committed,
        schema_index(),
        "CLI contract drifted; run `pnpm cli:contract`"
    );
}

use super::*;

fn domain_error(code: &str, message: &str, details: Option<serde_json::Value>) -> anyhow::Error {
    let app = asset_core::application::AppError::Domain {
        code: code.to_string(),
        message: message.to_string(),
        retryable: false,
        details: details.map(Box::new),
    };
    // 加上与真实调用一致的 context 包装，验证沿 source 链下钻仍能命中 AppError。
    anyhow::Error::new(app).context("failed to upgrade conversation adapter workspace")
}

#[test]
fn test_from_anyhow_maps_adapter_package_invalid() {
    let err = domain_error("conversation_adapter_package_invalid", "bad package", None);
    let mapped = CliError::from_anyhow(&err);
    assert_eq!(mapped.code, "INVALID_ADAPTER_PACKAGE");
    assert_eq!(mapped.message, "bad package");
    assert!(mapped.hint.unwrap().contains("adapter upgrade"));
}

#[test]
fn test_from_anyhow_maps_version_bump_required_with_details() {
    let err = domain_error(
        "conversation_adapter_version_not_incremented",
        "bump the version",
        Some(serde_json::json!({ "file_diff": { "added_count": 1 } })),
    );
    let mapped = CliError::from_anyhow(&err);
    assert_eq!(mapped.code, "VERSION_BUMP_REQUIRED");
    assert!(mapped.hint.unwrap().contains("conversation-adapter.json"));
    assert_eq!(
        mapped.details.unwrap()["file_diff"]["added_count"],
        serde_json::json!(1)
    );
}

#[test]
fn test_from_anyhow_maps_asset_name_conflict_with_details() {
    let err = domain_error(
        "asset_name_conflict",
        "asset name conflict: duplicate link name",
        Some(serde_json::json!({
            "conflicts": [{ "link_name": "same-name", "members": [] }]
        })),
    );
    let mapped = CliError::from_anyhow(&err);
    assert_eq!(mapped.code, "NAME_CONFLICT");
    assert!(mapped.hint.unwrap().contains("conflicting"));
    assert_eq!(
        mapped.details.unwrap()["conflicts"][0]["link_name"],
        "same-name"
    );
}

#[test]
fn test_from_anyhow_maps_version_downgrade() {
    let err = domain_error("conversation_adapter_version_downgrade", "too low", None);
    let mapped = CliError::from_anyhow(&err);
    assert_eq!(mapped.code, "VERSION_DOWNGRADE_REJECTED");
    assert!(mapped.hint.unwrap().contains("unregister"));
}

#[test]
fn test_from_anyhow_maps_confirmation_required() {
    let err = domain_error(
        "conversation_adapter_confirmation_required",
        "pass --yes",
        Some(serde_json::json!({ "adapter_id": "alpha" })),
    );
    let mapped = CliError::from_anyhow(&err);
    assert_eq!(mapped.code, "CONFIRMATION_REQUIRED");
    assert!(mapped.hint.unwrap().contains("--dry-run"));
    assert_eq!(mapped.details.unwrap()["adapter_id"], "alpha");
}

#[test]
fn test_from_anyhow_passes_through_unmapped_domain_codes() {
    let err = domain_error("some_other_domain_code", "unmapped", None);
    let mapped = CliError::from_anyhow(&err);
    assert_eq!(mapped.code, "COMMAND_FAILED");
}

#[test]
fn test_from_anyhow_scopes_validation_hint_by_domain_message() {
    let adapter_err: anyhow::Error = asset_core::application::AppError::Validation(
        "unknown conversation adapter id: bad".to_string(),
    )
    .into();
    let mapped_adapter = CliError::from_anyhow(&adapter_err);
    assert_eq!(mapped_adapter.code, "INVALID_PARAMETER");
    assert!(mapped_adapter
        .hint
        .as_deref()
        .is_some_and(|hint| hint.contains("conversation adapter list")));

    let skill_err: anyhow::Error =
        asset_core::application::AppError::Validation("asset group is disabled: Core".to_string())
            .into();
    let mapped_skill = CliError::from_anyhow(&skill_err);
    assert_eq!(mapped_skill.code, "INVALID_PARAMETER");
    let skill_hint = mapped_skill.hint.expect("skill validation hint");
    assert!(!skill_hint.contains("conversation adapter"));
    assert!(skill_hint.contains("--help"));
}

#[test]
fn test_cli_error_constructors() {
    let err = CliError::new("TEST_CODE", "An error occurred");
    assert_eq!(err.code, "TEST_CODE");
    assert_eq!(err.message, "An error occurred");
    assert_eq!(err.hint, None);

    let err_with_hint = err.with_hint("run 'aiwc test'");
    assert_eq!(err_with_hint.hint, Some("run 'aiwc test'".to_string()));

    let direct = CliError::new_with_hint("DIRECT", "msg", "hint");
    assert_eq!(direct.code, "DIRECT");
    assert_eq!(direct.message, "msg");
    assert_eq!(direct.hint, Some("hint".to_string()));
}

#[test]
fn test_cli_error_from_anyhow() {
    let original = CliError::card_not_found("card-123");
    let anyhow_err: anyhow::Error = original.clone().into();
    let recovered = CliError::from_anyhow(&anyhow_err);
    assert_eq!(recovered, original);

    let generic_err = anyhow::anyhow!("generic failure");
    let converted = CliError::from_anyhow(&generic_err);
    assert_eq!(converted.code, "COMMAND_FAILED");
    assert_eq!(converted.message, "generic failure");
    assert_eq!(converted.hint, None);
}

#[test]
fn test_conversation_error_helpers() {
    let card_err = CliError::card_not_found("c1");
    assert_eq!(card_err.code, "CARD_NOT_FOUND");
    assert_eq!(card_err.message, "Conversation card not found: c1");
    assert_eq!(
        card_err.hint,
        Some("run 'aiwc conversation outline' or 'aiwc conversation search'".to_string())
    );

    let outline_err = CliError::outline_not_found("o1");
    assert_eq!(outline_err.code, "OUTLINE_NOT_FOUND");
    assert_eq!(outline_err.message, "Conversation outline not found: o1");
    assert_eq!(
        outline_err.hint,
        Some("run 'aiwc conversation list'".to_string())
    );

    let adapter_err = CliError::adapter_not_found("a1");
    assert_eq!(adapter_err.code, "ADAPTER_NOT_FOUND");
    assert_eq!(adapter_err.message, "Conversation adapter not found: a1");
    assert_eq!(
        adapter_err.hint,
        Some("run 'aiwc conversation adapter list'".to_string())
    );

    let skill_err = CliError::skill_not_found("s1");
    assert_eq!(skill_err.code, "SKILL_NOT_FOUND");
    assert_eq!(skill_err.message, "Skill not found: s1");
    assert_eq!(
        skill_err.hint,
        Some("run 'aiwc skill builtin list'".to_string())
    );

    let search_err = CliError::search_query_required();
    assert_eq!(search_err.code, "INVALID_PARAMETER");
    assert_eq!(search_err.message, "Conversation search query is required");
    assert_eq!(
        search_err.hint,
        Some(
            "run 'aiwc conversation search --query <QUERY>' or 'aiwc conversation list'"
                .to_string()
        )
    );
}

#[test]
fn test_cli_error_serialization() {
    let with_hint = CliError::new_with_hint("CODE1", "msg1", "hint1");
    let json_with_hint = serde_json::to_value(&with_hint).unwrap();
    assert_eq!(
        json_with_hint,
        serde_json::json!({
            "code": "CODE1",
            "message": "msg1",
            "hint": "hint1"
        })
    );

    let without_hint = CliError::new("CODE2", "msg2");
    let json_without_hint = serde_json::to_value(&without_hint).unwrap();
    assert_eq!(
        json_without_hint,
        serde_json::json!({
            "code": "CODE2",
            "message": "msg2"
        })
    );

    let account_err =
        CliError::account_not_found("acc-1").with_details(serde_json::json!({"status": "missing"}));
    let json_account = serde_json::to_value(&account_err).unwrap();
    assert_eq!(json_account["code"], "ACCOUNT_NOT_FOUND");
    assert_eq!(json_account["hint"], "run 'aiwc account list'");
    assert_eq!(json_account["details"]["status"], "missing");
}

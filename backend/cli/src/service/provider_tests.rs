//! `service::provider` 的纯函数契约：预览令牌、错误映射、分发形态解析（#381）。

use super::*;
use crate::args::provider::RuntimeDistribution;
use crate::view_models::provider::test_support::{distribution, market_entry};
use agent_providers::{ProviderServiceError, RuntimeForm};

fn binary_entry(id: &str) -> AcpMarketEntry {
    market_entry(id, vec![distribution(RuntimeForm::BinaryArchive, true)])
}

fn package_entry(id: &str) -> AcpMarketEntry {
    market_entry(id, vec![distribution(RuntimeForm::Npx, true)])
}

#[test]
fn preview_tokens_are_deterministic_and_sensitive_to_the_plan() {
    let a = preview_token(&["install", "mock-acp", "mock-acp", "1.2.0", "binary_archive"]);
    let b = preview_token(&["install", "mock-acp", "mock-acp", "1.2.0", "binary_archive"]);
    let c = preview_token(&["install", "mock-acp", "mock-acp", "1.3.0", "binary_archive"]);
    assert_eq!(a, b, "same plan identity must reuse the same token");
    assert_ne!(a, c, "a version change must invalidate the token");
    assert_eq!(a.len(), 16);
}

#[test]
fn not_found_maps_to_a_provider_error_with_a_list_hint() {
    let mapped = map_error(ProviderServiceError::NotFound {
        entity: "provider instance",
        id: "ghost".to_string(),
    });
    assert_eq!(mapped.code, "PROVIDER_NOT_FOUND");
    assert_eq!(
        mapped.details.as_ref().unwrap()["providerCode"],
        "not_found"
    );
    assert!(mapped
        .hint
        .as_deref()
        .unwrap()
        .contains("aiwc provider list"));
}

#[test]
fn in_use_and_manual_only_map_to_distinct_actionable_codes() {
    let in_use = map_error(ProviderServiceError::RuntimeInUse {
        driver: "mock-acp".to_string(),
        instance_count: 1,
    });
    assert_eq!(in_use.code, "RUNTIME_IN_USE");
    assert!(in_use
        .hint
        .as_deref()
        .unwrap()
        .contains("aiwc provider disable"));

    let manual = map_error(ProviderServiceError::RuntimeManualOnly {
        driver: "codex".to_string(),
    });
    assert_eq!(manual.code, "RUNTIME_MANUAL_ONLY");
    assert!(manual.hint.as_deref().unwrap().contains("external files"));
}

#[test]
fn registry_failures_point_at_the_offline_snapshot() {
    let mapped = map_error(ProviderServiceError::Invalid {
        message: "invalid ACP registry snapshot".to_string(),
    });
    assert_eq!(mapped.code, "INVALID_PARAMETER");
    assert!(mapped.hint.as_deref().unwrap().contains("market inspect"));
}

#[test]
fn auto_distribution_prefers_a_host_matched_binary() {
    let entry = market_entry(
        "mock-acp",
        vec![
            distribution(RuntimeForm::BinaryArchive, true),
            distribution(RuntimeForm::Npx, true),
        ],
    );
    assert_eq!(
        resolve_form(&entry, RuntimeDistribution::Auto, None).expect("binary wins"),
        RuntimeForm::BinaryArchive
    );
    assert_eq!(
        resolve_form(&entry, RuntimeDistribution::Auto, Some(RuntimeForm::Npx))
            .expect("installed form wins over auto"),
        RuntimeForm::Npx
    );
}

#[test]
fn explicit_distribution_must_be_published_for_this_host() {
    let entry = package_entry("mock-acp");
    let error = resolve_form(&entry, RuntimeDistribution::Binary, None)
        .expect_err("binary is not published by this entry");
    assert_eq!(error.code, "DISTRIBUTION_UNAVAILABLE");
    assert!(error.message.contains("binary"));
}

#[test]
fn auto_distribution_reports_when_nothing_is_installable() {
    let entry = market_entry("empty-acp", Vec::new());
    let error = resolve_form(&entry, RuntimeDistribution::Auto, None).expect_err("nothing usable");
    assert_eq!(error.code, "DISTRIBUTION_UNAVAILABLE");
}

#[test]
fn binary_plans_carry_the_archive_and_pin_the_published_version() {
    let entry = binary_entry("mock-acp");
    let plan = plan_for(
        PlanAction::Install,
        &entry,
        RuntimeForm::BinaryArchive,
        entry.version.clone(),
    )
    .expect("binary plan");
    assert_eq!(plan.driver, DriverKind::Custom("mock-acp".to_string()));
    // 计划必须带上注册表里该条目的真实归档地址（下载面以此为准）。
    let expected_archive = entry
        .binary_install()
        .expect("host-matched archive")
        .archive_url;
    assert_eq!(plan.source.as_deref(), Some(expected_archive.as_str()));
    assert!(plan.binary.is_some());
    assert!(plan.request().is_some());

    let mismatch = plan_for(
        PlanAction::Install,
        &entry,
        RuntimeForm::BinaryArchive,
        "9.9.9".to_string(),
    )
    .expect_err("binary versions are fixed by the registry");
    assert_eq!(mismatch.code, "VERSION_NOT_AVAILABLE");
}

#[test]
fn package_plans_pin_the_requested_version() {
    let entry = package_entry("mock-acp");
    let plan = plan_for(
        PlanAction::Install,
        &entry,
        RuntimeForm::Npx,
        "1.2.0".to_string(),
    )
    .expect("npx plan");
    let package = plan.package.as_ref().expect("package spec");
    assert_eq!(package.version.as_deref(), Some("1.2.0"));
    assert_eq!(plan.preview_token().len(), 16);
}

#[cfg(test)]
use crate::test_harness::AppService;

use super::*;
use crate::pricing::usage::{ModelPriceEntryDto, UsageDashboardDto, UsageModelBreakdownDto};

async fn cost_turn_usage(service: &AppService) -> Vec<(String, Option<String>)> {
    let (head, tail) =
        crate::model::id::split_session_id_for_storage("cost-session", "cost-src", "cost-session");
    let canonical = crate::model::id::format_canonical_session_id(
        crate::model::ConversationRecordKind::Session,
        &head,
        &tail,
    );
    sqlx::query_as::<_, (i64, Option<String>)>(
        "SELECT turn_index, usage_json FROM conversation_turns \
         WHERE session_id = ?1 ORDER BY turn_index",
    )
    .bind(head.as_slice())
    .fetch_all(service.db.pool())
    .await
    .expect("load cost turn usage")
    .into_iter()
    .map(|(idx, usage)| {
        (
            crate::model::id::derive_conversation_turn_id(&canonical, idx),
            usage,
        )
    })
    .collect()
}

fn hero_cost(dashboard: &UsageDashboardDto) -> f64 {
    dashboard
        .hero
        .costs_by_currency
        .iter()
        .find(|cost| cost.currency == "CNY")
        .map(|cost| cost.amount)
        .unwrap_or_default()
}

fn model<'a>(dashboard: &'a UsageDashboardDto, name: &str) -> &'a UsageModelBreakdownDto {
    dashboard
        .models
        .iter()
        .find(|model| model.model == name)
        .unwrap_or_else(|| panic!("model bucket {name} missing: {:?}", dashboard.models))
}

fn override_entry(base_model_id: &str, input_per_million: f64) -> ModelPriceEntryDto {
    ModelPriceEntryDto {
        provider: String::new(),
        model_patterns: vec![base_model_id.to_string()],
        currency: "CNY".to_string(),
        input_per_million,
        cache_read_per_million: 0.0,
        cache_write_per_million: 0.0,
        output_per_million: 0.0,
        reasoning_per_million: 0.0,
        raw_currency: None,
        raw_input_per_million: None,
        raw_output_per_million: None,
        raw_model: base_model_id.to_string(),
        matched_model_id: Some(base_model_id.to_string()),
        match_source: String::new(),
        has_custom_price: true,
        is_ignored: false,
        is_manual_rebind: false,
        tag_ids: Vec::new(),
    }
}

async fn query_dashboard(service: &AppService, filter: &UsageDashboardFilter) -> UsageDashboardDto {
    service
        .get_conversation_usage_dashboard(filter.clone())
        .await
        .expect("dashboard")
}

#[tokio::test(flavor = "multi_thread")]
async fn dashboard_costs_follow_pricing_rules_without_recalculation() {
    let root = std::env::temp_dir().join(format!(
        "assetiweave-usage-live-cost-{}",
        uuid::Uuid::new_v4()
    ));
    std::fs::create_dir_all(&root).unwrap();
    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open app service");
    service
        .set_model_pricing_exchange_rate(7.0)
        .await
        .expect("set rate 7");

    // 看板只读 conversation_turns.usage_json：两轮各 1M input，分别来自
    // 未匹配的 proxy-x 与走内置目录的 gpt-4o。
    let (canonical, head) = crate::test_support::seed_three_tier_session_sqlx(
        service.db.pool(),
        &crate::test_support::SeedSessionRow {
            kind: crate::model::ConversationRecordKind::Session,
            id_hint: "cost-session",
            source_id: "cost-src",
            adapter_id: "adapter-1",
            external_id: "cost-session",
            title: "S",
            started_at: Some("2026-11-20T10:00:00Z"),
            updated_at: Some("2026-11-20T10:00:00Z"),
            created_at: "2026-11-20T10:00:00Z",
            imported_at: "2026-11-20T10:00:00Z",
            ..Default::default()
        },
    )
    .await
    .expect("seed cost session");
    for (index, provider, model) in [(0, "proxy", "proxy-x"), (1, "openai", "gpt-4o")] {
        crate::test_support::seed_three_tier_turn_sqlx(
            service.db.pool(),
            &crate::test_support::SeedTurnRow {
                kind: crate::model::ConversationRecordKind::Session,
                session_id: head,
                canonical_session_id: &canonical,
                turn_index: index,
                prompt: "q",
                started_at: "2026-11-20T10:00:00Z",
                imported_at: "2026-11-20T10:00:00Z",
                model: Some(model),
                usage: crate::pricing::usage::TurnUsage::decode_json(&format!(
                    r#"{{"in":1000000,"p":"{provider}"}}"#
                )),
                ..Default::default()
            },
        )
        .await
        .expect("seed cost turn");
    }
    let usage_before = cost_turn_usage(&service).await;

    let filter = UsageDashboardFilter {
        time_range: Some("custom".to_string()),
        start_date: Some("2026-11-01".to_string()),
        end_date: Some("2026-11-30".to_string()),
        timezone_offset_minutes: Some(0),
        ..Default::default()
    };
    // 基线：proxy-x 未自定义无 API 价；gpt-4o 未自定义但有内置目录 API 价 2.5 USD/M × 7。
    let dashboard = query_dashboard(&service, &filter).await;
    assert!((hero_cost(&dashboard) - 17.5).abs() < 1e-9, "{dashboard:?}");
    assert_eq!(model(&dashboard, "proxy-x").cost, None);
    assert_eq!(model(&dashboard, "proxy-x").cost_basis, "none");
    // 明细自定义列严格不回落：gpt-4o 未自定义，cost 必须为 None，api_cost 为 17.5。
    assert_eq!(model(&dashboard, "gpt-4o").cost, None);
    assert_eq!(model(&dashboard, "gpt-4o").unit_price_per_million, None);
    assert!((model(&dashboard, "gpt-4o").api_cost.unwrap() - 17.5).abs() < 1e-9);

    // 设置自定义单价：100 CNY/M。
    service
        .save_model_price_entry(override_entry("proxy-x", 100.0))
        .await
        .expect("save custom");
    let dashboard = query_dashboard(&service, &filter).await;
    assert!(
        (hero_cost(&dashboard) - 117.5).abs() < 1e-9,
        "{dashboard:?}"
    );
    assert!((model(&dashboard, "proxy-x").cost.unwrap() - 100.0).abs() < 1e-9);
    assert_eq!(model(&dashboard, "proxy-x").cost_basis, "user_custom");
    assert_eq!(
        model(&dashboard, "proxy-x").matched_model_id.as_deref(),
        Some("proxy-x")
    );

    // 清空自定义价：恢复为无自定义价（无 API 价）→ 未定价。
    service
        .clear_model_custom_price("proxy-x".to_string())
        .await
        .expect("clear custom");
    let dashboard = query_dashboard(&service, &filter).await;
    assert!((hero_cost(&dashboard) - 17.5).abs() < 1e-9, "{dashboard:?}");
    assert_eq!(model(&dashboard, "proxy-x").cost, None);

    // 改绑到 gpt-4o：两行合并为一个底座，各按 gpt-4o API 现价计入汇总。
    service
        .rebind_model_pricing_alias("proxy-x".to_string(), Some("gpt-4o".to_string()))
        .await
        .expect("rebind");
    let dashboard = query_dashboard(&service, &filter).await;
    assert!((hero_cost(&dashboard) - 35.0).abs() < 1e-9, "{dashboard:?}");
    assert_eq!(dashboard.models.len(), 1, "{:?}", dashboard.models);
    let merged = model(&dashboard, "gpt-4o");
    assert_eq!(merged.requests_count, 2);
    assert_eq!(merged.cost, None);
    assert!((merged.api_cost.unwrap() - 35.0).abs() < 1e-9);
    assert_eq!(merged.api_cost_basis, "catalog_estimated");
    assert_eq!(
        merged.raw_models,
        vec!["gpt-4o".to_string(), "proxy-x".to_string()],
        "raw_models 按请求数排序展开"
    );

    // 忽略 proxy-x：计 ¥0.00 但归为已覆盖。
    service
        .set_model_pricing_ignored("proxy-x".to_string(), Some("proxy".to_string()), true)
        .await
        .expect("ignore");
    let dashboard = query_dashboard(&service, &filter).await;
    assert!((hero_cost(&dashboard) - 17.5).abs() < 1e-9, "{dashboard:?}");
    let ignored = model(&dashboard, "proxy-x");
    assert_eq!(ignored.cost, Some(0.0));
    assert_eq!(ignored.cost_basis, "ignored");
    assert_eq!(ignored.unit_price_per_million, Some(0.0));

    // 改汇率：USD API 价立即按新汇率折算。
    service
        .set_model_pricing_exchange_rate(8.0)
        .await
        .expect("set rate 8");
    let dashboard = query_dashboard(&service, &filter).await;
    assert!((hero_cost(&dashboard) - 20.0).abs() < 1e-9, "{dashboard:?}");
    assert!((model(&dashboard, "gpt-4o").api_cost.unwrap() - 20.0).abs() < 1e-9);

    assert_eq!(
        cost_turn_usage(&service).await,
        usage_before,
        "查询期实时算费不得回写任何用量行"
    );

    drop(service);
    std::fs::remove_dir_all(&root).ok();
}

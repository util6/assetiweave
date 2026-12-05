use super::*;
use crate::backend::domain::conversations::local_pricing::{
    normalize_raw_model, LocalBindingAction, LocalBindingRule, LocalPricingRow,
};

fn tag(id: &str, name: &str, tone: ModelTagTone) -> ModelTagDefinitionDto {
    ModelTagDefinitionDto {
        id: id.to_string(),
        name: name.to_string(),
        color_tone: tone,
    }
}

fn pricing_row(base: &str, tag_ids: &[&str]) -> LocalPricingRow {
    LocalPricingRow {
        base_model_id: base.to_string(),
        tag_ids: tag_ids.iter().map(|s| (*s).to_string()).collect(),
        ..Default::default()
    }
}

#[test]
fn normalize_name_trims_and_enforces_bounds() {
    assert_eq!(normalize_model_tag_name("  规划  ").unwrap(), "规划");
    assert!(normalize_model_tag_name("   ").is_err());

    let exactly_32 = "一".repeat(32);
    assert_eq!(normalize_model_tag_name(&exactly_32).unwrap(), exactly_32);

    let over_32 = "a".repeat(33);
    assert!(normalize_model_tag_name(&over_32).is_err());
}

#[test]
fn validate_and_dedup_orders_by_catalog_and_rejects_unknown() {
    let catalog = vec![
        tag("t_plan", "规划", ModelTagTone::Primary),
        tag("t_exec", "执行", ModelTagTone::Neutral),
        tag("t_fast", "极速", ModelTagTone::Create),
    ];

    let ordered = validate_and_dedup_tag_ids(
        &[
            " t_fast ".to_string(),
            "".to_string(),
            "t_plan".to_string(),
            "t_fast".to_string(),
        ],
        &catalog,
    )
    .expect("valid ids");
    assert_eq!(ordered, vec!["t_plan", "t_fast"]);

    let err = validate_and_dedup_tag_ids(&["t_missing".to_string()], &catalog)
        .expect_err("unknown id should fail");
    assert!(err.contains("t_missing"));
}

#[test]
fn json_codecs_handle_sparse_null_and_corrupt_inputs() {
    assert_eq!(encode_tag_ids_json(&[]), None);
    assert_eq!(encode_tag_ids_json(&["  ".to_string()]), None);
    assert_eq!(
        encode_tag_ids_json(&[" t1 ".to_string(), "t2".to_string(), "t1".to_string()]),
        Some(r#"["t1","t2"]"#.to_string())
    );

    assert!(parse_tag_ids_json(None).is_empty());
    assert!(parse_tag_ids_json(Some("not-json")).is_empty());
    assert_eq!(
        parse_tag_ids_json(Some(r#"["t1", " ", "t2", "t1"]"#)),
        vec!["t1", "t2"]
    );

    let catalog = vec![tag("t1", "规划", ModelTagTone::Primary)];
    let encoded = encode_model_tags_json(&catalog);
    assert_eq!(parse_model_tags_json(Some(&encoded)), catalog);
    assert!(parse_model_tags_json(Some("{bad")).is_empty());
}

#[test]
fn resolve_ordered_tags_filters_dangling_and_sorts_by_catalog() {
    let catalog = vec![
        tag("t1", "规划", ModelTagTone::Primary),
        tag("t2", "主力", ModelTagTone::Update),
        tag("t3", "执行", ModelTagTone::Neutral),
    ];
    let resolved = resolve_ordered_tags(
        &[
            "t3".to_string(),
            "deleted".to_string(),
            "t1".to_string(),
            "t3".to_string(),
        ],
        &catalog,
    );
    assert_eq!(
        resolved.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(),
        vec!["t1", "t3"]
    );
}

#[test]
fn aggregate_session_tags_prefers_non_system_turns_and_merges_variants() {
    let catalog = vec![
        tag("t_plan", "规划", ModelTagTone::Primary),
        tag("t_exec", "执行", ModelTagTone::Neutral),
    ];
    let resolver = LocalPricingResolver::new(
        7.0,
        vec![
            pricing_row("claude-opus-4.6", &["t_plan"]),
            pricing_row("gpt-4o-mini", &["t_exec"]),
        ],
        vec![
            LocalBindingRule {
                raw_model_norm: normalize_raw_model("ignored-model"),
                action: LocalBindingAction::Ignore,
            },
            LocalBindingRule {
                raw_model_norm: normalize_raw_model("alias-opus"),
                action: LocalBindingAction::Rebind("claude-opus-4.6".to_string()),
            },
        ],
    );

    let counts = vec![
        SessionModelCountInput {
            raw_model: "Claude Opus 4.6 (High)".to_string(),
            non_system_count: 2,
            total_count: 5,
        },
        SessionModelCountInput {
            raw_model: "alias-opus".to_string(),
            non_system_count: 1,
            total_count: 1,
        },
        SessionModelCountInput {
            // 仅有系统轮，在存在非系统轮的会话中必须被排除
            raw_model: "gpt-4o-mini".to_string(),
            non_system_count: 0,
            total_count: 4,
        },
        SessionModelCountInput {
            raw_model: "ignored-model".to_string(),
            non_system_count: 3,
            total_count: 3,
        },
    ];

    let summary = aggregate_session_model_tags(&counts, &resolver, &catalog);
    assert_eq!(summary.len(), 1);
    assert_eq!(summary[0].id, "t_plan");
    assert_eq!(summary[0].turn_count, 3);
    assert_eq!(summary[0].matched_models, vec!["claude-opus-4.6"]);
}

#[test]
fn aggregate_session_tags_falls_back_to_all_turns_when_only_system_turns_exist() {
    let catalog = vec![
        tag("t_plan", "规划", ModelTagTone::Primary),
        tag("t_exec", "执行", ModelTagTone::Neutral),
    ];
    let resolver = LocalPricingResolver::new(
        7.0,
        vec![pricing_row("gpt-4o-mini", &["t_exec", "t_plan"])],
        vec![],
    );

    let counts = vec![SessionModelCountInput {
        raw_model: "gpt-4o-mini".to_string(),
        non_system_count: 0,
        total_count: 4,
    }];

    let summary = aggregate_session_model_tags(&counts, &resolver, &catalog);
    assert_eq!(summary.len(), 2);
    // 严格按 catalog 顺序排序（t_plan 在前，t_exec 在后）
    assert_eq!(summary[0].id, "t_plan");
    assert_eq!(summary[0].turn_count, 4);
    assert_eq!(summary[1].id, "t_exec");
    assert_eq!(summary[1].turn_count, 4);
}

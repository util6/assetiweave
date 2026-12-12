use agent_contracts::{DriverKind, ProviderInstanceId};

use super::*;

fn id(raw: &str) -> ProviderInstanceId {
    ProviderInstanceId::parse(raw).expect("id")
}

fn env<'a>(plan: &'a GatewayInstancePlan, name: &str) -> Option<&'a ProviderEnvVar> {
    plan.env_overrides
        .iter()
        .find(|variable| variable.name == name)
}

#[test]
fn the_registry_ships_the_eight_plans_plus_the_native_api_key_mode() {
    assert_eq!(BUILTIN_TEMPLATES.len(), 9);
    for expected in [
        "zhipu-glm-coding-plan",
        "aliyun-bailian-qwen-coding-plan",
        "kimi-for-coding",
        "minimax",
        "deepseek",
        "openrouter",
        "anthropic-compatible",
        "openai-responses-compatible",
        "native-api-key",
    ] {
        assert!(template(expected).is_some(), "missing template {expected}");
    }
}

#[test]
fn a_claude_gateway_instance_gets_the_endpoint_token_timeout_and_no_server_side_websearch() {
    let template = template("zhipu-glm-coding-plan").expect("template");
    let plan = plan_instance(
        template,
        &DriverKind::Claude,
        &id("glm-work"),
        None,
        "sk-test",
        None,
    )
    .expect("plan");

    assert_eq!(plan.base_url, "https://open.bigmodel.cn/api/anthropic");
    let token = env(&plan, "ANTHROPIC_AUTH_TOKEN").expect("token row");
    assert!(token.sensitive, "the key row must be sensitive");
    assert!(token.value.is_empty(), "the key must never be a literal");
    assert_eq!(token.secret_ref.as_deref(), Some("ANTHROPIC_AUTH_TOKEN"));
    assert_eq!(
        plan.env_secrets
            .get("ANTHROPIC_AUTH_TOKEN")
            .map(String::as_str),
        Some("sk-test")
    );
    assert_eq!(
        env(&plan, "ANTHROPIC_BASE_URL").map(|row| row.value.as_str()),
        Some("https://open.bigmodel.cn/api/anthropic")
    );
    assert_eq!(
        env(&plan, "API_TIMEOUT_MS").map(|row| row.value.as_str()),
        Some(CLAUDE_GATEWAY_TIMEOUT_MS)
    );
    assert_eq!(plan.launch_args, vec!["--disallowedTools", "WebSearch"]);
    assert_eq!(plan.driver_config["route"], json!("local"));
}

#[test]
fn a_codex_gateway_instance_declares_its_provider_in_its_own_overlay() {
    let template = template("openai-responses-compatible").expect("template");
    let plan = plan_instance(
        template,
        &DriverKind::Codex,
        &id("gw-one"),
        Some("https://gw.example.com/v1/"),
        "sk-gw",
        Some("model = \"gpt-5\"\n"),
    )
    .expect("plan");

    assert_eq!(plan.base_url, "https://gw.example.com/v1");
    let (name, contents) = plan.overlay_files.first().expect("overlay config");
    assert_eq!(name, "config.toml");
    assert!(
        contents.contains("model = \"gpt-5\""),
        "the seed is preserved"
    );
    assert!(contents.contains("[model_providers.\"custom:gw-one\"]"));
    assert!(contents.contains("wire_api = \"responses\""));
    assert!(contents.contains("requires_openai_auth = false"));
    assert!(contents.contains("env_key = \"ASSETIWEAVE_GATEWAY_API_KEY\""));
    assert_eq!(
        plan.launch_args,
        vec!["-c", "model_provider=\"custom:gw-one\""]
    );
}

#[test]
fn re_applying_a_template_never_appends_a_duplicate_provider_table() {
    let template = template("openai-responses-compatible").expect("template");
    let first = plan_instance(
        template,
        &DriverKind::Codex,
        &id("gw-one"),
        Some("https://gw.example.com"),
        "sk",
        None,
    )
    .expect("plan");
    let seeded = first.overlay_files[0].1.clone();
    let second = plan_instance(
        template,
        &DriverKind::Codex,
        &id("gw-one"),
        Some("https://gw.example.com"),
        "sk",
        Some(&seeded),
    )
    .expect("plan");
    assert_eq!(
        second.overlay_files[0]
            .1
            .matches("[model_providers.")
            .count(),
        1
    );
}

#[test]
fn a_template_that_needs_a_base_url_refuses_to_create_an_endpointless_instance() {
    let template = template("anthropic-compatible").expect("template");
    let error = plan_instance(template, &DriverKind::Claude, &id("x"), None, "sk", None)
        .expect_err("must refuse");
    assert!(error.to_string().contains("base URL"));
}

#[test]
fn an_empty_api_key_is_refused() {
    let template = template("deepseek").expect("template");
    let error = plan_instance(template, &DriverKind::Claude, &id("x"), None, "   ", None)
        .expect_err("must refuse");
    assert!(error.to_string().contains("API key"));
}

#[test]
fn a_template_cannot_be_mounted_on_a_host_it_does_not_declare() {
    let template = template("zhipu-glm-coding-plan").expect("template");
    let error = plan_instance(template, &DriverKind::Codex, &id("x"), None, "sk", None)
        .expect_err("must refuse");
    assert!(error.to_string().contains("cannot be mounted"));
}

#[test]
fn the_native_api_key_mode_injects_a_key_and_rewrites_no_endpoint() {
    let template = template("native-api-key").expect("template");
    let antigravity = plan_instance(
        template,
        &DriverKind::Antigravity,
        &id("ag-key"),
        None,
        "sk",
        None,
    )
    .expect("plan");
    assert!(antigravity.base_url.is_empty());
    assert!(antigravity.overlay_files.is_empty());
    assert!(antigravity.launch_args.is_empty());
    assert_eq!(
        antigravity
            .env_secrets
            .get("GEMINI_API_KEY")
            .map(String::as_str),
        Some("sk")
    );

    let codex = plan_instance(
        template,
        &DriverKind::Codex,
        &id("cx-key"),
        None,
        "sk-openai",
        None,
    )
    .expect("codex plan");
    assert!(codex.base_url.is_empty());
    assert!(codex.overlay_files.is_empty());
    assert!(codex.launch_args.is_empty());
    assert_eq!(
        codex.env_secrets.get("OPENAI_API_KEY").map(String::as_str),
        Some("sk-openai")
    );
    assert!(!codex.env_secrets.contains_key("ANTHROPIC_API_KEY"));
}

#[test]
fn a_base_url_override_wins_over_the_template_default() {
    let template = template("deepseek").expect("template");
    let plan = plan_instance(
        template,
        &DriverKind::Claude,
        &id("x"),
        Some("https://proxy.internal/anthropic"),
        "sk",
        None,
    )
    .expect("plan");
    assert_eq!(plan.base_url, "https://proxy.internal/anthropic");
}

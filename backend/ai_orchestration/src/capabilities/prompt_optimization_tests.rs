use super::*;
use crate::test_support::{ok_resp, test_ctx, FakePort};

#[tokio::test]
async fn prompt_optimization_layers_custom_instructions_and_repairs_dropped_placeholder() {
    let dropped_first = serde_json::json!({
        "segments": [{ "id": "s0", "text": "Refine prompt without token" }]
    })
    .to_string();
    let repaired_second = serde_json::json!({
        "segments": [{ "id": "s0", "text": "Refine prompt keeping __AIW_PH_0__ and __AIW_PH_1__" }]
    })
    .to_string();
    let port =
        FakePort::with_ok_responses(vec![ok_resp(&dropped_first), ok_resp(&repaired_second)]);
    let (_dir, ctx) = test_ctx(
        port.clone(),
        serde_json::json!({
            "aiBusinessBindings": {
                "prompt.optimization": { "providerInstanceId": "inst-a", "modelId": "m1" }
            },
            "promptOptimization": {
                "customInstructions": "Always be concise."
            }
        }),
    )
    .await;

    let cap = PromptOptimizationCapability::new();
    let input = PromptOptimizationInput {
        text: "Improve `cargo test` for {{repo}}\n\n```sh\necho keep-me\n```".to_string(),
        custom_instructions: None,
        context: Some("CLI tool".to_string()),
    };
    let output = cap.run(&ctx, input).await.expect("repair succeeds");
    assert_eq!(
        output.optimized_text,
        "Refine prompt keeping `cargo test` and {{repo}}\n\n```sh\necho keep-me\n```"
    );

    let reqs = port.requests.lock().expect("lock");
    assert_eq!(reqs.len(), 2);
    let first_input = reqs[0].structured_input.as_ref().expect("structured input");
    assert!(first_input
        .system_instruction
        .as_deref()
        .is_some_and(|s| s.contains("IMMUTABLE CONTRACT")));
    assert!(reqs[0]
        .prompt
        .contains("<user_custom_instructions>\nAlways be concise.\n</user_custom_instructions>"));
    assert!(reqs[0].prompt.contains("<context>\nCLI tool\n</context>"));
    assert!(reqs[1].prompt.contains("dropped placeholder"));
}

#[tokio::test]
async fn prompt_optimization_short_circuits_code_only_input() {
    let port = FakePort::with_ok_responses(vec![]);
    let (_dir, ctx) = test_ctx(port.clone(), serde_json::json!({})).await;
    let cap = PromptOptimizationCapability::new();
    let code_only = "```rust\nfn x() {}\n```\n";
    let output = cap
        .run(
            &ctx,
            PromptOptimizationInput {
                text: code_only.to_string(),
                custom_instructions: None,
                context: None,
            },
        )
        .await
        .expect("short-circuit succeeds");
    assert_eq!(output.optimized_text, code_only);
    assert!(port.requests.lock().expect("lock").is_empty());
}

#[test]
fn prompt_optimization_input_accepts_legacy_prompt_alias() {
    let parsed: PromptOptimizationInput = serde_json::from_value(serde_json::json!({
        "prompt": "legacy field",
        "custom_instructions": "keep tone"
    }))
    .expect("deserialize alias");
    assert_eq!(parsed.text, "legacy field");
    assert_eq!(parsed.custom_instructions.as_deref(), Some("keep tone"));
}

use super::*;
use crate::runtime::AiOrchestrationRuntime;
use crate::service::AiOrchestrationService;
use crate::test_support::{ok_resp, test_ctx, FakePort};
use asset_core::tasks::TaskKind;

#[tokio::test]
async fn card_translation_protects_placeholders_and_repairs_once() {
    let bad = serde_json::json!({
        "segments": [{ "id": "s0", "text": "运行测试" }]
    })
    .to_string();
    let fixed = serde_json::json!({
        "segments": [{ "id": "s0", "text": "运行 __AIW_PH_0__" }]
    })
    .to_string();
    let port = FakePort::with_ok_responses(vec![ok_resp(&bad), ok_resp(&fixed)]);
    let (_dir, ctx) = test_ctx(
        port.clone(),
        serde_json::json!({
            "aiBusinessBindings": {
                "translation.card": { "providerInstanceId": "inst-a", "modelId": "m1" }
            },
            "conversationTranslation": {
                "targetLanguage": "简体中文",
                "customInstructions": "Keep CLI flags unchanged."
            }
        }),
    )
    .await;

    let cap = CardTranslationCapability::new();
    let output = cap
        .run(
            &ctx,
            CardTranslationInput {
                text: "Run `pnpm test`\n\n```sh\necho ok\n```".to_string(),
                target_language: None,
                custom_instructions: None,
                part_id: None,
                record_kind: None,
                persist: Some(false),
            },
        )
        .await
        .expect("repaired translation");
    assert_eq!(
        output.translated_text,
        "运行 `pnpm test`\n\n```sh\necho ok\n```"
    );
    assert!(!output.persisted);

    let reqs = port.requests.lock().expect("lock");
    assert_eq!(reqs.len(), 2);
    assert!(reqs[0]
        .prompt
        .contains("<target_language_json>\"简体中文\"</target_language_json>"));
    assert!(reqs[0].prompt.contains("Keep CLI flags unchanged."));
    assert!(reqs[1].prompt.contains("dropped placeholder"));
}

#[tokio::test]
async fn card_translation_short_circuits_code_only_card() {
    let port = FakePort::with_ok_responses(vec![]);
    let (_dir, ctx) = test_ctx(port.clone(), serde_json::json!({})).await;
    let cap = CardTranslationCapability::new();
    let code = "```rust\nlet x = 1;\n```\n";
    let output = cap
        .run(
            &ctx,
            CardTranslationInput {
                text: code.to_string(),
                target_language: Some("English".to_string()),
                custom_instructions: None,
                part_id: None,
                record_kind: None,
                persist: Some(false),
            },
        )
        .await
        .expect("code-only short-circuit");
    assert_eq!(output.translated_text, code);
    assert!(!output.persisted);
    assert!(port.requests.lock().expect("lock").is_empty());
}

#[tokio::test]
async fn start_card_translation_task_uses_silent_three_stage_pipeline() {
    let ok = serde_json::json!({
        "segments": [{ "id": "s0", "text": "你好世界" }]
    })
    .to_string();
    let port = FakePort::with_ok_responses(vec![ok_resp(&ok)]);
    let (_dir, ctx) = test_ctx(
        port,
        serde_json::json!({
            "aiBusinessBindings": {
                "translation.card": { "providerInstanceId": "inst-a", "modelId": "m1" }
            }
        }),
    )
    .await;
    let service = AiOrchestrationService::new(
        ctx.kernel().clone(),
        AiOrchestrationRuntime::new(),
        ctx.skills().clone(),
        ctx.conversations().clone(),
        ctx.conversation_search().clone(),
        ctx.memory().clone(),
    );

    let view = service
        .start_card_translation_task(CardTranslationInput {
            text: "Hello world".to_string(),
            target_language: Some("简体中文".to_string()),
            custom_instructions: None,
            part_id: None,
            record_kind: None,
            persist: Some(false),
        })
        .expect("start task");

    assert!(!view.user_visible);
    assert_eq!(
        view.kind,
        format!("{:?}", TaskKind::AiExecution).to_ascii_lowercase()
    );
    let stage_ids: Vec<&str> = view.stages.iter().map(|s| s.id.as_str()).collect();
    assert_eq!(
        stage_ids,
        vec![
            asset_core::tasks::stages::TRANSLATION_PREPARE,
            asset_core::tasks::stages::TRANSLATION_DISPATCH,
            asset_core::tasks::stages::TRANSLATION_COMMIT,
        ]
    );
    assert!(view.capabilities.cancellable);

    // Wait briefly for the spawned pipeline task to reach terminal state.
    let mut final_snap = None;
    for _ in 0..50 {
        if let Some(snap) = ctx.kernel().task_runtime().get(&view.id) {
            if snap.state.is_terminal() {
                final_snap = Some(snap);
                break;
            }
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    let snap = final_snap.expect("task completed");
    assert_eq!(snap.state, asset_core::tasks::TaskState::Succeeded);
    assert_eq!(snap.result.expect("result")["translated_text"], "你好世界");
}

#[test]
fn persist_true_requires_part_id_and_record_kind() {
    let settings = BackendSettings::default();
    let err = CardTranslationCapability::validate_input(
        &settings,
        &CardTranslationInput {
            text: "hello".to_string(),
            target_language: None,
            custom_instructions: None,
            part_id: None,
            record_kind: None,
            persist: Some(true),
        },
    )
    .expect_err("must require partId");
    assert_eq!(err.code(), "validation_error");
}

use super::*;
use crate::test_support::{ok_resp, test_ctx, FakePort};

#[tokio::test]
async fn session_title_happy_path() {
    let port = FakePort::with_ok_responses(vec![ok_resp(
        &serde_json::json!({ "title": "统一 AI 编排底座设计" }).to_string(),
    )]);
    let (_dir, ctx) = test_ctx(
        port,
        serde_json::json!({
            "aiBusinessBindings": {
                "prompt.optimization": { "providerInstanceId": "inst-a", "modelId": "m1" }
            }
        }),
    )
    .await;
    let out = SessionTitleCapability::new()
        .run(
            &ctx,
            SessionTitleInput {
                first_prompt: "帮我设计统一的 AI 编排底座".to_string(),
                summary: Some("讨论 ADR-0031".to_string()),
                max_chars: Some(24),
            },
        )
        .await
        .expect("title generated");
    assert_eq!(out.title, "统一 AI 编排底座设计");
}

#[tokio::test]
async fn session_title_repairs_quoted_multiline_and_overlong_output() {
    let bad = serde_json::json!({
        "title": "\"第一行\n第二行很长很长很长很长\""
    })
    .to_string();
    let fixed = serde_json::json!({
        "title": "重构翻译流水线"
    })
    .to_string();
    let port = FakePort::with_ok_responses(vec![ok_resp(&bad), ok_resp(&fixed)]);
    let (_dir, ctx) = test_ctx(
        port.clone(),
        serde_json::json!({
            "aiBusinessBindings": {
                "prompt.optimization": { "providerInstanceId": "inst-a", "modelId": "m1" }
            }
        }),
    )
    .await;
    let out = SessionTitleCapability::new()
        .run(
            &ctx,
            SessionTitleInput {
                first_prompt: "Refactor translation pipeline".to_string(),
                summary: None,
                max_chars: Some(12),
            },
        )
        .await
        .expect("repair succeeds");
    assert_eq!(out.title, "重构翻译流水线");
    let reqs = port.requests.lock().expect("lock");
    assert_eq!(reqs.len(), 2);
    assert!(reqs[1].prompt.contains("single line"));
    assert!(reqs[1].prompt.contains("surrounding quotes"));
    assert!(reqs[1].prompt.contains("exceeds max_chars"));
}

#[tokio::test]
async fn session_title_rejects_empty_input() {
    let port = FakePort::with_ok_responses(vec![]);
    let (_dir, ctx) = test_ctx(port, serde_json::json!({})).await;
    let err = SessionTitleCapability::new()
        .run(
            &ctx,
            SessionTitleInput {
                first_prompt: "   ".to_string(),
                summary: None,
                max_chars: None,
            },
        )
        .await
        .expect_err("empty input rejected");
    assert_eq!(err.code(), "validation_error");
}

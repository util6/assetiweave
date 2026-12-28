use super::*;
use crate::test_support::{ok_resp, test_ctx, FakePort};

#[tokio::test]
async fn context_handoff_happy_path_and_trimming() {
    let payload = serde_json::json!({
        "goal": "  Land ADR-0031 Wave 2  ",
        "keyDecisions": ["Use TaskPipeline for translation.card", "  "],
        "verifiedFindings": ["zero residue grep passed"],
        "openQuestions": [],
        "nextSteps": ["Start Wave 3 run ledger"]
    })
    .to_string();
    let port = FakePort::with_ok_responses(vec![ok_resp(&payload)]);
    let (_dir, ctx) = test_ctx(
        port,
        serde_json::json!({
            "aiBusinessBindings": {
                "memory.cognition": { "providerInstanceId": "inst-a", "modelId": "m1" }
            }
        }),
    )
    .await;
    let out = ContextHandoffCapability::new()
        .run(
            &ctx,
            ContextHandoffInput {
                session_snapshot: "Completed T04 and T05.".to_string(),
                goal_hint: Some("Wave 2".to_string()),
                target_audience: Some("next agent".to_string()),
            },
        )
        .await
        .expect("handoff generated");
    assert_eq!(out.goal, "Land ADR-0031 Wave 2");
    assert_eq!(
        out.key_decisions,
        vec!["Use TaskPipeline for translation.card"]
    );
    assert_eq!(out.verified_findings, vec!["zero residue grep passed"]);
    assert_eq!(out.next_steps, vec!["Start Wave 3 run ledger"]);
}

#[tokio::test]
async fn context_handoff_repairs_empty_goal_and_missing_sections() {
    let bad = serde_json::json!({
        "goal": "   ",
        "keyDecisions": [],
        "verifiedFindings": [],
        "openQuestions": [],
        "nextSteps": []
    })
    .to_string();
    let fixed = serde_json::json!({
        "goal": "Complete Wave 2",
        "keyDecisions": [],
        "verifiedFindings": ["tests passed"],
        "openQuestions": [],
        "nextSteps": ["Plan Wave 3"]
    })
    .to_string();
    let port = FakePort::with_ok_responses(vec![ok_resp(&bad), ok_resp(&fixed)]);
    let (_dir, ctx) = test_ctx(
        port.clone(),
        serde_json::json!({
            "aiBusinessBindings": {
                "memory.cognition": { "providerInstanceId": "inst-a", "modelId": "m1" }
            }
        }),
    )
    .await;
    let out = ContextHandoffCapability::new()
        .run(
            &ctx,
            ContextHandoffInput {
                session_snapshot: "snapshot text".to_string(),
                goal_hint: None,
                target_audience: None,
            },
        )
        .await
        .expect("repair succeeds");
    assert_eq!(out.goal, "Complete Wave 2");
    let reqs = port.requests.lock().expect("lock");
    assert_eq!(reqs.len(), 2);
    assert!(reqs[1].prompt.contains("goal must not be empty"));
}

#[tokio::test]
async fn context_handoff_rejects_empty_snapshot() {
    let port = FakePort::with_ok_responses(vec![]);
    let (_dir, ctx) = test_ctx(port, serde_json::json!({})).await;
    let err = ContextHandoffCapability::new()
        .run(
            &ctx,
            ContextHandoffInput {
                session_snapshot: "  ".to_string(),
                goal_hint: None,
                target_audience: None,
            },
        )
        .await
        .expect_err("empty snapshot rejected");
    assert_eq!(err.code(), "validation_error");
}

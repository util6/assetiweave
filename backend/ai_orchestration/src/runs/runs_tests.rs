use asset_core::contracts::StateDomain;
use asset_core::db::load_state_revisions_sqlx;

use super::*;

async fn temp_pool() -> (tempfile::TempDir, sqlx::SqlitePool) {
    let dir = tempfile::tempdir().expect("tempdir");
    let db_path = dir.path().join("app.db");
    let db =
        asset_core::db::open_migrated_database(&db_path, asset_core::db::DatabasePoolProfile::Cli)
            .await
            .expect("open migrated db");
    (dir, db.pool().clone())
}

#[tokio::test]
async fn runs_lifecycle_cancel_and_state_revision_tracking() {
    let (_dir, pool) = temp_pool().await;
    let before = load_state_revisions_sqlx(&pool)
        .await
        .expect("revisions")
        .revision(StateDomain::Orchestration);

    let run = create_run(
        &pool,
        &NewRunInput {
            id: None,
            capability_id: "memory.cognition",
            trigger_kind: RunTriggerKind::Cli,
            provider_instance_id: Some("inst-a"),
            model_id: Some("m1"),
            summary_json: serde_json::json!({ "batches": 2 }),
        },
    )
    .await
    .expect("create run");
    assert_eq!(run.status, RunStatus::Queued);

    let running = transition_run(&pool, &run.id, RunStatus::Running, None, None, None)
        .await
        .expect("queued -> running");
    assert_eq!(running.status, RunStatus::Running);

    let task = create_run_task(
        &pool,
        &NewRunTaskInput {
            id: None,
            run_id: &run.id,
            task_key: "batch-0",
            ordinal: 0,
            cursor_json: None,
            payload_json: serde_json::json!({ "sessions": ["s1"] }),
        },
    )
    .await
    .expect("create task");
    let task_running =
        transition_run_task(&pool, &task.id, RunTaskStatus::Running, None, None, None)
            .await
            .expect("pending -> running");
    assert_eq!(task_running.status, RunTaskStatus::Running);

    let attempt = record_run_attempt(
        &pool,
        &NewRunAttemptInput {
            run_id: &run.id,
            task_id: Some(&task.id),
            attempt_no: 1,
            provider_instance_id: Some("inst-a"),
            model_id: Some("m1"),
            structured_output_mode: Some("prompt_json_fallback"),
            stop_reason: Some("stop"),
            repair_count: 1,
            elapsed_ms: Some(42),
            usage_json: None,
            error_code: None,
            error_message: None,
        },
    )
    .await
    .expect("record attempt");
    assert_eq!(attempt.repair_count, 1);

    let gate = create_run_gate(
        &pool,
        &NewRunGateInput {
            run_id: &run.id,
            task_id: Some(&task.id),
            gate_kind: "memory_commit",
            proposal_json: serde_json::json!({ "nodes": 1 }),
            idempotency_key: "idem-1",
        },
    )
    .await
    .expect("create gate");

    let cancelled = cancel_run(&pool, &run.id).await.expect("cancel run");
    assert_eq!(cancelled.status, RunStatus::Cancelled);
    assert!(cancelled.finished_at.is_some());

    // Idempotent cancel does not fail.
    let cancelled_again = cancel_run(&pool, &run.id).await.expect("cancel again");
    assert_eq!(cancelled_again.status, RunStatus::Cancelled);

    // Illegal transition from terminal status rejected.
    let illegal = transition_run(&pool, &run.id, RunStatus::Succeeded, None, None, None)
        .await
        .expect_err("cancelled -> succeeded forbidden");
    assert_eq!(illegal.code(), "conflict");

    let detail = get_run_detail(&pool, &run.id).await.expect("detail");
    assert_eq!(detail.tasks[0].status, RunTaskStatus::Cancelled);
    assert!(super::state_machine::is_task_terminal(
        detail.tasks[0].status
    ));
    assert!(!super::state_machine::is_task_terminal(
        RunTaskStatus::Running
    ));
    assert_eq!(detail.gates[0].id, gate.id);
    assert_eq!(detail.gates[0].status, GateStatus::Expired);
    assert_eq!(detail.attempts.len(), 1);

    let after = load_state_revisions_sqlx(&pool)
        .await
        .expect("revisions after")
        .revision(StateDomain::Orchestration);
    assert_eq!(after, before + 7);
}

#[tokio::test]
async fn gate_decisions_are_idempotent_and_reject_conflicts() {
    let (_dir, pool) = temp_pool().await;
    let run = create_run(
        &pool,
        &NewRunInput {
            id: None,
            capability_id: "memory.cognition",
            trigger_kind: RunTriggerKind::Manual,
            provider_instance_id: None,
            model_id: None,
            summary_json: serde_json::json!({}),
        },
    )
    .await
    .expect("create run");
    let gate = create_run_gate(
        &pool,
        &NewRunGateInput {
            run_id: &run.id,
            task_id: None,
            gate_kind: "confirm",
            proposal_json: serde_json::json!({ "ok": true }),
            idempotency_key: "gate-idem-key",
        },
    )
    .await
    .expect("create gate");

    let rev_before = load_state_revisions_sqlx(&pool)
        .await
        .expect("rev")
        .revision(StateDomain::Orchestration);

    let first = decide_gate(
        &pool,
        &GateDecideParams {
            gate_id: gate.id.clone(),
            decision: GateDecision::Approve,
            note: Some("lgtm".to_string()),
        },
    )
    .await
    .expect("approve");
    assert!(!first.idempotent_replay);
    assert_eq!(first.gate.status, GateStatus::Approved);

    let rev_after_first = load_state_revisions_sqlx(&pool)
        .await
        .expect("rev")
        .revision(StateDomain::Orchestration);
    assert_eq!(rev_after_first, rev_before + 1);

    // Repeating same decision returns idempotent_replay=true without bumping revision.
    let replay = decide_gate(
        &pool,
        &GateDecideParams {
            gate_id: gate.id.clone(),
            decision: GateDecision::Approve,
            note: Some("again".to_string()),
        },
    )
    .await
    .expect("idempotent replay");
    assert!(replay.idempotent_replay);
    let rev_after_replay = load_state_revisions_sqlx(&pool)
        .await
        .expect("rev")
        .revision(StateDomain::Orchestration);
    assert_eq!(rev_after_replay, rev_after_first);

    // Opposite decision is rejected with conflict.
    let err = decide_gate(
        &pool,
        &GateDecideParams {
            gate_id: gate.id,
            decision: GateDecision::Reject,
            note: None,
        },
    )
    .await
    .expect_err("opposite decision rejected");
    assert_eq!(err.code(), "conflict");
}

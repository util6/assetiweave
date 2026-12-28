use asset_core::contracts::StateDomain;
use asset_core::db::load_state_revisions_sqlx;

use super::*;
use crate::runs::{list_runs, RunListParams};
use crate::test_support::{test_ctx, FakePort};

#[tokio::test]
async fn automation_crud_toggle_and_zero_cost_precheck_short_circuit() {
    let port = FakePort::with_ok_responses(Vec::new());
    let (_dir, ctx) = test_ctx(port.clone(), serde_json::json!({})).await;
    let pool = ctx.kernel().pool();

    let before_rev = load_state_revisions_sqlx(pool)
        .await
        .expect("rev")
        .revision(StateDomain::Orchestration);

    let created = create_automation(
        pool,
        &CreateAutomationParams {
            capability_id: MEMORY_COGNITION_CAPABILITY_ID.to_string(),
            name: "Nightly memory distillation".to_string(),
            enabled: false,
            schedule_expr: Some("0 3 * * *".to_string()),
            precheck_kind: "memory_unprocessed_sessions".to_string(),
            config_json: serde_json::json!({}),
        },
    )
    .await
    .expect("create automation");
    assert!(!created.enabled);

    // Disabled automation MUST short-circuit before running precheck or LLM.
    let disabled_skip = trigger_automation(
        &ctx,
        &AutomationTriggerParams {
            automation_id: created.id.clone(),
            force: false,
        },
    )
    .await
    .expect("disabled automation skips cleanly");
    assert!(!disabled_skip.triggered);
    assert_eq!(
        disabled_skip.skipped_reason.as_deref(),
        Some("automation_disabled")
    );
    assert!(disabled_skip.automation.last_checked_at.is_none());

    let enabled = set_automation_enabled(pool, &created.id, true)
        .await
        .expect("enable");
    assert!(enabled.enabled);

    let listed = list_automations(
        pool,
        &AutomationListParams {
            capability_id: Some(MEMORY_COGNITION_CAPABILITY_ID.to_string()),
            enabled_only: true,
        },
    )
    .await
    .expect("list");
    assert_eq!(listed.len(), 1);

    // Precheck finds zero unprocessed sessions -> ZERO LLM calls and ZERO runs created!
    let skipped = trigger_automation(
        &ctx,
        &AutomationTriggerParams {
            automation_id: created.id.clone(),
            force: false,
        },
    )
    .await
    .expect("precheck skip succeeds");
    assert!(!skipped.triggered);
    assert!(!skipped.precheck_passed);
    assert_eq!(
        skipped.skipped_reason.as_deref(),
        Some("precheck_no_new_data")
    );
    assert!(skipped.automation.last_checked_at.is_some());
    assert!(skipped.automation.last_triggered_at.is_none());
    assert!(port.requests.lock().expect("lock").is_empty());
    assert!(
        list_runs(ctx.kernel().read_pool(), &RunListParams::default())
            .await
            .expect("runs")
            .is_empty()
    );

    let after_rev = load_state_revisions_sqlx(pool)
        .await
        .expect("rev after")
        .revision(StateDomain::Orchestration);
    assert_eq!(after_rev, before_rev + 3);
}

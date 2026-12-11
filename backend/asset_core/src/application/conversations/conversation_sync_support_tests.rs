use super::*;
use crate::backend::application::conversations::conversation_sync_pipeline::ConversationSyncOptions;
use crate::backend::domain::{
    ConversationAdapter, ConversationAdapterKind, ConversationAdapterTrustState,
    ConversationSourceKind, ConversationStream, ConversationSyncMode,
};
use crate::backend::infrastructure::tasks::{
    ExternalRegistrationOutcome, StageStatus, TaskKind, TaskSpec,
};
use std::fs;
use std::path::Path;

fn write_test_script(dir: &Path, name: &str, body: &str) -> std::path::PathBuf {
    use std::os::unix::fs::PermissionsExt;

    let path = dir.join(name);
    fs::write(&path, body).expect("write executable script");
    let mut permissions = fs::metadata(&path)
        .expect("read script metadata")
        .permissions();
    permissions.set_mode(0o755);
    fs::set_permissions(&path, permissions).expect("set script permissions");
    path
}

/// 夹具与 `conversation_sync_pipeline_tests.rs` 同构：自己写清单的适配器必须
/// 同时声明 `content_hash` / `trusted_hash`，指纹复用生产校验器。
fn trust_fixture_adapter(adapter: &mut ConversationAdapter, manifest_path: &Path) {
    let hash =
        crate::backend::infrastructure::conversations::external::validate_external_adapter_manifest(
            &manifest_path.to_string_lossy(),
        )
        .map(|validation| validation.content_hash)
        .expect("validate fixture adapter manifest");
    adapter.content_hash = Some(hash.clone());
    adapter.trusted_hash = Some(hash);
}

struct Fixture {
    adapter_id: String,
    source_id: String,
    root: std::path::PathBuf,
}

/// 造一个能被 sync 命中的适配器 + 数据流，并让它的轮次带上 `model`
/// （收尾查价台账 `local_model_bindings` 是否写入，是查价块跑没跑的观测点）。
#[cfg(unix)]
async fn install_fixture(service: &AppService, label: &str) -> Fixture {
    install_fixture_with_script(service, label, FAST_SCRIPT).await
}

/// 每轮读取睡 1s 的慢适配器：用于验证预算到点后的取消/超时语义。
#[cfg(unix)]
async fn install_slow_fixture(service: &AppService, label: &str) -> Fixture {
    install_fixture_with_script(service, label, SLOW_SCRIPT).await
}

const FAST_SCRIPT: &str = r#"#!/bin/sh
request=$(cat)
case "$request" in
  *list_sessions*)
    printf '%s\n' '{"type":"item","item":{"kind":"session_descriptor","external_id":"presync-1","version_token":"v1"}}'
    printf '%s\n' '{"type":"complete","item":{"session_count":1,"snapshot_complete":true}}'
    ;;
  *)
    printf '%s\n' '{"type":"item","item":{"kind":"session","session":{"external_id":"presync-1","source_fingerprint":"v1","turns":[{"external_id":"turn-1","turn_index":0,"user_text":"hello","model":"presync-probe-model","parts":[]}]}}}'
    printf '%s\n' '{"type":"complete","item":{"session_count":1}}'
    ;;
esac
"#;

const SLOW_SCRIPT: &str = r#"#!/bin/sh
request=$(cat)
case "$request" in
  *list_sessions*)
    printf '%s\n' '{"type":"item","item":{"kind":"session_descriptor","external_id":"presync-slow-1","version_token":"v1"}}'
    printf '%s\n' '{"type":"complete","item":{"session_count":1,"snapshot_complete":true}}'
    ;;
  *)
    sleep 4
    printf '%s\n' '{"type":"item","item":{"kind":"session","session":{"external_id":"presync-slow-1","source_fingerprint":"v1","turns":[{"external_id":"turn-1","turn_index":0,"user_text":"hello","parts":[]}]}}}'
    printf '%s\n' '{"type":"complete","item":{"session_count":1}}'
    ;;
esac
"#;

#[cfg(unix)]
async fn install_fixture_with_script(
    service: &AppService,
    label: &str,
    script_content: &str,
) -> Fixture {
    let root = std::env::temp_dir().join(format!("assetiweave-{label}-{}", uuid::Uuid::new_v4()));
    fs::create_dir_all(&root).unwrap();

    let script = write_test_script(&root, "adapter.sh", script_content);
    let script_entry = script
        .strip_prefix(&root)
        .unwrap_or(&script)
        .to_string_lossy()
        .to_string();

    let adapter_id = format!("presync-{label}-{}", uuid::Uuid::new_v4());
    let source_id = format!("{adapter_id}-source");
    let manifest_path = root.join(format!("{adapter_id}.json"));
    fs::write(
        &manifest_path,
        serde_json::json!({
            "schema_version": 1,
            "id": &adapter_id,
            "name": "Presync fixture adapter",
            "version": "0.1.0",
            "protocol_version": 1,
            "command": [script_entry],
            "capabilities": ["list_sessions", "read_session"],
            "input_kinds": ["directory"]
        })
        .to_string(),
    )
    .expect("write adapter manifest");

    let now = "2026-01-01T00:00:00Z".to_string();
    let mut adapter = ConversationAdapter {
        id: adapter_id.clone(),
        name: "Presync fixture adapter".to_string(),
        kind: ConversationAdapterKind::External,
        version: "0.1.0".to_string(),
        enabled: true,
        manifest_path: Some(manifest_path.to_string_lossy().to_string()),
        executable_path: Some(script.to_string_lossy().to_string()),
        content_hash: None,
        trusted_hash: None,
        trust_state: ConversationAdapterTrustState::Trusted,
        protocol_version: Some(1),
        capabilities: vec!["list_sessions".to_string(), "read_session".to_string()],
        input_kinds: vec![ConversationSourceKind::Directory],
        card_contract_version: None,
        card_kinds: Vec::new(),
        projection_version: Some(1),
        app_kind: None,
        created_at: now.clone(),
        updated_at: now.clone(),
    };
    trust_fixture_adapter(&mut adapter, &manifest_path);
    let source = ConversationStream {
        id: source_id.clone(),
        adapter_id: adapter_id.clone(),
        name: "Presync fixture source".to_string(),
        kind: ConversationSourceKind::Directory,
        location: root.to_string_lossy().to_string(),
        config_json: None,
        created_at: now.clone(),
        updated_at: now,
    };

    let pool = service.db.pool();
    let tenant_id = service.tenant_id();
    crate::backend::store::upsert_conversation_adapter_sqlx(pool, tenant_id, &adapter)
        .await
        .unwrap();
    service
        .declare_adapter_plugin_enabled(&adapter.id)
        .await
        .unwrap();
    crate::backend::store::upsert_conversation_stream_sqlx(pool, tenant_id, &source)
        .await
        .unwrap();

    Fixture {
        adapter_id,
        source_id,
        root,
    }
}

fn sync_params(source_id: &str) -> ConversationSyncParams {
    ConversationSyncParams {
        source_id: Some(source_id.to_string()),
        adapter_id: None,
        record_kind: Some("session".to_string()),
        mode: ConversationSyncMode::Full,
        dry_run: false,
    }
}

async fn binding_rows(service: &AppService) -> i64 {
    sqlx::query_scalar("SELECT COUNT(*) FROM local_model_bindings")
        .fetch_one(service.pool())
        .await
        .expect("count model bindings")
}

async fn cursor_rows(service: &AppService) -> i64 {
    sqlx::query_scalar("SELECT COUNT(*) FROM conversation_sync_cursors")
        .fetch_one(service.pool())
        .await
        .expect("count sync cursors")
}

fn temp_db_path(label: &str) -> std::path::PathBuf {
    let root =
        std::env::temp_dir().join(format!("assetiweave-{label}-db-{}", uuid::Uuid::new_v4()));
    fs::create_dir_all(&root).unwrap();
    root.join("app.db")
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn skip_price_lookup_option_omits_pricing_stage_and_ledger() {
    let service = AppService::open_with_db_path(temp_db_path("presync-stage"))
        .await
        .unwrap();
    let fixture = install_fixture(&service, "presync-stage").await;

    let task_runtime = service.runtime.task_runtime();
    let spec = TaskSpec::new(TaskKind::ConversationSync, None).with_tenant_id(service.tenant_id());
    let task_id = match task_runtime.register_external(spec).unwrap() {
        ExternalRegistrationOutcome::Started(s)
        | ExternalRegistrationOutcome::Existing(s)
        | ExternalRegistrationOutcome::Conflict(s) => s.task_id,
    };
    let cancellation = task_runtime.cancellation_token(&task_id).unwrap();

    let outcome = service
        .sync_conversations_with_control_and_options(
            sync_params(&fixture.source_id),
            Some(&cancellation),
            Some(&task_id),
            &mut |_, _, _, _| {},
            ConversationSyncOptions {
                skip_price_lookup: true,
            },
        )
        .await
        .expect("sync with skip_price_lookup");

    assert_eq!(
        outcome.get("newly_priced_models").and_then(Value::as_u64),
        Some(0),
        "skipping the price lookup must report zero priced models: {outcome}"
    );
    assert_eq!(
        binding_rows(&service).await,
        0,
        "the on-demand pricing block (which writes the auto-binding ledger) must not run"
    );
    let snapshot = task_runtime.get(&task_id).unwrap();
    assert!(
        !snapshot
            .stages
            .iter()
            .any(|stage| stage.id
                == crate::backend::infrastructure::tasks::stages::PRICE_USAGE_MODELS),
        "a skipped price lookup must not declare an unstartable pricing stage: {:?}",
        snapshot
            .stages
            .iter()
            .map(|stage| (&stage.id, stage.status))
            .collect::<Vec<_>>()
    );
    assert!(
        snapshot
            .stages
            .iter()
            .any(|stage| stage.id.ends_with(":sync") && stage.status == StageStatus::Succeeded),
        "the adapter stages still ran normally"
    );

    drop(service);
    fs::remove_dir_all(fixture.root).ok();
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn presync_entry_skips_price_lookup_while_explicit_sync_still_prices() {
    let service = AppService::open_with_db_path(temp_db_path("presync-public"))
        .await
        .unwrap();
    let fixture = install_fixture(&service, "presync-public").await;

    let presync = service
        .sync_conversations_for_presync(sync_params(&fixture.source_id), None)
        .await
        .expect("presync");
    assert_eq!(
        presync.get("newly_priced_models").and_then(Value::as_u64),
        Some(0)
    );
    assert_eq!(
        binding_rows(&service).await,
        0,
        "`conversation list` presync must never enter the 8s price lookup block"
    );
    assert_eq!(
        cursor_rows(&service).await,
        1,
        "presync is a real sync: it still advances the cursor"
    );
    assert!(
        service
            .conversation_last_sync_at(Some(fixture.adapter_id.as_str()))
            .await
            .expect("latest sync at after presync")
            .is_some(),
        "presync must leave a successful cursor the CLI can render as Last sync"
    );

    // Regression guard: the explicit `aiwc conversation sync` path keeps pricing.
    service
        .sync_conversations(sync_params(&fixture.source_id))
        .await
        .expect("explicit sync");
    assert_eq!(
        binding_rows(&service).await,
        1,
        "explicit sync must still populate the pricing ledger"
    );

    drop(service);
    fs::remove_dir_all(fixture.root).ok();
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn presync_with_zero_budget_is_a_deterministic_cancel_error() {
    let service = AppService::open_with_db_path(temp_db_path("presync-budget-zero"))
        .await
        .unwrap();
    let fixture = install_fixture(&service, "presync-budget-zero").await;

    // A zero budget pre-cancels before entering the pipeline, so this is a
    // deterministic error — never a flaky `Ok` when the machine is fast.
    let error = service
        .sync_conversations_for_presync_with_budget(
            sync_params(&fixture.source_id),
            std::time::Duration::ZERO,
        )
        .await
        .expect_err("a zero budget must never return Ok");
    let rendered = format!("{error:#}").to_lowercase();
    assert!(
        rendered.contains("cancel"),
        "the CLI matches on `cancel` to classify a timeout as degraded failure: {rendered}"
    );
    assert_eq!(
        cursor_rows(&service).await,
        0,
        "a zero-budget presync must not write any cursor"
    );

    drop(service);
    fs::remove_dir_all(fixture.root).ok();
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn presync_with_budget_reports_a_decidable_timeout_error() {
    let service = AppService::open_with_db_path(temp_db_path("presync-budget-timeout"))
        .await
        .unwrap();
    let fixture = install_slow_fixture(&service, "presync-budget-timeout").await;

    let started = std::time::Instant::now();
    let error = service
        .sync_conversations_for_presync_with_budget(
            sync_params(&fixture.source_id),
            std::time::Duration::from_millis(120),
        )
        .await
        .expect_err("an exhausted budget must not return a half-finished Ok");
    let elapsed = started.elapsed();

    match &error {
        AppError::Timeout(message) => {
            let lowered = message.to_ascii_lowercase();
            assert!(
                lowered.contains("budget") && lowered.contains("presync"),
                "timeout message must be self-describing: {message}"
            );
            assert!(
                lowered.contains("cancel"),
                "the CLI relies on the `cancel` wording to explain a degraded run: {message}"
            );
        }
        other => panic!("expected AppError::Timeout, got {other:?}"),
    }
    // 预算是硬上限：慢适配器自身要睡 4s，120ms 预算必须在**墙钟**上远早于它返回。
    // 断言 900ms（而不是原来的 3s）才能真正证明「不再被不可中断的等待拖长」。
    assert!(
        elapsed < std::time::Duration::from_millis(900),
        "the budget must be a hard ceiling, not a cooperative hint: {elapsed:?}"
    );
    let completed_rows: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM conversation_sync_cursors \
         WHERE last_sync_status IN ('completed', 'partial_success')",
    )
    .fetch_one(service.pool())
    .await
    .expect("count successful cursors");
    assert_eq!(
        completed_rows, 0,
        "a timed-out presync must never leave a successful cursor behind"
    );

    drop(service);
    fs::remove_dir_all(fixture.root).ok();
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn presync_with_budget_completes_normally_inside_the_budget() {
    let service = AppService::open_with_db_path(temp_db_path("presync-budget-ok"))
        .await
        .unwrap();
    let fixture = install_fixture(&service, "presync-budget-ok").await;

    let outcome = service
        .sync_conversations_for_presync_with_budget(
            sync_params(&fixture.source_id),
            std::time::Duration::from_secs(10),
        )
        .await
        .expect("a generous budget must let the presync complete");
    assert_eq!(
        outcome.get("newly_priced_models").and_then(Value::as_u64),
        Some(0),
        "the budget variant is still a price-lookup-free presync"
    );
    assert_eq!(
        binding_rows(&service).await,
        0,
        "the budget variant must not enter the price lookup block either"
    );
    assert_eq!(cursor_rows(&service).await, 1);

    drop(service);
    fs::remove_dir_all(fixture.root).ok();
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn presync_entry_honours_cancellation_without_touching_state() {
    let service = AppService::open_with_db_path(temp_db_path("presync-cancel"))
        .await
        .unwrap();
    let fixture = install_fixture(&service, "presync-cancel").await;

    let cancellation = tokio_util::sync::CancellationToken::new();
    cancellation.cancel();
    let error = service
        .sync_conversations_for_presync(sync_params(&fixture.source_id), Some(&cancellation))
        .await
        .expect_err("a cancelled presync must fail");

    match &error {
        AppError::Cancelled(message) => assert!(
            message.to_ascii_lowercase().contains("cancel"),
            "cancellation keeps the existing variant message: {message}"
        ),
        other => panic!("expected AppError::Cancelled, got {other:?}"),
    }
    assert_eq!(cursor_rows(&service).await, 0);
    assert_eq!(binding_rows(&service).await, 0);

    drop(service);
    fs::remove_dir_all(fixture.root).ok();
}

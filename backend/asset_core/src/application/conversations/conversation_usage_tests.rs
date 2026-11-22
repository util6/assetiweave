use super::*;
use crate::backend::application::system::TaskListParams;
use crate::backend::domain::conversations::usage::{
    ModelPriceEntryDto, UsageDashboardDto, UsageModelBreakdownDto,
};
use crate::backend::infrastructure::tasks::stages;
use crate::backend::store::conversations::usage_daily_repo::{
    replace_usage_daily_for_source_since_sqlx, usage_local_date, UsageDailyRow,
};
use chrono::Local;

fn temp_db_path(label: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!(
        "assetiweave-usage-pipeline-{label}-{}.sqlite",
        uuid::Uuid::new_v4()
    ))
}

fn list_visible(service: &AppService) -> Vec<crate::backend::application::system::TaskView> {
    service
        .list_public_tasks(TaskListParams {
            tenant_id: None,
            all_tenants: None,
            active_only: None,
        })
        .expect("list public tasks")
}

#[tokio::test]
async fn usage_scan_pipeline_is_managed_visible_and_projects_result() {
    let service = AppService::open_with_db_path(temp_db_path("managed"))
        .await
        .expect("open app service");

    let handle = service
        .start_conversation_usage_scan(UsageScanOptions {
            // 隔离外部适配器子进程：只匹配不存在的来源，流水线全阶段仍真实走完。
            source_id: Some("test-unmatched-source".to_string()),
            ..Default::default()
        })
        .expect("start usage scan pipeline");

    // 运行期：任务中心可见，元数据完整且可取消
    let visible = list_visible(&service);
    let running = visible
        .iter()
        .find(|task| task.id == handle.task_id())
        .expect("usage scan task must be visible in task center");
    assert_eq!(running.title, "用量统计扫描");
    assert_eq!(running.category, "conversation/usage_scan");
    assert!(
        running.capabilities.cancellable,
        "运行中的用量扫描任务必须声明可取消"
    );

    let snapshot = handle
        .wait_until_finished(service.runtime.task_runtime())
        .await
        .expect("usage scan snapshot");
    assert_eq!(
        snapshot.state,
        crate::backend::infrastructure::tasks::TaskState::Succeeded
    );

    // 终态：阶段骨架来自编译期常量
    let stage_ids: Vec<&str> = snapshot.stages.iter().map(|s| s.id.as_str()).collect();
    assert_eq!(
        stage_ids,
        vec![
            stages::PREPARE_SOURCES,
            stages::COLLECT_USAGE,
            stages::PERSIST_DAILY,
            stages::RESOLVE_PRICING,
        ]
    );

    // 终态：结果由 TaskRuntime 投影到公开 TaskView
    let finished = list_visible(&service);
    let view = finished
        .iter()
        .find(|task| task.id == handle.task_id())
        .expect("finished usage scan task must stay visible");
    assert_eq!(view.state, "succeeded");
    let result = view
        .result
        .as_ref()
        .expect("TaskView.result 必须包含扫描统计");
    assert_eq!(result["total_sources"].as_u64(), Some(0));
    assert_eq!(result["aggregated_rows"].as_u64(), Some(0));
    assert!(result.get("mode").is_none(), "单一刷新不再有模式字段");
}

#[cfg(unix)]
mod failure_fixture {
    use super::*;
    use crate::backend::domain::conversations::{
        ConversationAdapter, ConversationAdapterKind, ConversationAdapterTrustState,
        ConversationSource, ConversationSourceKind,
    };
    use crate::backend::store::{
        upsert_conversation_adapter_sqlx, upsert_conversation_source_sqlx,
    };
    use std::fs;
    use std::path::{Path, PathBuf};

    const ADAPTER_SCRIPT: &str = r#"#!/bin/sh
request=$(cat)
case "$request" in
  *mode-bad*)
    printf '%s\n' '{"type":"error","error":"adapter exploded"}'
    ;;
  *)
    case "$request" in
      *slow*) sleep 1 ;;
    esac
    printf '%s\n' '{"type":"item","item":{"kind":"usage_event","usage_event":{"external_event_id":"evt-1","session_id":null,"turn_id":null,"logical_request_id":null,"attempt_index":null,"timestamp":"2026-01-01T12:00:00Z","provider":"openai","model":"gpt-4o","status":"ok","input_tokens":10,"cache_read_tokens":0,"cache_write_tokens":0,"reasoning_tokens":0,"output_tokens":5,"host_reported_cost":null,"currency":null}}}'
    printf '%s\n' '{"type":"complete","item":{"snapshot_complete":true,"next_cursor":"cursor-1"}}'
    ;;
esac
"#;

    pub(super) fn temp_root(label: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "assetiweave-usage-failures-{label}-{}",
            uuid::Uuid::new_v4()
        ))
    }

    fn write_script(root: &Path) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;

        let path = root.join("adapter.sh");
        fs::write(&path, ADAPTER_SCRIPT).expect("write adapter script");
        let mut permissions = fs::metadata(&path).expect("stat script").permissions();
        permissions.set_mode(0o755);
        fs::set_permissions(&path, permissions).expect("chmod script");
        path
    }

    /// 注册一个真实外部适配器与若干数据源（location 含 `mode-bad` 的来源会读取失败）。
    pub(super) async fn seed_usage_fixture(
        service: &AppService,
        root: &Path,
        slugs: &[&str],
    ) -> Vec<ConversationSource> {
        let script = write_script(root);
        let script_entry = script
            .strip_prefix(root)
            .unwrap_or(&script)
            .to_string_lossy()
            .to_string();
        let adapter_id = format!("usage-fixture-{}", uuid::Uuid::new_v4());
        let manifest_path = root.join(format!("{adapter_id}.json"));
        fs::write(
            &manifest_path,
            serde_json::json!({
                "schema_version": 1,
                "id": &adapter_id,
                "name": "Usage failure fixture adapter",
                "version": "0.1.0",
                "protocol_version": 1,
                "command": [script_entry],
                "capabilities": ["read_usage"],
                "input_kinds": ["directory"]
            })
            .to_string(),
        )
        .expect("write adapter manifest");

        let now = "2026-01-01T00:00:00Z".to_string();
        let adapter = ConversationAdapter {
            id: adapter_id.clone(),
            name: "Usage failure fixture adapter".to_string(),
            kind: ConversationAdapterKind::External,
            version: "0.1.0".to_string(),
            enabled: true,
            manifest_path: Some(manifest_path.to_string_lossy().to_string()),
            executable_path: Some(script.to_string_lossy().to_string()),
            content_hash: None,
            trusted_hash: None,
            trust_state: ConversationAdapterTrustState::Trusted,
            protocol_version: Some(1),
            capabilities: vec!["read_usage".to_string()],
            input_kinds: vec![ConversationSourceKind::Directory],
            card_contract_version: None,
            card_kinds: Vec::new(),
            projection_version: Some(1),
            created_at: now.clone(),
            updated_at: now.clone(),
        };

        let pool = service.db.pool();
        let tenant_id = service.tenant_id();
        upsert_conversation_adapter_sqlx(pool, tenant_id, &adapter)
            .await
            .expect("upsert adapter");

        let mut sources = Vec::new();
        for slug in slugs {
            let location = root.join(slug);
            fs::create_dir_all(&location).expect("create source dir");
            let source = ConversationSource {
                id: format!("{adapter_id}-{slug}"),
                adapter_id: adapter_id.clone(),
                name: format!("source {slug}"),
                kind: ConversationSourceKind::Directory,
                location: location.to_string_lossy().to_string(),
                config_json: None,
                enabled: true,
                last_synced_at: None,
                last_sync_status: None,
                created_at: now.clone(),
                updated_at: now.clone(),
            };
            upsert_conversation_source_sqlx(pool, tenant_id, &source)
                .await
                .expect("upsert source");
            sources.push(source);
        }
        sources
    }
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn usage_scan_partial_failure_projects_partial_success_and_source_failure() {
    use crate::backend::infrastructure::tasks::{StageStatus, TaskOutcome, TaskState};
    use failure_fixture::{seed_usage_fixture, temp_root};

    let root = temp_root("partial");
    std::fs::create_dir_all(&root).unwrap();
    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open app service");
    let sources = seed_usage_fixture(&service, &root, &["ok-a", "ok-b", "mode-bad-c"]).await;
    let adapter_id = sources[0].adapter_id.clone();
    let bad_source_id = sources
        .iter()
        .find(|source| source.name == "source mode-bad-c")
        .expect("bad source")
        .id
        .clone();

    let handle = service
        .start_conversation_usage_scan(UsageScanOptions {
            adapter_id: Some(adapter_id),
            ..Default::default()
        })
        .expect("start usage scan");
    let snapshot = handle
        .wait_until_finished(service.runtime.task_runtime())
        .await
        .expect("usage scan snapshot");

    assert_eq!(snapshot.state, TaskState::Succeeded);
    assert_eq!(snapshot.outcome, Some(TaskOutcome::PartialSuccess));
    assert_eq!(
        snapshot.failures.len(),
        1,
        "失败来源必须写入任务级 failures: {:?}",
        snapshot.failures
    );
    let failure = &snapshot.failures[0];
    assert_eq!(failure.identity.as_deref(), Some(bad_source_id.as_str()));
    assert_eq!(failure.stage, stages::COLLECT_USAGE);
    assert!(
        failure.message.contains("source mode-bad-c"),
        "failure message 必须携带来源名: {}",
        failure.message
    );
    assert!(
        failure.message.contains("adapter exploded"),
        "failure message 必须携带适配器错误文本: {}",
        failure.message
    );

    let collect_stage = snapshot
        .stages
        .iter()
        .find(|stage| stage.id == stages::COLLECT_USAGE)
        .expect("collect stage");
    assert_eq!(collect_stage.status, StageStatus::PartialSuccess);
    assert_eq!(collect_stage.failures.len(), 1);

    let view = list_visible(&service)
        .into_iter()
        .find(|task| task.id == handle.task_id())
        .expect("finished task visible");
    assert_eq!(view.outcome.as_deref(), Some("partial_success"));
    let result = view.result.as_ref().expect("result projected");
    assert_eq!(result["total_sources"].as_u64(), Some(3));
    assert_eq!(result["successful_sources"].as_u64(), Some(2));
    assert_eq!(result["failed_sources"].as_u64(), Some(1));
    assert_eq!(
        result["aggregated_rows"].as_u64(),
        Some(2),
        "两个成功来源各自聚合出一行按日用量"
    );
    assert_eq!(
        result["min_date"].as_str(),
        usage_local_date("2026-01-01T12:00:00Z", local_offset()).as_deref()
    );

    drop(service);
    std::fs::remove_dir_all(&root).ok();
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn usage_scan_all_sources_failing_ends_as_failure() {
    use crate::backend::infrastructure::tasks::{StageStatus, TaskOutcome, TaskState};
    use failure_fixture::{seed_usage_fixture, temp_root};

    let root = temp_root("all-fail");
    std::fs::create_dir_all(&root).unwrap();
    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open app service");
    let sources = seed_usage_fixture(&service, &root, &["mode-bad-a", "mode-bad-b"]).await;
    let adapter_id = sources[0].adapter_id.clone();

    let handle = service
        .start_conversation_usage_scan(UsageScanOptions {
            adapter_id: Some(adapter_id),
            ..Default::default()
        })
        .expect("start usage scan");
    let snapshot = handle
        .wait_until_finished(service.runtime.task_runtime())
        .await
        .expect("usage scan snapshot");

    assert_eq!(snapshot.state, TaskState::Failed);
    assert_eq!(snapshot.outcome, Some(TaskOutcome::Failure));
    assert_eq!(snapshot.failures.len(), 2);
    let collect_stage = snapshot
        .stages
        .iter()
        .find(|stage| stage.id == stages::COLLECT_USAGE)
        .expect("collect stage");
    assert_eq!(collect_stage.status, StageStatus::Failed);
    let persist_stage = snapshot
        .stages
        .iter()
        .find(|stage| stage.id == stages::PERSIST_DAILY)
        .expect("persist stage");
    assert_eq!(persist_stage.status, StageStatus::Skipped);

    let view = list_visible(&service)
        .into_iter()
        .find(|task| task.id == handle.task_id())
        .expect("finished task visible");
    assert_eq!(view.state, "failed");
    assert_eq!(view.outcome.as_deref(), Some("failure"));

    drop(service);
    std::fs::remove_dir_all(&root).ok();
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn usage_scan_status_exposes_active_task_while_running() {
    use crate::backend::infrastructure::tasks::{TaskOutcome, TaskState};
    use failure_fixture::{seed_usage_fixture, temp_root};

    let root = temp_root("active");
    std::fs::create_dir_all(&root).unwrap();
    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open app service");
    let sources = seed_usage_fixture(&service, &root, &["slow-ok"]).await;
    let adapter_id = sources[0].adapter_id.clone();

    let handle = service
        .start_conversation_usage_scan(UsageScanOptions {
            adapter_id: Some(adapter_id),
            ..Default::default()
        })
        .expect("start usage scan");

    let mut active_task_id = None;
    for _ in 0..100 {
        let status = service
            .get_conversation_usage_scan_status()
            .await
            .expect("scan status");
        if status.active_scan_task_id.is_some() {
            active_task_id = status.active_scan_task_id;
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    assert_eq!(
        active_task_id.as_deref(),
        Some(handle.task_id()),
        "扫描运行期间 active_scan_task_id 必须是真实任务 id"
    );

    let snapshot = handle
        .wait_until_finished(service.runtime.task_runtime())
        .await
        .expect("usage scan snapshot");
    assert_eq!(snapshot.state, TaskState::Succeeded);
    assert_eq!(snapshot.outcome, Some(TaskOutcome::Success));

    let view = list_visible(&service)
        .into_iter()
        .find(|task| task.id == handle.task_id())
        .expect("finished task visible");
    let result = view.result.as_ref().expect("result projected");
    assert_eq!(result["successful_sources"].as_u64(), Some(1));
    assert_eq!(result["aggregated_rows"].as_u64(), Some(1));

    let status = service
        .get_conversation_usage_scan_status()
        .await
        .expect("scan status");
    assert_eq!(
        status.active_scan_task_id, None,
        "扫描结束后 active_scan_task_id 必须清空"
    );
    assert_eq!(status.scanned_sources_count, 1);
    assert_eq!(status.total_events_count, 1);
    assert!(status.last_scanned_at.is_some());

    drop(service);
    std::fs::remove_dir_all(&root).ok();
}

fn local_offset() -> i32 {
    Local::now().offset().local_minus_utc() / 60
}

#[cfg(unix)]
mod payload_fixture {
    use super::*;
    use crate::backend::domain::conversations::{
        ConversationAdapter, ConversationAdapterKind, ConversationAdapterTrustState,
        ConversationSource, ConversationSourceKind,
    };
    use crate::backend::store::{
        upsert_conversation_adapter_sqlx, upsert_conversation_source_sqlx,
    };
    use std::fs;
    use std::path::{Path, PathBuf};

    pub(super) struct PayloadFixture {
        pub source: ConversationSource,
        pub payload_path: PathBuf,
    }

    pub(super) fn temp_root(label: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "assetiweave-usage-payload-{label}-{}",
            uuid::Uuid::new_v4()
        ))
    }

    /// 适配器读取 `payload.jsonl` 并原样回传其中的用量事件，
    /// 便于测试在两次扫描之间改写宿主日志窗口。
    pub(super) async fn seed_payload_fixture(service: &AppService, root: &Path) -> PayloadFixture {
        use std::os::unix::fs::PermissionsExt;

        let payload_path = root.join("payload.jsonl");
        fs::write(&payload_path, "").expect("seed payload");

        let script = root.join("payload-adapter.sh");
        fs::write(
            &script,
            format!(
                r#"#!/bin/sh
cat >/dev/null
if [ -f "{payload}" ]; then cat "{payload}"; fi
printf '{{"type":"complete","item":{{"snapshot_complete":true,"next_cursor":null}}}}\n'
"#,
                payload = payload_path.display()
            ),
        )
        .expect("write adapter script");
        let mut permissions = fs::metadata(&script).expect("stat script").permissions();
        permissions.set_mode(0o755);
        fs::set_permissions(&script, permissions).expect("chmod script");

        let script_entry = script
            .strip_prefix(root)
            .unwrap_or(&script)
            .to_string_lossy()
            .to_string();
        let adapter_id = format!("usage-payload-fixture-{}", uuid::Uuid::new_v4());
        let manifest_path = root.join(format!("{adapter_id}.json"));
        fs::write(
            &manifest_path,
            serde_json::json!({
                "schema_version": 1,
                "id": &adapter_id,
                "name": "Usage payload fixture adapter",
                "version": "0.1.0",
                "protocol_version": 1,
                "command": [script_entry],
                "capabilities": ["read_usage"],
                "input_kinds": ["directory"]
            })
            .to_string(),
        )
        .expect("write adapter manifest");

        let now = "2026-01-01T00:00:00Z".to_string();
        let adapter = ConversationAdapter {
            id: adapter_id.clone(),
            name: "Usage payload fixture adapter".to_string(),
            kind: ConversationAdapterKind::External,
            version: "0.1.0".to_string(),
            enabled: true,
            manifest_path: Some(manifest_path.to_string_lossy().to_string()),
            executable_path: Some(script.to_string_lossy().to_string()),
            content_hash: None,
            trusted_hash: None,
            trust_state: ConversationAdapterTrustState::Trusted,
            protocol_version: Some(1),
            capabilities: vec!["read_usage".to_string()],
            input_kinds: vec![ConversationSourceKind::Directory],
            card_contract_version: None,
            card_kinds: Vec::new(),
            projection_version: Some(1),
            created_at: now.clone(),
            updated_at: now.clone(),
        };

        let location = root.join("instance-a");
        fs::create_dir_all(&location).expect("create source dir");
        let source = ConversationSource {
            id: format!("{adapter_id}-instance-a"),
            adapter_id: adapter_id.clone(),
            name: "source payload".to_string(),
            kind: ConversationSourceKind::Directory,
            location: location.to_string_lossy().to_string(),
            config_json: None,
            enabled: true,
            last_synced_at: None,
            last_sync_status: None,
            created_at: now.clone(),
            updated_at: now.clone(),
        };

        let pool = service.db.pool();
        let tenant_id = service.tenant_id();
        upsert_conversation_adapter_sqlx(pool, tenant_id, &adapter)
            .await
            .expect("upsert adapter");
        upsert_conversation_source_sqlx(pool, tenant_id, &source)
            .await
            .expect("upsert source");

        PayloadFixture {
            source,
            payload_path,
        }
    }

    pub(super) fn usage_event_line(
        external_event_id: &str,
        timestamp: &str,
        input_tokens: i64,
    ) -> String {
        format!(
            r#"{{"type":"item","item":{{"kind":"usage_event","usage_event":{{"external_event_id":"{external_event_id}","session_id":null,"turn_id":null,"logical_request_id":null,"attempt_index":null,"timestamp":"{timestamp}","provider":"openai","model":"gpt-4o","status":"ok","input_tokens":{input_tokens},"cache_read_tokens":0,"cache_write_tokens":0,"reasoning_tokens":0,"output_tokens":0,"host_reported_cost":null,"currency":null}}}}}}"#
        )
    }
}

#[cfg(unix)]
async fn run_scan(service: &AppService, source_id: &str) -> serde_json::Value {
    let handle = service
        .start_conversation_usage_scan(UsageScanOptions {
            source_id: Some(source_id.to_string()),
            ..Default::default()
        })
        .expect("start usage scan");
    handle
        .wait_until_finished(service.runtime.task_runtime())
        .await
        .expect("usage scan snapshot");
    list_visible(service)
        .into_iter()
        .find(|task| task.id == handle.task_id())
        .and_then(|task| task.result)
        .expect("scan result projected")
}

#[cfg(unix)]
async fn daily_rows(service: &AppService, source_id: &str) -> Vec<(String, String, i64, i64)> {
    daily_row_states(service, source_id)
        .await
        .into_iter()
        .map(|(date, model, requests, input, _)| (date, model, requests, input))
        .collect()
}

#[cfg(unix)]
async fn daily_row_states(
    service: &AppService,
    source_id: &str,
) -> Vec<(String, String, i64, i64, String)> {
    sqlx::query(
        "SELECT usage_date, model, requests_count, input_tokens, updated_at \
         FROM conversation_usage_daily WHERE tenant_id = ? AND source_id = ? \
         ORDER BY usage_date, project_path, provider, model",
    )
    .bind(service.tenant_id())
    .bind(source_id)
    .fetch_all(service.db.pool())
    .await
    .expect("load daily rows")
    .into_iter()
    .map(|row| {
        use sqlx::Row as _;
        (
            row.get::<String, _>("usage_date"),
            row.get::<String, _>("model"),
            row.get::<i64, _>("requests_count"),
            row.get::<i64, _>("input_tokens"),
            row.get::<String, _>("updated_at"),
        )
    })
    .collect()
}

#[cfg(unix)]
async fn seed_history_row(service: &AppService, source_id: &str, adapter_id: &str) {
    let mut row = UsageDailyRow::new(
        service.tenant_id(),
        "2026-08-01",
        source_id,
        "",
        "openai",
        "gpt-4o",
    );
    row.requests_count = 5;
    row.input_tokens = 500;
    row.adapter_id = adapter_id.to_string();
    replace_usage_daily_for_source_since_sqlx(
        service.db.pool(),
        service.tenant_id(),
        source_id,
        "2026-08-01",
        &[row],
    )
    .await
    .expect("seed history row");
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn usage_scan_replaces_window_and_keeps_older_history() {
    use payload_fixture::{seed_payload_fixture, temp_root, usage_event_line};

    let root = temp_root("window");
    std::fs::create_dir_all(&root).unwrap();
    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open app service");
    let fixture = seed_payload_fixture(&service, &root).await;
    seed_history_row(&service, &fixture.source.id, &fixture.source.adapter_id).await;

    let day_one = usage_local_date("2026-11-20T12:00:00Z", local_offset()).unwrap();
    let day_two = usage_local_date("2026-11-21T12:00:00Z", local_offset()).unwrap();

    // 宿主窗口：11-20 两条事件 + 11-21 一条事件。
    std::fs::write(
        &fixture.payload_path,
        format!(
            "{}\n{}\n{}\n",
            usage_event_line("evt-1", "2026-11-20T12:00:00Z", 10),
            usage_event_line("evt-2", "2026-11-20T12:00:00Z", 10),
            usage_event_line("evt-3", "2026-11-21T12:00:00Z", 10)
        ),
    )
    .unwrap();

    let result = run_scan(&service, &fixture.source.id).await;
    assert_eq!(result["aggregated_rows"].as_u64(), Some(2));

    let rows = daily_rows(&service, &fixture.source.id).await;
    assert_eq!(rows.len(), 3, "两行窗口内 + 一行历史: {rows:?}");
    let history = rows
        .iter()
        .find(|row| row.0 == "2026-08-01")
        .expect("history row preserved");
    assert_eq!(history.2, 5, "窗口外的历史账单不得被覆盖");
    let first = rows
        .iter()
        .find(|row| row.0 == day_one)
        .expect("first window day");
    assert_eq!(first.2, 2, "同日两条事件聚合为一次请求计数累加");
    assert_eq!(first.3, 20);
    assert!(rows.iter().any(|row| row.0 == day_two));

    // 宿主窗口缩水：只剩 11-20 一条事件，且 token 变化。
    std::fs::write(
        &fixture.payload_path,
        format!(
            "{}\n",
            usage_event_line("evt-4", "2026-11-20T12:00:00Z", 100)
        ),
    )
    .unwrap();
    run_scan(&service, &fixture.source.id).await;

    let rows = daily_rows(&service, &fixture.source.id).await;
    assert_eq!(
        rows.len(),
        2,
        "窗口内日期整体被本次结果覆盖（不再出现的 11-21 行被删除）: {rows:?}"
    );
    assert!(
        rows.iter().any(|row| row.0 == "2026-08-01" && row.2 == 5),
        "历史账单必须继续保留"
    );
    let first = rows
        .iter()
        .find(|row| row.0 == day_one)
        .expect("replaced window day");
    assert_eq!(first.2, 1, "覆盖纠偏而不是重复累加");
    assert_eq!(first.3, 100);

    drop(service);
    std::fs::remove_dir_all(&root).ok();
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn usage_refresh_is_single_path_and_idempotent() {
    use payload_fixture::{seed_payload_fixture, temp_root, usage_event_line};

    let root = temp_root("idempotent");
    std::fs::create_dir_all(&root).unwrap();
    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open app service");
    let fixture = seed_payload_fixture(&service, &root).await;
    std::fs::write(
        &fixture.payload_path,
        format!(
            "{}\n{}\n",
            usage_event_line("evt-1", "2026-11-20T12:00:00Z", 10),
            usage_event_line("evt-2", "2026-11-21T12:00:00Z", 20)
        ),
    )
    .unwrap();

    let first = run_scan(&service, &fixture.source.id).await;
    assert!(first.get("mode").is_none());
    let rows_after_first = daily_rows(&service, &fixture.source.id).await;
    assert_eq!(rows_after_first.len(), 2);

    let second = run_scan(&service, &fixture.source.id).await;
    let rows_after_second = daily_rows(&service, &fixture.source.id).await;
    assert_eq!(first["aggregated_rows"], second["aggregated_rows"]);
    assert_eq!(
        rows_after_first, rows_after_second,
        "同一窗口重复刷新必须幂等（行数与数值不变）"
    );

    drop(service);
    std::fs::remove_dir_all(&root).ok();
}

async fn cost_turn_usage(service: &AppService) -> Vec<(String, Option<String>)> {
    sqlx::query_as::<_, (String, Option<String>)>(
        "SELECT id, usage_json FROM conversation_turns \
         WHERE tenant_id = ? AND session_id = 'cost-session' ORDER BY turn_index",
    )
    .bind(service.tenant_id())
    .fetch_all(service.db.pool())
    .await
    .expect("load cost turn usage")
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
        price_locked: true,
        is_ignored: false,
        is_manual_rebind: false,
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
    sqlx::query(
        "INSERT INTO conversation_sessions (tenant_id, id, source_id, adapter_id, external_id, \
            title, started_at, updated_at, missing, created_at, imported_at) \
         VALUES (?1, 'cost-session', 'cost-src', 'adapter-1', 'cost-session', 'S', \
            '2026-11-20T10:00:00Z', '2026-11-20T10:00:00Z', 0, \
            '2026-11-20T10:00:00Z', '2026-11-20T10:00:00Z')",
    )
    .bind(service.tenant_id())
    .execute(service.db.pool())
    .await
    .expect("seed cost session");
    for (index, provider, model) in [(0, "proxy", "proxy-x"), (1, "openai", "gpt-4o")] {
        sqlx::query(
            "INSERT INTO conversation_turns (tenant_id, id, session_id, turn_index, prompt, \
                started_at, imported_at, model, usage_json) \
             VALUES (?1, ?2, 'cost-session', ?3, 'q', '2026-11-20T10:00:00Z', \
                '2026-11-20T10:00:00Z', ?4, ?5)",
        )
        .bind(service.tenant_id())
        .bind(format!("cost-turn-{index}"))
        .bind(index)
        .bind(model)
        .bind(format!(r#"{{"in":1000000,"p":"{provider}"}}"#))
        .execute(service.db.pool())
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
    // 基线：proxy-x 未匹配无费用；gpt-4o 走内置目录 2.5 USD/M × 7。
    let dashboard = query_dashboard(&service, &filter).await;
    assert!((hero_cost(&dashboard) - 17.5).abs() < 1e-9, "{dashboard:?}");
    assert_eq!(model(&dashboard, "proxy-x").cost, None);
    assert_eq!(model(&dashboard, "proxy-x").cost_basis, "none");
    assert!((model(&dashboard, "gpt-4o").cost.unwrap() - 17.5).abs() < 1e-9);

    // 改单价 + 上锁：100 CNY/M。
    service
        .save_model_price_entry(override_entry("proxy-x", 100.0))
        .await
        .expect("save override");
    let dashboard = query_dashboard(&service, &filter).await;
    assert!(
        (hero_cost(&dashboard) - 117.5).abs() < 1e-9,
        "{dashboard:?}"
    );
    assert!((model(&dashboard, "proxy-x").cost.unwrap() - 100.0).abs() < 1e-9);
    assert_eq!(model(&dashboard, "proxy-x").cost_basis, "catalog_estimated");
    assert_eq!(
        model(&dashboard, "proxy-x").matched_model_id.as_deref(),
        Some("proxy-x")
    );

    // 解锁：回落参考价（此处无参考价）→ 重新未匹配。
    service
        .set_model_pricing_lock("proxy-x".to_string(), false)
        .await
        .expect("unlock");
    let dashboard = query_dashboard(&service, &filter).await;
    assert!((hero_cost(&dashboard) - 17.5).abs() < 1e-9, "{dashboard:?}");
    assert_eq!(model(&dashboard, "proxy-x").cost, None);

    // 改绑到 gpt-4o：两行合并为一个底座，各按 gpt-4o 现价。
    service
        .rebind_model_pricing_alias("proxy-x".to_string(), Some("gpt-4o".to_string()))
        .await
        .expect("rebind");
    let dashboard = query_dashboard(&service, &filter).await;
    assert!((hero_cost(&dashboard) - 35.0).abs() < 1e-9, "{dashboard:?}");
    assert_eq!(dashboard.models.len(), 1, "{:?}", dashboard.models);
    let merged = model(&dashboard, "gpt-4o");
    assert_eq!(merged.requests_count, 2);
    assert!((merged.cost.unwrap() - 35.0).abs() < 1e-9);
    assert_eq!(merged.cost_basis, "catalog_estimated");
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

    // 改汇率：未锁定的 USD 参考价立即按新汇率折算。
    service
        .set_model_pricing_exchange_rate(8.0)
        .await
        .expect("set rate 8");
    let dashboard = query_dashboard(&service, &filter).await;
    assert!((hero_cost(&dashboard) - 20.0).abs() < 1e-9, "{dashboard:?}");
    assert!((model(&dashboard, "gpt-4o").cost.unwrap() - 20.0).abs() < 1e-9);

    assert_eq!(
        cost_turn_usage(&service).await,
        usage_before,
        "查询期实时算费不得回写任何用量行"
    );

    drop(service);
    std::fs::remove_dir_all(&root).ok();
}

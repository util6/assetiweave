use super::*;
use crate::backend::application::AppService;
use crate::backend::infrastructure::tasks::{TaskAdmission, TaskKind, TaskOutput, TaskSpec};
use std::fs;

async fn open_isolated_service(label: &str) -> (AppService, PathBuf) {
    let root = std::env::temp_dir().join(format!(
        "assetiweave-state-revisions-{label}-{}",
        Uuid::new_v4()
    ));
    fs::create_dir_all(&root).expect("create isolated test root");
    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open application service");
    (service, root)
}

async fn revision_row_count(service: &AppService) -> i64 {
    sqlx::query_scalar("SELECT COUNT(*) FROM state_revisions WHERE tenant_id = ?1")
        .bind(service.tenant_id())
        .fetch_one(service.db.pool())
        .await
        .expect("count revision rows")
}

#[tokio::test(flavor = "multi_thread")]
async fn internal_task_and_outbox_writes_never_bump_any_domain() {
    let (service, root) = open_isolated_service("internal-only").await;
    let baseline = service.state_revisions().await.expect("read baseline");

    // Task center write: a managed pipeline task persists rows in `tasks`.
    let spec = TaskSpec::new(TaskKind::Scan, None).with_admission(TaskAdmission::Managed);
    let handle = service
        .execute_task(spec, |_cx| async move {
            Ok(TaskOutput::new("noop".to_string()))
        })
        .await
        .expect("execute managed task");
    handle
        .wait_until_finished(service.runtime.task_runtime())
        .await
        .expect("task finished");

    // Event log write: `domain_event_outbox` + consumer offsets are internal.
    let mut tx = service.db.begin_immediate().await.expect("begin tx");
    crate::backend::store::append_outbox_event_sqlx_tx(
        &mut tx,
        &crate::backend::domain::conversations::DomainEvent::conversation_source_committed(
            service.tenant_id(),
            "sync-run-internal-only",
            "source-internal-only",
            1,
            vec!["session-internal-only".to_string()],
        ),
    )
    .await
    .expect("append outbox event");
    tx.commit().await.expect("commit outbox event");

    let outbox_rows: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM domain_event_outbox")
        .fetch_one(service.db.pool())
        .await
        .expect("count outbox rows");
    assert!(outbox_rows > 0, "outbox row was written");

    let view = service.state_revisions().await.expect("read revisions");
    for domain in StateDomain::ALL {
        assert_eq!(
            view.revision(domain),
            baseline.revision(domain),
            "internal tables must not bump {domain}"
        );
    }

    drop(service);
    fs::remove_dir_all(root).ok();
}

#[tokio::test(flavor = "multi_thread")]
async fn reading_revisions_exposes_all_six_domains_without_writing_anything() {
    let (service, root) = open_isolated_service("fresh").await;
    let rows_after_bootstrap = revision_row_count(&service).await;

    let first = service.state_revisions().await.expect("read revisions");
    let second = service
        .state_revisions()
        .await
        .expect("read revisions again");

    assert_eq!(first.tenant_id, service.tenant_id());
    assert_eq!(
        first.revisions.len(),
        StateDomain::COUNT,
        "every domain is always present"
    );
    for domain in StateDomain::ALL {
        assert!(first.revisions.contains_key(domain.as_str()));
    }
    assert_eq!(first, second, "reads are side-effect free");
    assert_eq!(
        first.revision(StateDomain::Conversations),
        0,
        "nothing imported yet"
    );
    assert_eq!(
        revision_row_count(&service).await,
        rows_after_bootstrap,
        "reading never creates rows"
    );

    drop(service);
    fs::remove_dir_all(root).ok();
}

#[tokio::test(flavor = "multi_thread")]
async fn saving_settings_bumps_only_the_settings_domain() {
    let (service, root) = open_isolated_service("settings").await;
    let baseline = service.state_revisions().await.expect("read baseline");

    service
        .save_app_settings(serde_json::json!({ "memory": { "generationEnabled": false } }))
        .await
        .expect("save app settings");

    let view = service.state_revisions().await.expect("read revisions");
    assert_eq!(
        view.revision(StateDomain::Settings),
        baseline.revision(StateDomain::Settings) + 1
    );
    for domain in [
        StateDomain::Conversations,
        StateDomain::Adapters,
        StateDomain::Accounts,
        StateDomain::AssetSources,
        StateDomain::Tenants,
    ] {
        assert_eq!(
            view.revision(domain),
            baseline.revision(domain),
            "domain {domain} must not move"
        );
    }

    drop(service);
    fs::remove_dir_all(root).ok();
}

#[tokio::test(flavor = "multi_thread")]
async fn creating_a_tenant_bumps_tenants_domain_for_new_and_existing_tenants() {
    use crate::backend::application::system::params::TenantCreateParams;

    let (service, root) = open_isolated_service("tenant-create").await;

    let tenant = service
        .create_tenant(TenantCreateParams {
            name: "Revision Tenant".to_string(),
            slug: Some("revision-tenant".to_string()),
            set_active: false,
        })
        .await
        .expect("create tenant");

    let created = crate::backend::store::load_state_revisions_sqlx(service.db.pool(), &tenant.id)
        .await
        .expect("read new tenant revisions");
    assert_eq!(created.revision(StateDomain::Tenants), 1);
    assert_eq!(created.revision(StateDomain::Conversations), 0);

    // Pre-existing tenant also receives the `tenants` revision bump so a
    // resident window viewing it wakes up on cross-process tenant creation.
    let current = service.state_revisions().await.expect("read revisions");
    assert_eq!(current.revision(StateDomain::Tenants), 1);

    drop(service);
    fs::remove_dir_all(root).ok();
}

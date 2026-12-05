use super::*;
use crate::backend::application::{AppError, AppService};
use crate::backend::domain::StateDomain;
use plugin_manager::EnabledPlugins;

/// Open an isolated service whose SQLite database lives under the temp root.
fn isolated_root() -> PathBuf {
    let root = std::env::temp_dir().join(format!(
        "assetiweave-adapter-toggle-{}",
        uuid::Uuid::new_v4()
    ));
    std::fs::create_dir_all(&root).expect("create isolated test root");
    root
}

async fn open_service(root: &Path) -> AppService {
    AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open isolated application service")
}

async fn plugin_enablement_row(service: &AppService, plugin_id: &str) -> Option<i64> {
    sqlx::query_scalar("SELECT enabled FROM plugin_enablements WHERE plugin_id = ?1")
        .bind(plugin_id)
        .fetch_optional(service.db.pool())
        .await
        .expect("query plugin_enablements")
}

fn declared(ids: &[&str]) -> EnabledPlugins {
    let mut plugins = EnabledPlugins::new();
    for id in ids {
        plugins.enable(id).expect("enable fixture id");
    }
    plugins
}

#[test]
fn adapter_is_enabled_through_its_branded_package_id() {
    let mut bridge = BTreeMap::new();
    bridge.insert(
        "claude-code".to_string(),
        "com.assetiweave.claude-code-session".to_string(),
    );
    let enablement =
        PluginEnablement::new(declared(&["com.assetiweave.claude-code-session"]), bridge);

    assert!(enablement.is_adapter_enabled("claude-code"));
    assert!(!enablement.is_adapter_enabled("codex"));
}

#[test]
fn adapter_is_enabled_when_the_declaration_uses_the_adapter_id() {
    let enablement = PluginEnablement::new(declared(&["chatgpt-web"]), BTreeMap::new());

    assert!(enablement.is_adapter_enabled("chatgpt-web"));
}

#[test]
fn legacy_namespace_is_normalized_before_matching() {
    let mut bridge = BTreeMap::new();
    bridge.insert(
        "codex".to_string(),
        "com.assetiweave.codex-session".to_string(),
    );
    let enablement = PluginEnablement::new(declared(&["io.github.util6.codex-session"]), bridge);

    assert!(enablement.is_adapter_enabled("codex"));
}

#[test]
fn an_empty_declaration_disables_every_adapter() {
    let mut bridge = BTreeMap::new();
    bridge.insert(
        "codex".to_string(),
        "com.assetiweave.codex-session".to_string(),
    );
    let enablement = PluginEnablement::new(EnabledPlugins::new(), bridge);

    assert!(!enablement.is_adapter_enabled("codex"));
}

// -- #348: symmetric enable/disable writes `plugin_enablements` and bumps `adapters` --

#[tokio::test(flavor = "multi_thread")]
async fn disabling_then_enabling_an_adapter_round_trips_through_sqlite() {
    let root = isolated_root();
    let service = open_service(&root).await;
    service
        .declare_adapter_plugin_enabled("claude-code")
        .await
        .expect("seed adapter as enabled");
    let before = service
        .state_revisions()
        .await
        .expect("read baseline revisions");

    let disabled = service
        .set_conversation_adapter_enabled("claude-code", false)
        .await
        .expect("disable adapter");
    assert!(
        !disabled.enabled,
        "the returned state is the effective state"
    );
    assert_eq!(disabled.adapter_id, "claude-code");
    assert_eq!(disabled.plugin_id, "claude-code");
    assert_eq!(disabled.source, "sqlite");

    assert_eq!(
        plugin_enablement_row(&service, &disabled.plugin_id).await,
        Some(0),
        "disable must write enabled = 0 into plugin_enablements"
    );
    let after_disable = service.state_revisions().await.expect("read revisions");
    assert_eq!(
        after_disable.revision(StateDomain::Adapters),
        before.revision(StateDomain::Adapters) + 1,
        "toggling must bump the adapters revision"
    );

    let enabled = service
        .set_conversation_adapter_enabled("claude-code", true)
        .await
        .expect("enable adapter");
    assert!(enabled.enabled);
    assert_eq!(
        plugin_enablement_row(&service, &enabled.plugin_id).await,
        Some(1),
        "enable must restore enabled = 1 in plugin_enablements"
    );
    let after_enable = service.state_revisions().await.expect("read revisions");
    assert_eq!(
        after_enable.revision(StateDomain::Adapters),
        before.revision(StateDomain::Adapters) + 2
    );

    drop(service);
    std::fs::remove_dir_all(root).ok();
}

#[tokio::test(flavor = "multi_thread")]
async fn disabling_via_canonical_or_adapter_id_clears_stale_bare_alias_row() {
    let root = isolated_root();
    let service = open_service(&root).await;
    let package = crate::backend::domain::conversations::ConversationAdapterPackage {
        package_id: "com.assetiweave.claude-code".to_string(),
        adapter_id: "claude-code".to_string(),
        name: "Claude Code".to_string(),
        version: "0.1.0".to_string(),
        record_kind:
            crate::backend::domain::conversations::ConversationAdapterPackageRecordKind::Session,
        install_dir: root.join("pkg").to_string_lossy().to_string(),
        manifest_path: root
            .join("pkg/conversation-adapter-package.json")
            .to_string_lossy()
            .to_string(),
        adapter_manifest_path: root
            .join("pkg/conversation-adapter.json")
            .to_string_lossy()
            .to_string(),
        runtime_protocol: "stdio-ndjson-v1".to_string(),
        runtime_ready: true,
        origin:
            crate::backend::domain::conversations::ConversationAdapterPackageOrigin::ManagedRelease,
        source_url: None,
        git_ref: None,
        git_commit: None,
        catalog_url: None,
        update_policy:
            crate::backend::domain::conversations::ConversationPackageUpdatePolicy::Manual,
        latest_version: None,
        last_checked_at: None,
        runtime_gate_status:
            crate::backend::domain::conversations::ConversationAdapterRuntimeGateStatus::Ready,
        runtime_validated_at: None,
        installed_content_hash: Some("hash".to_string()),
        trusted_package_hash: Some("hash".to_string()),
        error_message: None,
        created_at: "2026-12-05T00:00:00Z".to_string(),
        updated_at: "2026-12-05T00:00:00Z".to_string(),
    };
    crate::backend::store::upsert_conversation_adapter_package_sqlx(service.db.pool(), &package)
        .await
        .expect("insert package bridge");
    crate::backend::store::set_plugin_enabled_and_bump_adapters_sqlx(
        service.db.pool(),
        "claude-code",
        true,
    )
    .await
    .expect("seed legacy bare alias row");

    let disabled = service
        .set_conversation_adapter_enabled("com.assetiweave.claude-code", false)
        .await
        .expect("disable via canonical id");
    assert!(!disabled.enabled);
    assert_eq!(disabled.plugin_id, "com.assetiweave.claude-code");
    assert_eq!(
        plugin_enablement_row(&service, "claude-code").await,
        None,
        "stale bare alias row must be deleted in the same transaction"
    );
    assert!(
        !service
            .load_plugin_enablement()
            .await
            .expect("load enablement")
            .is_adapter_enabled("claude-code"),
        "adapter must stay disabled even when a bare alias existed previously"
    );

    drop(service);
    std::fs::remove_dir_all(root).ok();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_second_service_observes_the_toggle_without_a_restart() {
    let root = isolated_root();
    let writer = open_service(&root).await;
    writer
        .declare_adapter_plugin_enabled("codex")
        .await
        .expect("seed adapter as enabled");
    let reader = open_service(&root).await;

    assert!(reader
        .load_plugin_enablement()
        .await
        .expect("read before")
        .is_adapter_enabled("codex"));

    writer
        .set_conversation_adapter_enabled("codex", false)
        .await
        .expect("disable adapter");

    assert!(
        !reader
            .load_plugin_enablement()
            .await
            .expect("read after")
            .is_adapter_enabled("codex"),
        "another process queries plugin_enablements on every call, so the change is immediate"
    );

    drop(reader);
    drop(writer);
    std::fs::remove_dir_all(root).ok();
}

#[tokio::test(flavor = "multi_thread")]
async fn an_unwritable_adapter_id_is_rejected_before_any_write() {
    let root = isolated_root();
    let service = open_service(&root).await;
    let before = crate::backend::store::list_enabled_plugin_ids_sqlx(service.db.pool())
        .await
        .expect("read before");

    let error = service
        .set_conversation_adapter_enabled("../escape", true)
        .await
        .expect_err("a traversal id must be rejected");
    assert!(
        matches!(error, AppError::Validation(_)),
        "invalid ids surface as validation errors, got {error:?}"
    );

    let after = crate::backend::store::list_enabled_plugin_ids_sqlx(service.db.pool())
        .await
        .expect("read after");
    assert_eq!(
        before, after,
        "a rejected id must not write plugin_enablements"
    );

    drop(service);
    std::fs::remove_dir_all(root).ok();
}

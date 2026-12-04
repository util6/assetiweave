use super::*;
use crate::backend::application::{AppError, AppService};
use crate::backend::domain::StateDomain;
use plugin_manager::EnabledPlugins;

/// Open an isolated service whose `plugins.json` lives under the temp root.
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

// -- #348: symmetric enable/disable writes `plugins.json` and bumps `adapters` --

#[tokio::test(flavor = "multi_thread")]
async fn disabling_then_enabling_an_adapter_round_trips_through_plugins_json() {
    let root = isolated_root();
    let service = open_service(&root).await;
    service
        .declare_adapter_plugin_enabled("claude-code")
        .await
        .expect("seed adapter as enabled");
    let plugins_path = service.plugins_json_path();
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
    assert_eq!(
        disabled.plugins_file,
        plugins_path.to_string_lossy(),
        "the confirmation names the file that now decides enablement"
    );
    assert_eq!(disabled.source, "plugins.json");

    let raw = std::fs::read_to_string(&plugins_path).expect("read plugins.json");
    assert!(
        !raw.contains("claude-code"),
        "disable must remove the id from plugins.json: {raw}"
    );
    let after_disable = service.state_revisions().await.expect("read revisions");
    assert_eq!(
        after_disable.revision(StateDomain::Adapters),
        before.revision(StateDomain::Adapters) + 1,
        "a file-only toggle must still ring the adapters doorbell"
    );

    let enabled = service
        .set_conversation_adapter_enabled("claude-code", true)
        .await
        .expect("enable adapter");
    assert!(enabled.enabled);
    let raw = std::fs::read_to_string(&plugins_path).expect("read plugins.json");
    assert!(
        raw.contains("claude-code"),
        "enable must restore the id in plugins.json: {raw}"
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
        "another process reads plugins.json on every call, so the change is immediate"
    );

    drop(reader);
    drop(writer);
    std::fs::remove_dir_all(root).ok();
}

#[tokio::test(flavor = "multi_thread")]
async fn an_unwritable_adapter_id_is_rejected_before_any_write() {
    let root = isolated_root();
    let service = open_service(&root).await;
    let before = std::fs::read_to_string(service.plugins_json_path()).ok();

    let error = service
        .set_conversation_adapter_enabled("../escape", true)
        .await
        .expect_err("a traversal id must be rejected");
    assert!(
        matches!(error, AppError::Validation(_)),
        "invalid ids surface as validation errors, got {error:?}"
    );

    let after = std::fs::read_to_string(service.plugins_json_path()).ok();
    assert_eq!(before, after, "a rejected id must not touch the file");

    drop(service);
    std::fs::remove_dir_all(root).ok();
}

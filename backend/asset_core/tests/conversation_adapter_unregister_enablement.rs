//! #355: unregistering a built-in conversation adapter must also drop its
//! `plugins.json` declaration.
//!
//! Before #355 `disable_builtin_conversation_adapter_sqlx` only flipped the
//! legacy SQLite `enabled = 0` column. Since #346 every read surface derives
//! "enabled" from `plugins.json`, so the SQLite write alone left the adapter
//! reported as enabled by list/sync until a manual file edit or restart.
//!
//! This runs at the `AppService` seam against a temporary SQLite database and a
//! temporary `ASSETIWEAVE_HOME`, mirroring `conversation_plugins_truth.rs`. It
//! seeds a built-in adapter (registered, declared, then trusted as `built_in`),
//! unregisters it, and asserts that listing, `plugins.json` and sync agree that
//! the adapter is now off.

use asset_core::application::{
    AppService, ConversationAdapterLocalRegisterParams, ConversationAdapterUnregisterParams,
    ConversationSyncMode, ConversationSyncParams,
};
use asset_core::domain::conversations::ConversationAdapterPackageOrigin;
use asset_core::infrastructure::runtime::RuntimeRole;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use uuid::Uuid;

/// The manifest adapter id. `codex` is a real built-in adapter id, so registering
/// it also seeds the `codex-live` built-in stream that we assert sync over.
const ADAPTER_ID: &str = "codex";
const PACKAGE_ID: &str = "com.assetiweave.codex-review-fixture";

static HOME_LOCK: Mutex<()> = Mutex::new(());

struct TempHome {
    root: PathBuf,
    previous: Option<OsString>,
    _guard: MutexGuard<'static, ()>,
}

impl TempHome {
    fn new(label: &str) -> Self {
        let guard = HOME_LOCK.lock().unwrap_or_else(|error| error.into_inner());
        let root = std::env::temp_dir().join(format!("aiw-355-{label}-{}", Uuid::new_v4()));
        fs::create_dir_all(root.join("home")).expect("create temp home");
        let previous = std::env::var_os("ASSETIWEAVE_HOME");
        std::env::set_var("ASSETIWEAVE_HOME", root.join("home"));
        Self {
            root,
            previous,
            _guard: guard,
        }
    }

    fn root(&self) -> &Path {
        &self.root
    }

    fn plugins_path(&self) -> PathBuf {
        self.root.join("home").join("plugins.json")
    }

    fn db_path(&self) -> PathBuf {
        self.root.join("app.db")
    }

    fn declared_plugins(&self) -> Vec<String> {
        let raw = fs::read_to_string(self.plugins_path()).expect("read plugins.json");
        serde_json::from_str::<serde_json::Value>(&raw).expect("parse plugins.json")
            ["enabledPlugins"]
            .as_array()
            .expect("enabledPlugins array")
            .iter()
            .filter_map(|value| value.as_str().map(str::to_string))
            .collect()
    }
}

impl Drop for TempHome {
    fn drop(&mut self) {
        match self.previous.take() {
            Some(value) => std::env::set_var("ASSETIWEAVE_HOME", value),
            None => std::env::remove_var("ASSETIWEAVE_HOME"),
        }
        let _ = fs::remove_dir_all(&self.root);
    }
}

/// Minimal registrable package: a shell probe that never lists sessions. The
/// adapter never runs in this test (it is disabled), but the capabilities still
/// have to declare `read_session` so the `session` record-kind filter keeps the
/// `codex-live` stream and lets sync report the plugin-level skip.
fn write_adapter_package(dir: &Path) {
    use std::os::unix::fs::PermissionsExt;

    fs::create_dir_all(dir).expect("create package dir");
    fs::write(
        dir.join("conversation-adapter-package.json"),
        format!(
            r#"{{
  "schema_version": 1,
  "package_id": "{PACKAGE_ID}",
  "name": "Review Fix Fixture",
  "version": "1.0.0",
  "min_core_version": "0.1.0",
  "record_kind": "session",
  "adapter_manifest": "conversation-adapter.json",
  "capabilities": ["probe", "list_sessions", "read_session"],
  "runtime": {{ "protocol": "stdio-ndjson-v1" }},
  "changelog": []
}}"#
        ),
    )
    .expect("write package manifest");
    fs::write(
        dir.join("conversation-adapter.json"),
        format!(
            r#"{{
  "schema_version": 1,
  "id": "{ADAPTER_ID}",
  "name": "Review Fix Fixture",
  "version": "1.0.0",
  "protocol_version": 1,
  "command": ["adapter.sh"],
  "capabilities": ["probe", "list_sessions", "read_session"],
  "input_kinds": ["directory"]
}}"#
        ),
    )
    .expect("write adapter manifest");
    let executable = dir.join("adapter.sh");
    fs::write(
        &executable,
        "#!/bin/sh\ncat >/dev/null\nprintf '%s\\n' '{\"type\":\"complete\",\"item\":{\"session_count\":0,\"snapshot_complete\":true}}'\n",
    )
    .expect("write adapter script");
    let mut permissions = fs::metadata(&executable)
        .expect("adapter metadata")
        .permissions();
    permissions.set_mode(0o755);
    fs::set_permissions(&executable, permissions).expect("make adapter executable");
}

async fn open_service(db_path: PathBuf) -> AppService {
    let runtime = AppService::bootstrap_runtime(db_path, RuntimeRole::OneShot)
        .await
        .expect("bootstrap runtime");
    AppService::from_runtime(&runtime)
}

async fn register_local_package(service: &AppService, package_dir: &Path) {
    service
        .register_conversation_adapter_local(ConversationAdapterLocalRegisterParams {
            package_dir: package_dir.to_string_lossy().to_string(),
            origin: ConversationAdapterPackageOrigin::LocalDirectory,
            source_url: None,
            git_ref: None,
            git_commit: None,
            dry_run: false,
            yes: true,
        })
        .await
        .expect("register local package");
}

async fn adapter_enabled(service: &AppService, adapter_id: &str) -> Option<bool> {
    service
        .list_conversation_adapters()
        .await
        .expect("list adapters")
        .into_iter()
        .find(|adapter| adapter.id == adapter_id)
        .map(|adapter| adapter.enabled)
}

async fn sync_all(service: &AppService) -> serde_json::Value {
    service
        .sync_conversations(ConversationSyncParams {
            source_id: None,
            adapter_id: None,
            record_kind: Some("session".to_string()),
            mode: ConversationSyncMode::Full,
            dry_run: false,
        })
        .await
        .expect("sync conversations")
}

fn skipped_plugins(result: &serde_json::Value) -> Vec<(String, String)> {
    result["skippedPlugins"]
        .as_array()
        .expect("skippedPlugins array")
        .iter()
        .map(|entry| {
            (
                entry["pluginId"].as_str().expect("pluginId").to_string(),
                entry["reason"].as_str().expect("reason").to_string(),
            )
        })
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn unregistering_a_builtin_adapter_removes_its_plugins_json_declaration() {
    let temp = TempHome::new("unregister-builtin");
    let package_dir = temp.root().join("workspace").join(ADAPTER_ID);
    write_adapter_package(&package_dir);
    let service = open_service(temp.db_path()).await;

    // Register declares the plugin and seeds the `codex-live` built-in stream.
    register_local_package(&service, &package_dir).await;
    assert!(
        temp.declared_plugins().iter().any(|id| id == PACKAGE_ID),
        "registration declares the plugin: {:?}",
        temp.declared_plugins()
    );
    assert_eq!(adapter_enabled(&service, ADAPTER_ID).await, Some(true));

    // Promote the registered adapter to the built-in trust state so unregister
    // takes the `disable_builtin_conversation_adapter_sqlx` branch.
    sqlx::query(
        "UPDATE conversation_adapters SET trust_state = 'built_in' WHERE tenant_id = ?1 AND id = ?2",
    )
    .bind(service.tenant_id())
    .bind(ADAPTER_ID)
    .execute(service.pool())
    .await
    .expect("promote adapter to built-in");

    let result = service
        .unregister_conversation_adapter(ConversationAdapterUnregisterParams {
            adapter_id: ADAPTER_ID.to_string(),
            dry_run: false,
            yes: true,
        })
        .await
        .expect("unregister built-in adapter");
    assert_eq!(result["disabled"], serde_json::json!(true));
    assert_eq!(result["unregistered"], serde_json::json!(false));

    // (a) The adapter is still projected (built-in rows are disabled, not deleted)
    // but every listing now agrees it is off.
    assert_eq!(
        adapter_enabled(&service, ADAPTER_ID).await,
        Some(false),
        "listing must report the unregistered built-in adapter as disabled"
    );

    // (b) The declaration is gone, so no read surface resurrects it.
    let declared = temp.declared_plugins();
    assert!(
        !declared
            .iter()
            .any(|id| id == PACKAGE_ID || id == ADAPTER_ID),
        "unregister must drop the plugin id from plugins.json: {declared:?}"
    );

    // (c) Sync no longer counts it as enabled and reports it as a disabled plugin.
    let synced = sync_all(&service).await;
    assert_eq!(
        synced["outcome"], "no_enabled_plugins",
        "sync must not treat the unregistered adapter as enabled: {synced}"
    );
    assert!(
        skipped_plugins(&synced).contains(&(PACKAGE_ID.to_string(), "plugin_disabled".to_string())),
        "sync must report the plugin as disabled: {synced}"
    );

    drop(service);
}

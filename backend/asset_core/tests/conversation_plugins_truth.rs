//! #346: `plugins.json` is the single enablement authority for conversation
//! adapters.
//!
//! These cases run at the `AppService` seam against a temporary SQLite database
//! and a temporary `ASSETIWEAVE_HOME`. The declaration file is edited externally
//! (plain `std::fs` writes) to prove every read path observes the change without
//! a restart and without touching the real `~/.assetiweave`.

use asset_core::application::{
    AppService, ConversationAdapterLocalRegisterParams, ConversationSessionListParams,
    ConversationSourceUpsertParams, ConversationSyncMode, ConversationSyncParams,
};
use asset_core::domain::conversations::{
    ConversationAdapterPackageOrigin, ConversationSource, ConversationSourceKind,
};
use asset_core::infrastructure::runtime::RuntimeRole;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use uuid::Uuid;

const ADAPTER_ID: &str = "truth-fixture";
const PACKAGE_ID: &str = "com.assetiweave.truth-fixture-session";
const SOURCE_ID: &str = "truth-fixture-source";
const PLUGINS_INIT_MARKER: &str = "conversation.plugins_json_initialized_v1";

static HOME_LOCK: Mutex<()> = Mutex::new(());

struct TempHome {
    root: PathBuf,
    previous: Option<OsString>,
    _guard: MutexGuard<'static, ()>,
}

impl TempHome {
    fn new(label: &str) -> Self {
        let guard = HOME_LOCK.lock().unwrap_or_else(|error| error.into_inner());
        let root = std::env::temp_dir().join(format!("aiw-346-{label}-{}", Uuid::new_v4()));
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

    fn home(&self) -> PathBuf {
        self.root.join("home")
    }

    fn plugins_path(&self) -> PathBuf {
        self.home().join("plugins.json")
    }

    fn db_path(&self) -> PathBuf {
        self.root.join("app.db")
    }

    fn write_plugins(&self, ids: &[&str]) {
        let payload = serde_json::json!({
            "schemaVersion": 1,
            "enabledPlugins": ids,
        });
        fs::write(self.plugins_path(), payload.to_string()).expect("write plugins.json");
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

fn write_adapter_package(dir: &Path) {
    use std::os::unix::fs::PermissionsExt;

    fs::create_dir_all(dir).expect("create package dir");
    fs::write(
        dir.join("conversation-adapter-package.json"),
        format!(
            r#"{{
  "schema_version": 1,
  "package_id": "{PACKAGE_ID}",
  "name": "Plugins Truth Fixture",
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
  "name": "Plugins Truth Fixture",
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
        r#"#!/bin/sh
request=$(cat)
case "$request" in
  *list_sessions*)
    printf '%s\n' '{"type":"item","item":{"kind":"session_descriptor","external_id":"truth-session","version_token":"v1"}}'
    printf '%s\n' '{"type":"complete","item":{"session_count":1,"snapshot_complete":true}}'
    ;;
  *)
    printf '%s\n' '{"type":"item","item":{"kind":"session","session":{"external_id":"truth-session","source_fingerprint":"v1","turns":[{"external_id":"turn-1","turn_index":0,"user_text":"hello truth","parts":[]}]}}}'
    printf '%s\n' '{"type":"complete","item":{"session_count":1}}'
    ;;
esac
"#,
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

async fn register_fixture(service: &AppService, package_dir: &Path) {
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

async fn seed_source(service: &AppService, package_dir: &Path) {
    let now = "2026-01-01T00:00:00Z".to_string();
    service
        .upsert_conversation_source(ConversationSourceUpsertParams {
            source: ConversationSource {
                id: SOURCE_ID.to_string(),
                adapter_id: ADAPTER_ID.to_string(),
                name: "Plugins Truth Source".to_string(),
                kind: ConversationSourceKind::Directory,
                location: package_dir.to_string_lossy().to_string(),
                config_json: None,
                enabled: true,
                last_synced_at: None,
                last_sync_status: None,
                created_at: now.clone(),
                updated_at: now,
            },
            dry_run: false,
        })
        .await
        .expect("upsert source");
}

async fn sync_full(service: &AppService) -> serde_json::Value {
    service
        .sync_conversations(ConversationSyncParams {
            source_id: Some(SOURCE_ID.to_string()),
            adapter_id: None,
            record_kind: Some("session".to_string()),
            mode: ConversationSyncMode::Full,
            dry_run: false,
        })
        .await
        .expect("sync conversations")
}

async fn history_len(service: &AppService) -> usize {
    service
        .list_conversation_sessions(ConversationSessionListParams {
            adapter_id: None,
            source_id: Some(SOURCE_ID.to_string()),
            query: None,
            limit: None,
            offset: None,
            project_path: None,
            since: None,
            until: None,
            window: None,
            range: None,
            parent_session_id: None,
            order_asc: false,
            model_tag_ids: None,
        })
        .await
        .expect("list sessions")
        .len()
}

async fn adapter_enabled(service: &AppService, adapter_id: &str) -> bool {
    service
        .list_conversation_adapters()
        .await
        .expect("list adapters")
        .into_iter()
        .find(|adapter| adapter.id == adapter_id)
        .expect("adapter present")
        .enabled
}

#[tokio::test(flavor = "multi_thread")]
async fn external_removal_disables_listing_and_sync_without_restart() {
    let temp = TempHome::new("external-toggle");
    let package_dir = temp.root().join("workspace").join("truth-fixture");
    write_adapter_package(&package_dir);
    let service = open_service(temp.db_path()).await;
    register_fixture(&service, &package_dir).await;
    seed_source(&service, &package_dir).await;

    assert!(
        temp.declared_plugins().iter().any(|id| id == PACKAGE_ID),
        "registration declares the plugin: {:?}",
        temp.declared_plugins()
    );
    assert!(adapter_enabled(&service, ADAPTER_ID).await);
    let first = sync_full(&service).await;
    assert_eq!(first["results"].as_array().map(Vec::len), Some(1));
    assert_eq!(history_len(&service).await, 1);

    // External edit: the declaration loses the plugin. No restart, no refresh call.
    temp.write_plugins(&[]);
    assert!(!adapter_enabled(&service, ADAPTER_ID).await);
    let skipped = sync_full(&service).await;
    assert_eq!(skipped["results"].as_array().map(Vec::len), Some(0));
    let reasons = skipped["skipped"].as_array().expect("skipped array");
    assert_eq!(reasons.len(), 1);
    assert_eq!(reasons[0]["reason"], "plugin_disabled");
    // History is never hidden by a disabled declaration.
    assert_eq!(history_len(&service).await, 1);

    // External edit: the plugin comes back. Sync resumes immediately.
    temp.write_plugins(&[PACKAGE_ID]);
    assert!(adapter_enabled(&service, ADAPTER_ID).await);
    let resumed = sync_full(&service).await;
    assert_eq!(resumed["results"].as_array().map(Vec::len), Some(1));

    drop(service);
}

#[tokio::test(flavor = "multi_thread")]
async fn one_time_initialization_seeds_once_and_never_resurrects_deleted_declarations() {
    let temp = TempHome::new("one-time-init");
    let package_dir = temp.root().join("workspace").join("truth-fixture");
    write_adapter_package(&package_dir);

    // First boot on an empty home creates the file and the marker.
    let service = open_service(temp.db_path()).await;
    assert!(
        temp.plugins_path().is_file(),
        "plugins.json is created under the temporary ASSETIWEAVE_HOME"
    );
    register_fixture(&service, &package_dir).await;
    let db_path = temp.db_path();
    // Forget both the file and the marker to simulate the first upgrade boot.
    fs::remove_file(temp.plugins_path()).expect("remove plugins.json");
    sqlx::query("DELETE FROM app_settings WHERE settings_id = ?1")
        .bind(PLUGINS_INIT_MARKER)
        .execute(service.pool())
        .await
        .expect("drop init marker");
    drop(service);

    let restarted = open_service(db_path.clone()).await;
    let seeded = temp.declared_plugins();
    assert_eq!(
        seeded,
        vec![PACKAGE_ID.to_string()],
        "first boot after the upgrade seeds the installed adapter"
    );
    assert!(adapter_enabled(&restarted, ADAPTER_ID).await);
    drop(restarted);

    // Deleting the declaration entry must survive a restart: the marker forbids
    // regenerating the file from SQLite.
    temp.write_plugins(&[]);
    let again = open_service(db_path).await;
    assert!(
        temp.declared_plugins().is_empty(),
        "an intentionally emptied declaration is not resurrected"
    );
    assert!(!adapter_enabled(&again, ADAPTER_ID).await);
    drop(again);
}

#[tokio::test(flavor = "multi_thread")]
async fn unset_home_env_uses_the_isolated_runtime_home_and_never_touches_the_real_user_home() {
    let temp = TempHome::new("env-unset");
    let package_dir = temp.root().join("workspace").join("truth-fixture");
    write_adapter_package(&package_dir);
    // The isolated runtime must resolve its home from RuntimeConfig, not from the
    // process environment: in this test `ASSETIWEAVE_HOME` is explicitly absent.
    std::env::remove_var("ASSETIWEAVE_HOME");

    let real_plugins = dirs::home_dir().map(|home| home.join(".assetiweave").join("plugins.json"));
    let real_before = real_plugins
        .as_ref()
        .and_then(|path| fs::metadata(path).ok())
        .map(|meta| (meta.len(), meta.modified().ok()));

    let service = open_service(temp.db_path()).await;
    register_fixture(&service, &package_dir).await;

    assert!(
        temp.plugins_path().is_file(),
        "the declaration lives under the isolated RuntimeConfig.home_dir"
    );
    assert!(
        temp.declared_plugins().iter().any(|id| id == PACKAGE_ID),
        "registration wrote the declaration into the isolated home"
    );

    let real_after = real_plugins
        .as_ref()
        .and_then(|path| fs::metadata(path).ok())
        .map(|meta| (meta.len(), meta.modified().ok()));
    assert_eq!(
        real_before, real_after,
        "the real user home must never be read/written by an isolated runtime"
    );

    drop(service);
}

#[tokio::test(flavor = "multi_thread")]
async fn corrupt_plugin_directory_is_an_unavailable_skip_without_touching_the_declaration() {
    let temp = TempHome::new("corrupt-plugin");
    let package_dir = temp.root().join("workspace").join("truth-fixture");
    write_adapter_package(&package_dir);
    let db_path = temp.db_path();
    let service = open_service(db_path.clone()).await;
    register_fixture(&service, &package_dir).await;
    seed_source(&service, &package_dir).await;
    assert_eq!(
        sync_full(&service).await["results"]
            .as_array()
            .map(Vec::len),
        Some(1)
    );
    assert_eq!(history_len(&service).await, 1);
    let installed_dir = service
        .list_conversation_adapters()
        .await
        .expect("list adapters")
        .into_iter()
        .find(|adapter| adapter.id == ADAPTER_ID)
        .and_then(|adapter| adapter.manifest_path)
        .and_then(|path| Path::new(&path).parent().map(Path::to_path_buf))
        .expect("installed adapter directory");
    drop(service);

    // Break the installed plugin on disk, then restart: startup reconcile must not
    // rewrite the declaration.
    let declared_before = temp.declared_plugins();
    fs::remove_dir_all(&installed_dir).expect("remove installed package");

    let service = open_service(db_path).await;
    assert_eq!(temp.declared_plugins(), declared_before);
    let skipped = sync_full(&service).await;
    assert_eq!(skipped["results"].as_array().map(Vec::len), Some(0));
    let reasons = skipped["skipped"].as_array().expect("skipped array");
    assert_eq!(reasons.len(), 1);
    assert_eq!(reasons[0]["reason"], "plugin_unavailable");
    // History remains searchable/recallable.
    assert_eq!(history_len(&service).await, 1);

    drop(service);
}

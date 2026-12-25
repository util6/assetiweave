//! #349: structured empty-run diagnostics for conversation sync.
//!
//! These cases run at the `AppService` seam against a temporary SQLite database
//! and a temporary `ASSETIWEAVE_HOME`, mirroring `conversation_plugins_truth.rs`.
//! They prove the four-state `outcome` / `skippedPlugins` contract, that empty
//! runs do not advance the sync cursor, and that an explicit target miss is still
//! a `NotFound`.

use asset_core::contracts::AppError;
use asset_service::conversations::{
    ConversationAdapterLocalRegisterParams, ConversationSessionListParams, ConversationSyncMode,
    ConversationSyncParams,
};
use asset_service::conversations::{
    ConversationAdapterPackageOrigin, ConversationSourceKind, ConversationStream,
};
use asset_service::AppService;
use asset_service::RuntimeRole;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use uuid::Uuid;

static HOME_LOCK: Mutex<()> = Mutex::new(());

struct TempHome {
    root: PathBuf,
    previous: Option<OsString>,
    _guard: MutexGuard<'static, ()>,
}

impl TempHome {
    fn new(label: &str) -> Self {
        let guard = HOME_LOCK.lock().unwrap_or_else(|error| error.into_inner());
        let root = std::env::temp_dir().join(format!("aiw-349-{label}-{}", Uuid::new_v4()));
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

    fn db_path(&self) -> PathBuf {
        self.root.join("app.db")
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

struct Fixture {
    adapter_id: String,
    package_id: String,
    source_id: String,
    dir: PathBuf,
}

impl Fixture {
    fn new(root: &Path, label: &str) -> Self {
        let adapter_id = format!("outcome-{label}");
        let package_id = format!("com.assetiweave.outcome-{label}-session");
        let source_id = format!("{adapter_id}-source");
        let dir = root.join("workspace").join(format!("outcome-{label}"));
        write_adapter_package(
            &dir,
            &adapter_id,
            &package_id,
            &format!("{label}-session"),
            "session",
        );
        Self {
            adapter_id,
            package_id,
            source_id,
            dir,
        }
    }

    fn new_web(root: &Path, label: &str) -> Self {
        let adapter_id = format!("outcome-{label}-web");
        let package_id = format!("com.assetiweave.outcome-{label}-web");
        let source_id = format!("{adapter_id}-source");
        let dir = root.join("workspace").join(format!("outcome-{label}-web"));
        write_adapter_package(
            &dir,
            &adapter_id,
            &package_id,
            &format!("{label}-web"),
            "web",
        );
        Self {
            adapter_id,
            package_id,
            source_id,
            dir,
        }
    }
}

fn write_adapter_package(
    dir: &Path,
    adapter_id: &str,
    package_id: &str,
    external_id: &str,
    record_kind: &str,
) {
    use std::os::unix::fs::PermissionsExt;

    let (pkg_caps, adapter_caps) = if record_kind == "web" {
        (
            r#"["probe", "web_records", "list_sessions", "read_session"]"#,
            r#"["probe", "web_records", "list_sessions", "read_session"]"#,
        )
    } else {
        (
            r#"["probe", "list_sessions", "read_session"]"#,
            r#"["probe", "list_sessions", "read_session"]"#,
        )
    };

    fs::create_dir_all(dir).expect("create package dir");
    fs::write(
        dir.join("conversation-adapter-package.json"),
        format!(
            r#"{{
  "schema_version": 1,
  "package_id": "{package_id}",
  "name": "Outcome Fixture",
  "version": "1.0.0",
  "min_core_version": "0.1.0",
  "record_kind": "{record_kind}",
  "adapter_manifest": "conversation-adapter.json",
  "capabilities": {pkg_caps},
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
  "id": "{adapter_id}",
  "name": "Outcome Fixture",
  "version": "1.0.0",
  "protocol_version": 1,
  "command": ["adapter.sh"],
  "capabilities": {adapter_caps},
  "input_kinds": ["directory"]
}}"#
        ),
    )
    .expect("write adapter manifest");
    let executable = dir.join("adapter.sh");
    fs::write(
        &executable,
        format!(
            r#"#!/bin/sh
request=$(cat)
case "$request" in
  *list_sessions*)
    printf '%s\n' '{{"type":"item","item":{{"kind":"session_descriptor","external_id":"{external_id}","version_token":"v1"}}}}'
    printf '%s\n' '{{"type":"complete","item":{{"session_count":1,"snapshot_complete":true}}}}'
    ;;
  *)
    printf '%s\n' '{{"type":"item","item":{{"kind":"session","session":{{"external_id":"{external_id}","source_fingerprint":"v1","turns":[{{"external_id":"turn-1","turn_index":0,"user_text":"hello","parts":[]}}]}}}}}}'
    printf '%s\n' '{{"type":"complete","item":{{"session_count":1}}}}'
    ;;
esac
"#
        ),
    )
    .expect("write adapter script");
    let mut permissions = fs::metadata(&executable)
        .expect("adapter metadata")
        .permissions();
    permissions.set_mode(0o755);
    fs::set_permissions(&executable, permissions).expect("make adapter executable");
}

async fn open_service(db_path: PathBuf) -> AppService {
    let runtime = AppService::bootstrap_runtime(db_path, RuntimeRole::Cli)
        .await
        .expect("bootstrap runtime");
    AppService::from_runtime(&runtime)
}

async fn install(service: &AppService, fixture: &Fixture) {
    service
        .conversations()
        .register_conversation_adapter_local(ConversationAdapterLocalRegisterParams {
            package_dir: fixture.dir.to_string_lossy().to_string(),
            origin: ConversationAdapterPackageOrigin::LocalDirectory,
            source_url: None,
            git_ref: None,
            git_commit: None,
            dry_run: false,
            yes: true,
        })
        .await
        .expect("register local package");
    let now = "2026-01-01T00:00:00Z".to_string();
    service
        .conversations()
        .save_conversation_stream(&ConversationStream {
            id: fixture.source_id.clone(),
            adapter_id: fixture.adapter_id.clone(),
            name: fixture.source_id.clone(),
            kind: ConversationSourceKind::Directory,
            location: fixture.dir.to_string_lossy().to_string(),
            config_json: None,
            created_at: now.clone(),
            updated_at: now,
        })
        .await
        .expect("upsert source");
}

async fn sync_all(service: &AppService) -> serde_json::Value {
    service
        .conversations()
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

async fn history_len(service: &AppService, source_id: &str) -> usize {
    service
        .conversations()
        .list_conversation_sessions(ConversationSessionListParams {
            adapter_id: None,
            source_id: Some(source_id.to_string()),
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
            skill_ids: None,
        })
        .await
        .expect("list sessions")
        .len()
}

/// Number of sync-cursor rows written for a stream. Empty runs must leave it 0.
async fn cursor_rows(service: &AppService, stream_key: &str) -> i64 {
    sqlx::query_scalar("SELECT COUNT(*) FROM conversation_sync_cursors WHERE stream_key = ?1")
        .bind(stream_key)
        .fetch_one(service.pool())
        .await
        .expect("count cursor rows")
}

/// Current `conversations` domain revision (#345). Missing reads as 0.
async fn conversations_revision(service: &AppService) -> i64 {
    sqlx::query_scalar("SELECT revision FROM state_revisions WHERE domain = 'conversations'")
        .fetch_optional(service.pool())
        .await
        .expect("read conversations revision")
        .unwrap_or(0)
}

/// The managed directory the package was installed into (not the source dir).
async fn installed_dir(service: &AppService, adapter_id: &str) -> PathBuf {
    service
        .conversations()
        .list_conversation_adapters()
        .await
        .expect("list adapters")
        .into_iter()
        .find(|adapter| adapter.id == adapter_id)
        .and_then(|adapter| adapter.manifest_path)
        .and_then(|path| Path::new(&path).parent().map(Path::to_path_buf))
        .expect("installed adapter directory")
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

fn outcome(result: &serde_json::Value) -> &str {
    result["outcome"].as_str().expect("outcome string")
}

#[tokio::test(flavor = "multi_thread")]
async fn no_installed_plugins_when_nothing_is_installed() {
    let temp = TempHome::new("none-installed");
    let service = open_service(temp.db_path()).await;
    assert!(
        service
            .conversations()
            .list_conversation_adapters()
            .await
            .expect("list adapters")
            .is_empty(),
        "a fresh isolated runtime ships no built-in adapters"
    );

    let result = sync_all(&service).await;

    assert_eq!(outcome(&result), "no_installed_plugins");
    assert_eq!(result["results"].as_array().map(Vec::len), Some(0));
    assert!(skipped_plugins(&result).is_empty());
    drop(service);
}

#[tokio::test(flavor = "multi_thread")]
async fn no_enabled_plugins_when_the_declaration_is_empty() {
    let temp = TempHome::new("none-enabled");
    let fixture = Fixture::new(temp.root(), "none-enabled");
    let service = open_service(temp.db_path()).await;
    install(&service, &fixture).await;
    // Declarative disable: the installed plugin is no longer enabled.
    service
        .conversations()
        .set_conversation_adapter_enabled(&fixture.adapter_id, false)
        .await
        .expect("disable plugin");
    let revision_before = conversations_revision(&service).await;

    let result = sync_all(&service).await;

    assert_eq!(outcome(&result), "no_enabled_plugins");
    assert_eq!(result["results"].as_array().map(Vec::len), Some(0));
    assert_eq!(
        skipped_plugins(&result),
        vec![(fixture.package_id.clone(), "plugin_disabled".to_string())]
    );
    // Empty run: no cursor written, no sessions imported, no revision bump.
    assert_eq!(cursor_rows(&service, &fixture.source_id).await, 0);
    assert_eq!(history_len(&service, &fixture.source_id).await, 0);
    assert_eq!(
        conversations_revision(&service).await,
        revision_before,
        "empty run must not bump the conversations revision"
    );
    drop(service);
}

#[tokio::test(flavor = "multi_thread")]
async fn enabled_plugins_unavailable_when_every_enabled_plugin_is_broken() {
    let temp = TempHome::new("all-broken");
    let fixture = Fixture::new(temp.root(), "all-broken");
    let service = open_service(temp.db_path()).await;
    install(&service, &fixture).await;
    // Break the installed plugin directory on disk while keeping it declared.
    let installed = installed_dir(&service, &fixture.adapter_id).await;
    fs::remove_dir_all(&installed).expect("remove installed package");
    let revision_before = conversations_revision(&service).await;

    let result = sync_all(&service).await;

    assert_eq!(outcome(&result), "enabled_plugins_unavailable");
    assert_eq!(result["results"].as_array().map(Vec::len), Some(0));
    assert_eq!(
        skipped_plugins(&result),
        vec![(fixture.package_id.clone(), "plugin_unavailable".to_string())]
    );
    assert_eq!(cursor_rows(&service, &fixture.source_id).await, 0);
    assert_eq!(history_len(&service, &fixture.source_id).await, 0);
    assert_eq!(
        conversations_revision(&service).await,
        revision_before,
        "empty run must not bump the conversations revision"
    );
    drop(service);
}

#[tokio::test(flavor = "multi_thread")]
async fn partial_corrupt_plugin_still_ran_and_lists_only_the_broken_plugin() {
    let temp = TempHome::new("partial");
    let good = Fixture::new(temp.root(), "good");
    let broken = Fixture::new(temp.root(), "broken");
    let service = open_service(temp.db_path()).await;
    install(&service, &good).await;
    install(&service, &broken).await;
    let broken_installed = installed_dir(&service, &broken.adapter_id).await;
    fs::remove_dir_all(&broken_installed).expect("remove broken installed package");
    let revision_before = conversations_revision(&service).await;

    let result = sync_all(&service).await;

    assert_eq!(outcome(&result), "ran");
    assert_eq!(
        result["results"].as_array().map(Vec::len),
        Some(1),
        "the healthy plugin still syncs: {result}"
    );
    assert_eq!(
        skipped_plugins(&result),
        vec![(broken.package_id.clone(), "plugin_unavailable".to_string())],
        "only the broken plugin is listed"
    );
    // The healthy plugin advanced its own cursor and imported its session, which
    // bumps the conversations revision exactly like a normal sync.
    assert_eq!(cursor_rows(&service, &good.source_id).await, 1);
    assert_eq!(history_len(&service, &good.source_id).await, 1);
    assert_eq!(cursor_rows(&service, &broken.source_id).await, 0);
    assert!(
        conversations_revision(&service).await > revision_before,
        "a real (partial) sync bumps the conversations revision"
    );
    drop(service);
}

#[tokio::test(flavor = "multi_thread")]
async fn explicit_missing_target_is_still_not_found() {
    let temp = TempHome::new("not-found");
    let fixture = Fixture::new(temp.root(), "not-found");
    let service = open_service(temp.db_path()).await;
    install(&service, &fixture).await;

    let by_adapter = service
        .conversations()
        .sync_conversations(ConversationSyncParams {
            source_id: None,
            adapter_id: Some("does-not-exist".to_string()),
            record_kind: Some("session".to_string()),
            mode: ConversationSyncMode::Full,
            dry_run: false,
        })
        .await;
    let error = by_adapter.expect_err("explicit missing adapter must be NotFound");
    assert!(matches!(error, AppError::NotFound(_)), "got {error:?}");
    assert!(
        error.to_string().contains("does-not-exist"),
        "the message must name the missing target: {error}"
    );

    let by_source = service
        .conversations()
        .sync_conversations(ConversationSyncParams {
            source_id: Some("does-not-exist-source".to_string()),
            adapter_id: None,
            record_kind: Some("session".to_string()),
            mode: ConversationSyncMode::Full,
            dry_run: false,
        })
        .await;
    assert!(
        matches!(by_source, Err(AppError::NotFound(_))),
        "explicit missing source must be NotFound"
    );
    drop(service);
}

#[tokio::test(flavor = "multi_thread")]
async fn web_sync_is_not_masked_by_enabled_session_plugins() {
    let temp = TempHome::new("web-scope");
    let session = Fixture::new(temp.root(), "session-only");
    let web = Fixture::new_web(temp.root(), "web-disabled");
    let service = open_service(temp.db_path()).await;
    install(&service, &session).await;
    install(&service, &web).await;
    service
        .conversations()
        .set_conversation_adapter_enabled(&web.adapter_id, false)
        .await
        .expect("disable web plugin while keeping session plugin enabled");

    let result = service
        .conversations()
        .sync_conversations(ConversationSyncParams {
            source_id: None,
            adapter_id: None,
            record_kind: Some("web".to_string()),
            mode: ConversationSyncMode::Full,
            dry_run: false,
        })
        .await
        .expect("web sync returns structured outcome");

    assert_eq!(outcome(&result), "no_enabled_plugins");
    assert_eq!(result["results"].as_array().map(Vec::len), Some(0));
    assert_eq!(
        skipped_plugins(&result),
        vec![(web.package_id.clone(), "plugin_disabled".to_string())]
    );
    drop(service);
}

#[tokio::test(flavor = "multi_thread")]
async fn filtered_adapter_sync_reports_no_enabled_plugins_even_if_another_adapter_is_enabled() {
    let temp = TempHome::new("adapter-scope");
    let enabled_fixture = Fixture::new(temp.root(), "enabled");
    let disabled_fixture = Fixture::new(temp.root(), "disabled");
    let service = open_service(temp.db_path()).await;
    install(&service, &enabled_fixture).await;
    install(&service, &disabled_fixture).await;
    service
        .conversations()
        .set_conversation_adapter_enabled(&disabled_fixture.adapter_id, false)
        .await
        .expect("disable target adapter");

    let result = service
        .conversations()
        .sync_conversations(ConversationSyncParams {
            source_id: None,
            adapter_id: Some(disabled_fixture.adapter_id.clone()),
            record_kind: Some("session".to_string()),
            mode: ConversationSyncMode::Full,
            dry_run: false,
        })
        .await
        .expect("filtered adapter sync returns structured outcome");

    assert_eq!(outcome(&result), "no_enabled_plugins");
    assert_eq!(result["results"].as_array().map(Vec::len), Some(0));
    assert_eq!(
        skipped_plugins(&result),
        vec![(
            disabled_fixture.package_id.clone(),
            "plugin_disabled".to_string()
        )]
    );
    drop(service);
}

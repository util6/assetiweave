#![cfg(unix)]

//! #422: scope-aware "last successful conversation sync" aggregation and the
//! conversation read-path boundary guard.
//!
//! These cases run at the `AppService` seam against a temporary SQLite database
//! and a temporary `ASSETIWEAVE_HOME`, mirroring `conversation_sync_outcome.rs`.
//! They prove that `conversation_last_sync_at` only aggregates *declared
//! enabled* local `session` adapters with a success status, and that the
//! conversation list read path never triggers a sync (the desktop ResidentHost
//! boundary).

use asset_service::conversations::{
    ConversationAdapterLocalRegisterParams, ConversationSessionListParams,
};
use asset_service::conversations::{
    ConversationAdapterPackageOrigin, ConversationSourceKind, ConversationStream,
};
use asset_service::memory::UnprocessedSessionScanParams;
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
        let root = std::env::temp_dir().join(format!("aiw-422-{label}-{}", Uuid::new_v4()));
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
    source_id: String,
    dir: PathBuf,
}

impl Fixture {
    fn new_session(root: &Path, label: &str) -> Self {
        Self::new(root, label, format!("422-{label}"), "session", false)
    }

    fn new_web(root: &Path, label: &str) -> Self {
        Self::new(root, label, format!("422-{label}-web"), "web", false)
    }

    fn new_with_marker(root: &Path, label: &str) -> Self {
        Self::new(root, label, format!("422-{label}"), "session", true)
    }

    fn new(root: &Path, label: &str, adapter_id: String, record_kind: &str, marker: bool) -> Self {
        let package_id = format!("com.assetiweave.422-{label}");
        let source_id = format!("{adapter_id}-source");
        let dir = root.join("workspace").join(label);
        write_adapter_package(
            &dir,
            &adapter_id,
            &package_id,
            &format!("422-{label}-session-1"),
            record_kind,
            marker.then(|| dir.join("invoked.log")),
        );
        Self {
            adapter_id,
            source_id,
            dir,
        }
    }

    fn marker_path(&self) -> PathBuf {
        self.dir.join("invoked.log")
    }
}

fn write_adapter_package(
    dir: &Path,
    adapter_id: &str,
    package_id: &str,
    external_id: &str,
    record_kind: &str,
    marker: Option<PathBuf>,
) {
    use std::os::unix::fs::PermissionsExt;

    let caps = if record_kind == "web" {
        r#"["probe", "web_records", "list_sessions", "read_session"]"#
    } else {
        r#"["probe", "list_sessions", "read_session"]"#
    };
    let marker_line = match marker {
        Some(path) => format!("printf 'invoked\\n' >> '{0}'\n", path.display()),
        None => String::new(),
    };

    fs::create_dir_all(dir).expect("create package dir");
    fs::write(
        dir.join("conversation-adapter-package.json"),
        format!(
            r#"{{
  "schema_version": 1,
  "package_id": "{package_id}",
  "name": "422 Fixture",
  "version": "1.0.0",
  "min_core_version": "0.1.0",
  "record_kind": "{record_kind}",
  "adapter_manifest": "conversation-adapter.json",
  "capabilities": {caps},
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
  "name": "422 Fixture",
  "version": "1.0.0",
  "protocol_version": 1,
  "command": ["adapter.sh"],
  "capabilities": {caps},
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
{marker_line}case "$request" in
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

/// Seed one sync-cursor row directly, so status/time combinations are exact.
async fn seed_cursor(
    service: &AppService,
    stream_key: &str,
    adapter_id: &str,
    last_synced_at: &str,
    last_sync_status: &str,
) {
    sqlx::query(
        "INSERT INTO conversation_sync_cursors \
         (stream_key, adapter_id, last_synced_at, last_sync_status, updated_at) \
         VALUES (?1, ?2, ?3, ?4, ?3)",
    )
    .bind(stream_key)
    .bind(adapter_id)
    .bind(last_synced_at)
    .bind(last_sync_status)
    .execute(service.pool())
    .await
    .expect("seed sync cursor");
}

async fn cursor_rows(service: &AppService) -> i64 {
    sqlx::query_scalar("SELECT COUNT(*) FROM conversation_sync_cursors")
        .fetch_one(service.pool())
        .await
        .expect("count cursor rows")
}

fn session_list_params(source_id: &str) -> ConversationSessionListParams {
    ConversationSessionListParams {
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
    }
}

#[tokio::test]
async fn last_sync_at_counts_only_successful_statuses_of_enabled_session_adapters() {
    let temp = TempHome::new("last-sync-success");
    let session = Fixture::new_session(temp.root(), "success");
    let service = open_service(temp.db_path()).await;
    install(&service, &session).await;

    // A failed run lands *later* than the successful one but must never win.
    seed_cursor(
        &service,
        &session.source_id,
        &session.adapter_id,
        "2026-12-01T10:00:00+00:00",
        "completed",
    )
    .await;
    seed_cursor(
        &service,
        "422-success-failed",
        &session.adapter_id,
        "2026-12-01T11:00:00+00:00",
        "failed",
    )
    .await;
    seed_cursor(
        &service,
        "422-success-cancelled",
        &session.adapter_id,
        "2026-12-01T12:00:00+00:00",
        "cancelled",
    )
    .await;
    seed_cursor(
        &service,
        "422-success-running",
        &session.adapter_id,
        "2026-12-01T13:00:00+00:00",
        "running",
    )
    .await;

    let latest = service
        .conversations()
        .conversation_last_sync_at(None)
        .await
        .expect("latest sync time");
    assert_eq!(
        latest.as_deref(),
        Some("2026-12-01T10:00:00+00:00"),
        "failed / cancelled / running rows must not be treated as a successful sync"
    );
}

#[tokio::test]
async fn last_sync_at_treats_partial_success_as_success() {
    let temp = TempHome::new("last-sync-partial");
    let session = Fixture::new_session(temp.root(), "partial");
    let service = open_service(temp.db_path()).await;
    install(&service, &session).await;

    seed_cursor(
        &service,
        "422-partial-completed",
        &session.adapter_id,
        "2026-12-02T08:00:00+00:00",
        "completed",
    )
    .await;
    seed_cursor(
        &service,
        "422-partial-partial",
        &session.adapter_id,
        "2026-12-02T09:30:00+00:00",
        "partial_success",
    )
    .await;

    let latest = service
        .conversations()
        .conversation_last_sync_at(None)
        .await
        .expect("latest sync time");
    assert_eq!(
        latest.as_deref(),
        Some("2026-12-02T09:30:00+00:00"),
        "partial_success is a successful run and must be the max"
    );
}

#[tokio::test]
async fn last_sync_at_ignores_web_adapter_completed_rows() {
    let temp = TempHome::new("last-sync-web");
    let session = Fixture::new_session(temp.root(), "web-local");
    let web = Fixture::new_web(temp.root(), "web-remote");
    let service = open_service(temp.db_path()).await;
    install(&service, &session).await;
    install(&service, &web).await;

    seed_cursor(
        &service,
        &session.source_id,
        &session.adapter_id,
        "2026-12-03T07:00:00+00:00",
        "completed",
    )
    .await;
    // Web account imports also write `completed`; they must not pollute the
    // local session scope.
    seed_cursor(
        &service,
        &web.source_id,
        &web.adapter_id,
        "2026-12-03T18:00:00+00:00",
        "completed",
    )
    .await;

    let latest = service
        .conversations()
        .conversation_last_sync_at(None)
        .await
        .expect("latest sync time");
    assert_eq!(
        latest.as_deref(),
        Some("2026-12-03T07:00:00+00:00"),
        "web adapter rows must be excluded from the session scope"
    );
}

#[tokio::test]
async fn last_sync_at_ignores_adapters_without_enablement_declaration() {
    let temp = TempHome::new("last-sync-disabled");
    let enabled = Fixture::new_session(temp.root(), "enabled");
    let disabled = Fixture::new_session(temp.root(), "disabled");
    let service = open_service(temp.db_path()).await;
    install(&service, &enabled).await;
    install(&service, &disabled).await;
    service
        .conversations()
        .set_conversation_adapter_enabled(&disabled.adapter_id, false)
        .await
        .expect("disable adapter");

    seed_cursor(
        &service,
        &enabled.source_id,
        &enabled.adapter_id,
        "2026-12-04T06:00:00+00:00",
        "completed",
    )
    .await;
    seed_cursor(
        &service,
        &disabled.source_id,
        &disabled.adapter_id,
        "2026-12-04T20:00:00+00:00",
        "completed",
    )
    .await;

    let latest = service
        .conversations()
        .conversation_last_sync_at(None)
        .await
        .expect("latest sync time");
    assert_eq!(
        latest.as_deref(),
        Some("2026-12-04T06:00:00+00:00"),
        "only declared-enabled adapters define the current scope"
    );
}

#[tokio::test]
async fn last_sync_at_narrows_to_the_requested_adapter() {
    let temp = TempHome::new("last-sync-narrow");
    let first = Fixture::new_session(temp.root(), "narrow-first");
    let second = Fixture::new_session(temp.root(), "narrow-second");
    let service = open_service(temp.db_path()).await;
    install(&service, &first).await;
    install(&service, &second).await;

    seed_cursor(
        &service,
        &first.source_id,
        &first.adapter_id,
        "2026-12-05T09:00:00+00:00",
        "completed",
    )
    .await;
    seed_cursor(
        &service,
        &second.source_id,
        &second.adapter_id,
        "2026-12-05T15:00:00+00:00",
        "completed",
    )
    .await;

    let all = service
        .conversations()
        .conversation_last_sync_at(None)
        .await
        .expect("latest sync time");
    assert_eq!(all.as_deref(), Some("2026-12-05T15:00:00+00:00"));

    let narrowed = service
        .conversations()
        .conversation_last_sync_at(Some(first.adapter_id.as_str()))
        .await
        .expect("latest sync time narrowed");
    assert_eq!(
        narrowed.as_deref(),
        Some("2026-12-05T09:00:00+00:00"),
        "an adapter filter must collapse the scope to that adapter"
    );
}

#[tokio::test]
async fn last_sync_at_is_empty_without_any_cursor_row() {
    let temp = TempHome::new("last-sync-empty");
    let session = Fixture::new_session(temp.root(), "empty");
    let service = open_service(temp.db_path()).await;
    install(&service, &session).await;

    let latest = service
        .conversations()
        .conversation_last_sync_at(None)
        .await
        .expect("latest sync time");
    assert_eq!(latest, None, "never synced must be an empty value");

    let never_installed = service
        .conversations()
        .conversation_last_sync_at(Some("not-installed-adapter"))
        .await
        .expect("latest sync time for unknown adapter");
    assert_eq!(never_installed, None);
}

#[tokio::test]
async fn last_sync_at_is_empty_when_only_web_adapters_are_in_scope() {
    let temp = TempHome::new("last-sync-web-only");
    let web = Fixture::new_web(temp.root(), "web-only");
    let service = open_service(temp.db_path()).await;
    install(&service, &web).await;

    seed_cursor(
        &service,
        &web.source_id,
        &web.adapter_id,
        "2026-12-06T21:00:00+00:00",
        "completed",
    )
    .await;

    let latest = service
        .conversations()
        .conversation_last_sync_at(None)
        .await
        .expect("latest sync time");
    assert_eq!(latest, None);
}

#[tokio::test]
async fn conversation_list_read_path_never_triggers_a_sync() {
    let temp = TempHome::new("list-read-only");
    let fixture = Fixture::new_with_marker(temp.root(), "read-only");
    let service = open_service(temp.db_path()).await;
    install(&service, &fixture).await;
    // Registration probes the adapter once (`probe` capability), so clear the
    // invocation marker and prove the read path alone never re-executes it.
    fs::remove_file(fixture.marker_path()).ok();
    assert!(!fixture.marker_path().exists());

    let sessions = service
        .conversations()
        .list_conversation_sessions(session_list_params(&fixture.source_id))
        .await
        .expect("list sessions");
    assert!(sessions.is_empty(), "list must read the cache only");

    let unprocessed = service
        .memory()
        .list_unprocessed_conversation_sessions(UnprocessedSessionScanParams {
            list: session_list_params(&fixture.source_id),
            limit: 50,
            offset: 0,
        })
        .await
        .expect("list unprocessed sessions");
    assert!(unprocessed.is_empty());

    assert!(
        !fixture.marker_path().exists(),
        "conversation list must never execute the adapter (desktop ResidentHost must stay sync-free)"
    );
    assert_eq!(
        cursor_rows(&service).await,
        0,
        "conversation list must not advance or create sync cursors"
    );
}

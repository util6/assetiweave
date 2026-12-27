//! ADR-0030: Composite runtime hash over driver tree + shared `cleaning/` core.
//!
//! Verifies that:
//! 1. An unchanged composite hash skips incremental re-reading even when source
//!    payload text changed behind a stable `version_token`.
//! 2. Editing a file inside `$ASSETIWEAVE_HOME/conversation-adapters/cleaning/`
//!    changes `adapter_runtime_content_hash`, triggering an incremental reparse
//!    and refreshing the persisted watermark.
//! 3. A session that disappears from the source retains all turns and QA through
//!    reparse and full sync.

use ::conversations::materialize_cleaning_runtime_scripts_at;
use asset_service::conversations::{
    adapter_runtime_content_hash, ConversationAdapterLocalRegisterParams,
    ConversationAdapterPackageOrigin, ConversationSourceKind, ConversationStream,
    ConversationSyncMode, ConversationSyncParams,
};
use asset_service::{AppService, RuntimeRole};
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
        let root = std::env::temp_dir().join(format!("aiw-204-{label}-{}", Uuid::new_v4()));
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

    fn cleaning_dir(&self) -> PathBuf {
        self.home().join("conversation-adapters").join("cleaning")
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

const ADAPTER_ID: &str = "hash-reparse-fixture";
const PACKAGE_ID: &str = "com.util6.hash-reparse";

const DRIVER_SCRIPT: &str = r#"function loadState(host, source) {
  const path = source && typeof source.location === "string" ? source.location.trim() : "";
  if (!path) return [];
  const st = host.fs.stat(path);
  if (!st || !st.exists || !st.isFile) return [];
  return JSON.parse(host.fs.readText(path));
}

export function probe() {
  return { revision: 1 };
}

export function listSessions(host, source) {
  const rows = loadState(host, source);
  return {
    descriptors: rows.map((row) => ({
      external_id: row.id,
      version_token: row.token,
    })),
    snapshot_complete: true,
  };
}

export function readSession(host, source, params) {
  const wanted = params && params.session_id ? params.session_id : null;
  const rows = loadState(host, source).filter((row) => !wanted || row.id === wanted);
  return {
    sessions: rows.map((row) => ({
      external_id: row.id,
      title: "Session " + row.id,
      source_fingerprint: row.token,
      turns: [{
        external_id: "t1",
        turn_index: 0,
        user_text: row.question,
        parts: [{ role: "assistant", kind: "text", text: row.answer }],
      }],
    })),
  };
}
"#;

fn write_adapter_package(package_dir: &Path) {
    write_adapter_package_version(package_dir, "1.0.0", 1);
}

fn write_adapter_package_version(
    package_dir: &Path,
    package_version: &str,
    projection_version: u32,
) {
    fs::create_dir_all(package_dir).expect("create package dir");
    fs::write(
        package_dir.join("conversation-adapter-package.json"),
        format!(
            r#"{{
  "schema_version": 1,
  "package_id": "{PACKAGE_ID}",
  "name": "Hash Reparse Fixture",
  "version": "{package_version}",
  "min_core_version": "0.1.0",
  "record_kind": "session",
  "adapter_manifest": "conversation-adapter.json",
  "capabilities": ["probe", "list_sessions", "read_session"],
  "runtime": {{ "protocol": "embedded-js" }},
  "changelog": []
}}"#
        ),
    )
    .expect("write package manifest");
    fs::write(
        package_dir.join("conversation-adapter.json"),
        format!(
            r#"{{
  "schema_version": 1,
  "id": "{ADAPTER_ID}",
  "name": "Hash Reparse Fixture",
  "version": "{package_version}",
  "protocol_version": 1,
  "projection_version": {projection_version},
  "runtime": {{ "type": "embedded_js", "entry": "driver.mjs" }},
  "capabilities": ["probe", "list_sessions", "read_session"],
  "input_kinds": ["directory"]
}}"#
        ),
    )
    .expect("write adapter manifest");
    fs::write(package_dir.join("driver.mjs"), DRIVER_SCRIPT).expect("write driver script");
}

fn write_state(path: &Path, sessions: &[(&str, &str, &str, &str)]) {
    let payload: Vec<serde_json::Value> = sessions
        .iter()
        .map(|(id, token, question, answer)| {
            serde_json::json!({
                "id": id,
                "token": token,
                "question": question,
                "answer": answer,
            })
        })
        .collect();
    fs::write(path, serde_json::to_string(&payload).unwrap()).expect("write state json");
}

async fn open_service(db_path: PathBuf) -> AppService {
    let runtime = AppService::bootstrap_runtime(db_path, RuntimeRole::Cli)
        .await
        .expect("bootstrap runtime");
    AppService::from_runtime(&runtime)
}

async fn register_fixture(service: &AppService, package_dir: &Path) {
    service
        .conversations()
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
        .expect("register local adapter package");
}

async fn upsert_source(service: &AppService, source_id: &str, location: &Path) {
    let now = "2026-01-01T00:00:00Z".to_string();
    service
        .conversations()
        .save_conversation_stream(&ConversationStream {
            id: source_id.to_string(),
            adapter_id: ADAPTER_ID.to_string(),
            name: format!("source {source_id}"),
            kind: ConversationSourceKind::Directory,
            location: location.to_string_lossy().to_string(),
            config_json: None,
            created_at: now.clone(),
            updated_at: now,
        })
        .await
        .expect("upsert source");
}

async fn sync(service: &AppService, source_id: &str, mode: ConversationSyncMode) {
    service
        .conversations()
        .sync_conversations(ConversationSyncParams {
            source_id: Some(source_id.to_string()),
            adapter_id: None,
            record_kind: Some("session".to_string()),
            mode,
            dry_run: false,
        })
        .await
        .expect("sync conversation source");
}

async fn synced_adapter_hash(service: &AppService, source_id: &str) -> Option<String> {
    sqlx::query_scalar(
        "SELECT synced_adapter_hash FROM conversation_sync_cursors WHERE stream_key = ?1",
    )
    .bind(source_id)
    .fetch_one(service.pool())
    .await
    .expect("load synced adapter hash")
}

async fn current_runtime_hash(service: &AppService) -> String {
    let adapter = service
        .conversations()
        .list_conversation_adapters()
        .await
        .expect("list adapters")
        .into_iter()
        .find(|adapter| adapter.id == ADAPTER_ID)
        .expect("fixture adapter registered");
    adapter_runtime_content_hash(&adapter)
        .expect("compute runtime hash")
        .expect("fixture adapter has a content hash")
}

async fn session_turns(
    service: &AppService,
    source_id: &str,
    external_id: &str,
) -> Vec<(String, String)> {
    let rows = sqlx::query(
        r#"
        SELECT qa.codec, qa.qa_blob
        FROM conversation_turn_qa qa
        JOIN conversation_sessions sessions
          ON sessions.session_id = qa.session_id
        WHERE sessions.source_id = ?1 AND sessions.external_id = ?2
        ORDER BY qa.turn_index
        "#,
    )
    .bind(source_id)
    .bind(external_id)
    .fetch_all(service.pool())
    .await
    .expect("load session turns");
    rows.iter()
        .map(|row| {
            let qa = asset_service::conversations::decode_turn_qa_row(row).expect("decode turn qa");
            (qa.p, qa.r.unwrap_or_default())
        })
        .collect()
}

async fn turn_count(service: &AppService, source_id: &str, external_id: &str) -> i64 {
    sqlx::query_scalar(
        r#"
        SELECT COUNT(*)
        FROM conversation_turns turns
        JOIN conversation_sessions sessions
          ON sessions.session_id = turns.session_id
        WHERE sessions.source_id = ?1 AND sessions.external_id = ?2
        "#,
    )
    .bind(source_id)
    .bind(external_id)
    .fetch_one(service.pool())
    .await
    .expect("count session turns")
}

#[tokio::test(flavor = "multi_thread")]
async fn cleaning_core_hash_drift_reparses_incrementally_and_refreshes_watermark() {
    let temp = TempHome::new("drift");
    let state_path = temp.root().join("state.json");
    write_state(&state_path, &[("s-1", "v1", "Q1", "A1")]);

    let source_id = "hash-reparse-source";
    let package_dir = temp.root().join("workspace").join("hash-reparse-fixture");
    write_adapter_package(&package_dir);

    let service = open_service(temp.root().join("app.db")).await;
    materialize_cleaning_runtime_scripts_at(&temp.cleaning_dir()).expect("materialize cleaning");
    register_fixture(&service, &package_dir).await;
    upsert_source(&service, source_id, &state_path).await;

    sync(&service, source_id, ConversationSyncMode::Incremental).await;
    let first_hash = synced_adapter_hash(&service, source_id)
        .await
        .expect("first sync stamps the adapter hash");
    assert_eq!(first_hash, current_runtime_hash(&service).await);
    assert_eq!(
        session_turns(&service, source_id, "s-1").await,
        vec![("Q1".to_string(), "A1".to_string())]
    );

    // Same version token + same composite hash must skip re-reading.
    write_state(&state_path, &[("s-1", "v1", "Q1", "A2-reparsed")]);
    sync(&service, source_id, ConversationSyncMode::Incremental).await;
    assert_eq!(
        session_turns(&service, source_id, "s-1").await,
        vec![("Q1".to_string(), "A1".to_string())]
    );

    // Editing a file inside cleaning/ without bumping projection_version updates
    // the audit watermark while preserving session watermarks (see observations.rs).
    let budget_file = temp
        .cleaning_dir()
        .join("passes")
        .join("07-text-budget.mjs");
    let orig = fs::read_to_string(&budget_file).expect("read cleaning pass");
    fs::write(&budget_file, format!("{orig}\n// bump digest\n")).expect("edit cleaning pass");

    sync(&service, source_id, ConversationSyncMode::Incremental).await;
    let drifted_hash = synced_adapter_hash(&service, source_id)
        .await
        .expect("second sync updates adapter audit watermark");
    assert_ne!(drifted_hash, first_hash);
    assert_eq!(drifted_hash, current_runtime_hash(&service).await);
    assert_eq!(
        session_turns(&service, source_id, "s-1").await,
        vec![("Q1".to_string(), "A1".to_string())],
        "hash drift without semantic version bump must preserve session watermarks"
    );

    // Bumping projection_version (1 -> 2) triggers incremental reparse.
    write_adapter_package_version(&package_dir, "1.0.1", 2);
    register_fixture(&service, &package_dir).await;
    sync(&service, source_id, ConversationSyncMode::Incremental).await;
    let bumped_hash = synced_adapter_hash(&service, source_id)
        .await
        .expect("third sync refreshes adapter hash");
    assert_eq!(bumped_hash, current_runtime_hash(&service).await);
    assert_eq!(
        session_turns(&service, source_id, "s-1").await,
        vec![("Q1".to_string(), "A2-reparsed".to_string())]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn missing_source_session_keeps_all_turns_and_qa_through_reparse_and_full_sync() {
    let temp = TempHome::new("missing");
    let state_path = temp.root().join("state.json");
    write_state(
        &state_path,
        &[
            ("s-keep", "v1", "Q-keep", "A-keep"),
            ("s-gone", "v1", "Q-gone", "A-gone"),
        ],
    );

    let source_id = "hash-reparse-missing-source";
    let package_dir = temp.root().join("workspace").join("hash-reparse-fixture");
    write_adapter_package(&package_dir);

    let service = open_service(temp.root().join("app.db")).await;
    materialize_cleaning_runtime_scripts_at(&temp.cleaning_dir()).expect("materialize cleaning");
    register_fixture(&service, &package_dir).await;
    upsert_source(&service, source_id, &state_path).await;

    sync(&service, source_id, ConversationSyncMode::Incremental).await;
    assert_eq!(turn_count(&service, source_id, "s-gone").await, 1);

    // Drop s-gone from source and force reparse via cleaning/ edit + full sync.
    write_state(&state_path, &[("s-keep", "v1", "Q-keep", "A-keep")]);
    let budget_file = temp
        .cleaning_dir()
        .join("passes")
        .join("07-text-budget.mjs");
    let orig = fs::read_to_string(&budget_file).expect("read cleaning pass");
    fs::write(&budget_file, format!("{orig}\n// bump digest 2\n")).expect("edit cleaning pass");

    sync(&service, source_id, ConversationSyncMode::Incremental).await;
    sync(&service, source_id, ConversationSyncMode::Full).await;
    assert_eq!(turn_count(&service, source_id, "s-gone").await, 1);
    assert_eq!(
        session_turns(&service, source_id, "s-gone").await,
        vec![("Q-gone".to_string(), "A-gone".to_string())]
    );
}

//! #410：`LocalWebBridge + AppService + 临时 SQLite` 端到端黑盒集成测试。
//!
//! 每个用例都在独立的临时 `ASSETIWEAVE_HOME` 与临时 SQLite 上引导运行时，
//! 把真实的 `gemini-web` 适配器包安装进受管目录，并在 `127.0.0.1:<随机空闲端口>`
//! 上启动桥接服务，然后只用 HTTP 线级协议与 SQLite 断言行为。

use asset_service::accounts::AccountSetEnabledParams;
use asset_service::conversations::ConversationAdapterPackageOrigin;
use asset_service::conversations::{
    ConversationAdapterLocalRegisterParams, ConversationSearchParams,
};
use asset_service::AppService;
use asset_service::{AppHost, RuntimeRole};
use serde_json::{json, Value};
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use uuid::Uuid;

static HOME_LOCK: Mutex<()> = Mutex::new(());

const CHROME_ORIGIN: &str = "chrome-extension://abcdefghijklmnopabcdefghijklmnop";
const MOZ_ORIGIN: &str = "moz-extension://6c7c1f0e-4a2b-4c3d-9e5f-0a1b2c3d4e5f";

struct TempHome {
    root: PathBuf,
    previous: Option<OsString>,
    _guard: MutexGuard<'static, ()>,
}

impl TempHome {
    fn new(label: &str) -> Self {
        let guard = HOME_LOCK.lock().unwrap_or_else(|error| error.into_inner());
        let root = std::env::temp_dir().join(format!("aiw-410-{label}-{}", Uuid::new_v4()));
        let home = root.join("home");
        fs::create_dir_all(&home).expect("create temp home");
        let previous = std::env::var_os("ASSETIWEAVE_HOME");
        std::env::set_var("ASSETIWEAVE_HOME", &home);
        Self {
            root,
            previous,
            _guard: guard,
        }
    }

    fn db_path(&self) -> PathBuf {
        self.root.join("app.db")
    }

    fn home(&self) -> PathBuf {
        self.root.join("home")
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

/// 仓库里的真实 `gemini-web` 适配器包目录。
fn gemini_web_package_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../builtin-assets/adapters/drivers/gemini-web")
}

async fn free_port() -> u16 {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind ephemeral port");
    listener.local_addr().expect("local addr").port()
}

struct Bridge {
    service: AppService,
    #[allow(dead_code)]
    runtime: Arc<AppHost>,
    port: u16,
}

async fn boot(temp: &TempHome) -> Bridge {
    let runtime = AppService::bootstrap_runtime(temp.db_path(), RuntimeRole::Cli)
        .await
        .expect("bootstrap runtime");
    let service = AppService::from_runtime(&runtime);
    service
        .conversations()
        .register_conversation_adapter_local(ConversationAdapterLocalRegisterParams {
            package_dir: gemini_web_package_dir().to_string_lossy().to_string(),
            origin: ConversationAdapterPackageOrigin::LocalDirectory,
            source_url: None,
            git_ref: None,
            git_commit: None,
            dry_run: false,
            yes: true,
        })
        .await
        .expect("register gemini-web package");
    service
        .conversations()
        .set_conversation_adapter_enabled("gemini-web", true)
        .await
        .expect("enable gemini-web plugin");
    let port = free_port().await;
    service.start_local_web_bridge_on_port(port).await;
    Bridge {
        service,
        runtime,
        port,
    }
}

struct HttpResponse {
    status: u16,
    body: Option<Value>,
}

async fn post(
    port: u16,
    path: &str,
    origin: Option<&str>,
    token: Option<&str>,
    body: Value,
) -> HttpResponse {
    let payload = body.to_string();
    let mut request = format!(
        "POST {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n",
        payload.len()
    );
    if let Some(origin) = origin {
        request.push_str(&format!("Origin: {origin}\r\n"));
    }
    if let Some(token) = token {
        request.push_str(&format!("Authorization: Bearer {token}\r\n"));
    }
    request.push_str("\r\n");
    request.push_str(&payload);

    let mut stream = TcpStream::connect(("127.0.0.1", port))
        .await
        .expect("connect bridge");
    stream
        .write_all(request.as_bytes())
        .await
        .expect("write request");
    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).await.expect("read response");
    let text = String::from_utf8_lossy(&raw).to_string();
    let (head, body) = text.split_once("\r\n\r\n").unwrap_or((text.as_str(), ""));
    let status = head
        .lines()
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .and_then(|code| code.parse::<u16>().ok())
        .expect("status line");
    let parsed = serde_json::from_str::<Value>(body.trim()).ok();
    HttpResponse {
        status,
        body: parsed,
    }
}

async fn pair(bridge: &Bridge, origin: &str, code: &str) -> (u16, Option<Value>) {
    let response = post(
        bridge.port,
        "/v1/pair",
        Some(origin),
        None,
        json!({
            "code": code,
            "browser": "chrome",
            "profile_label": "Default",
            "extension_version": "1.0.0"
        }),
    )
    .await;
    (response.status, response.body)
}

fn token_of(body: &Option<Value>) -> String {
    body.as_ref()
        .and_then(|value| value["data"]["token"].as_str())
        .expect("pair token")
        .to_string()
}

fn session(external_id: &str, prompt: &str, answer: &str) -> Value {
    json!({
        "external_id": external_id,
        "title": format!("session {external_id}"),
        "project_path": null,
        "started_at": "2026-12-10T00:00:00Z",
        "updated_at": "2026-12-10T00:00:00Z",
        "source_locator": format!("https://gemini.google.com/app/{external_id}"),
        "source_fingerprint": format!("fp-{external_id}"),
        "turns": [{
            "external_id": format!("{external_id}-turn-1"),
            "turn_index": 0,
            "prompt": prompt,
            "title": null,
            "started_at": null,
            "ended_at": null,
            "model": "gemini",
            "parts": [
                {
                    "role": "assistant",
                    "kind": "text",
                    "text": answer,
                    "language": null,
                    "command": null,
                    "cwd": null,
                    "status": null,
                    "exit_code": null,
                    "metadata_json": "{\"content_card\":{\"type\":\"reasoning\",\"format\":\"markdown\"}}"
                },
                {
                    "role": "assistant",
                    "kind": "text",
                    "text": answer,
                    "language": null,
                    "command": null,
                    "cwd": null,
                    "status": null,
                    "exit_code": null,
                    "metadata_json": null
                }
            ]
        }]
    })
}

#[tokio::test(flavor = "multi_thread")]
async fn pairing_and_authentication_reject_bad_origin_token_and_reused_code() {
    let temp = TempHome::new("security");
    let bridge = boot(&temp).await;

    // 公开探活：未配对时 paired = false。
    let hello = post(
        bridge.port,
        "/v1/hello",
        Some(CHROME_ORIGIN),
        None,
        json!({"client":"web-companion","extension_version":"1.0.0","protocol_version":1}),
    )
    .await;
    assert_eq!(hello.status, 200);
    assert_eq!(hello.body.unwrap()["data"]["paired"], json!(false));

    // 非法 Origin 必须被精确拒绝（403）。
    let bad_origin = post(
        bridge.port,
        "/v1/pair",
        Some("https://evil.example.com"),
        None,
        json!({"code":"12345678","browser":"chrome","extension_version":"1.0.0"}),
    )
    .await;
    assert_eq!(bad_origin.status, 403);

    // 没有待消费配对码时配对失败（401）。
    let missing = pair(&bridge, CHROME_ORIGIN, "1234-5678").await;
    assert_eq!(missing.0, 401);

    let code = bridge
        .service
        .web_bridge()
        .generate_local_web_bridge_pairing_code();
    let wrong = pair(&bridge, CHROME_ORIGIN, "0000-0000").await;
    assert_eq!(wrong.0, 401, "wrong pairing code must be rejected");

    let (status, body) = pair(&bridge, CHROME_ORIGIN, &code.code).await;
    assert_eq!(status, 200);
    let token = token_of(&body);

    // 单次消费：同一配对码立即失效。
    let reused = pair(&bridge, CHROME_ORIGIN, &code.code).await;
    assert_eq!(
        reused.0, 401,
        "a consumed pairing code must not be reusable"
    );

    // 错误令牌 → 401。
    let bad_token = post(
        bridge.port,
        "/v1/ext/poll",
        Some(CHROME_ORIGIN),
        Some("not-a-real-token"),
        json!({"poll_mode":"immediate","supported_sites":[],"inflight_task_ids":[]}),
    )
    .await;
    assert_eq!(bad_token.status, 401);

    // 令牌有效但 Origin 与配对锁定值不一致 → 403。
    let bad_origin_ext = post(
        bridge.port,
        "/v1/ext/poll",
        Some(MOZ_ORIGIN),
        Some(&token),
        json!({"poll_mode":"immediate","supported_sites":[],"inflight_task_ids":[]}),
    )
    .await;
    assert_eq!(bad_origin_ext.status, 403);

    // 正确组合 → 200 且下发已启用站点。
    let ok = post(
        bridge.port,
        "/v1/ext/poll",
        Some(CHROME_ORIGIN),
        Some(&token),
        json!({"poll_mode":"immediate","supported_sites":["gemini-web"],"inflight_task_ids":[]}),
    )
    .await;
    assert_eq!(ok.status, 200);
    let payload = ok.body.expect("poll body");
    assert_eq!(
        payload["data"]["sync_config"]["enabled_sites"],
        json!(["gemini-web"])
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn only_token_digest_is_persisted_and_no_cookie_files_are_written() {
    let temp = TempHome::new("no-plaintext");
    let bridge = boot(&temp).await;
    let code = bridge
        .service
        .web_bridge()
        .generate_local_web_bridge_pairing_code();
    let (_, body) = pair(&bridge, CHROME_ORIGIN, &code.code).await;
    let token = token_of(&body);

    let stored: Vec<String> = sqlx::query_scalar("SELECT token_sha256 FROM web_companion_pairings")
        .fetch_all(bridge.service.pool())
        .await
        .expect("read digests");
    assert_eq!(stored.len(), 1);
    assert_ne!(stored[0], token, "the plaintext token must never be stored");

    let dump: String = sqlx::query_scalar(
        "SELECT group_concat(instance_id || '|' || token_sha256 || '|' || locked_origin) \
         FROM web_companion_pairings",
    )
    .fetch_one(bridge.service.pool())
    .await
    .expect("dump pairings");
    assert!(!dump.contains(&token));

    // `companion_bridge` 账号绝不落盘任何 Cookie 凭据文件。
    let credentials_dir = temp.root.join("credentials");
    let credential_files = fs::read_dir(&credentials_dir)
        .map(|entries| entries.count())
        .unwrap_or(0);
    assert_eq!(credential_files, 0, "no credential file may be written");
}

#[tokio::test(flavor = "multi_thread")]
async fn two_browser_profiles_pair_simultaneously_and_revoke_independently() {
    let temp = TempHome::new("two-profiles");
    let bridge = boot(&temp).await;

    let code_a = bridge
        .service
        .web_bridge()
        .generate_local_web_bridge_pairing_code();
    let (status_a, body_a) = pair(&bridge, CHROME_ORIGIN, &code_a.code).await;
    assert_eq!(status_a, 200);
    let token_a = token_of(&body_a);

    let code_b = bridge
        .service
        .web_bridge()
        .generate_local_web_bridge_pairing_code();
    let (status_b, body_b) = pair(&bridge, MOZ_ORIGIN, &code_b.code).await;
    assert_eq!(status_b, 200);
    let token_b = token_of(&body_b);
    assert_ne!(token_a, token_b);

    let instances = bridge
        .service
        .web_bridge()
        .list_web_companion_instances()
        .await
        .expect("list instances");
    assert_eq!(instances.len(), 2);

    let revoked = bridge
        .service
        .web_bridge()
        .revoke_web_companion_instance(&instances[0].instance_id)
        .await
        .expect("revoke");
    assert!(revoked);

    let after = post(
        bridge.port,
        "/v1/ext/poll",
        Some(CHROME_ORIGIN),
        Some(&token_a),
        json!({"poll_mode":"immediate","supported_sites":[],"inflight_task_ids":[]}),
    )
    .await;
    assert_eq!(
        after.status, 401,
        "a revoked instance token must stop working"
    );

    let survivor = post(
        bridge.port,
        "/v1/ext/poll",
        Some(MOZ_ORIGIN),
        Some(&token_b),
        json!({"poll_mode":"immediate","supported_sites":[],"inflight_task_ids":[]}),
    )
    .await;
    assert_eq!(survivor.status, 200);
}

#[tokio::test(flavor = "multi_thread")]
async fn ingest_creates_two_accounts_without_crosstalk_and_advances_revisions() {
    let temp = TempHome::new("ingest");
    let bridge = boot(&temp).await;
    let code = bridge
        .service
        .web_bridge()
        .generate_local_web_bridge_pairing_code();
    let (_, body) = pair(&bridge, CHROME_ORIGIN, &code.code).await;
    let token = token_of(&body);

    let accounts_before: i64 =
        sqlx::query_scalar("SELECT revision FROM state_revisions WHERE domain = 'accounts'")
            .fetch_optional(bridge.service.pool())
            .await
            .expect("accounts revision")
            .unwrap_or(0);
    let conversations_before: i64 =
        sqlx::query_scalar("SELECT revision FROM state_revisions WHERE domain = 'conversations'")
            .fetch_optional(bridge.service.pool())
            .await
            .expect("conversations revision")
            .unwrap_or(0);

    for (identifier, external_id, keyword) in [
        ("alice@example.com", "c_alice", "aliceremarkablekeyword"),
        ("bob@example.com", "c_bob", "bobremarkablekeyword"),
    ] {
        let response = post(
            bridge.port,
            "/v1/ext/ingest",
            Some(CHROME_ORIGIN),
            Some(&token),
            json!({
                "task_id": null,
                "site_id": "gemini-web",
                "account": {"account_identifier": identifier, "display_name": identifier, "avatar_url": null},
                "sessions": [session(external_id, "hello", keyword)],
                "cursor": {"max_updated_at": "2026-12-10T00:00:00Z", "version": 1}
            }),
        )
        .await;
        assert_eq!(response.status, 200, "ingest failed: {:?}", response.body);
        assert_eq!(
            response.body.unwrap()["data"]["imported_sessions"],
            json!(1)
        );
    }

    // 两个邮箱 → 两个独立账号、两个独立数据流，互不串流。
    let account_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM accounts WHERE domain = 'web' AND auth_type = 'companion_bridge'",
    )
    .fetch_one(bridge.service.pool())
    .await
    .expect("count accounts");
    assert_eq!(account_count, 2);

    let crosstalk: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM web_record_sessions s \
         JOIN web_sync_account_configs w ON w.source_id = s.source_id \
         JOIN accounts a ON a.id = w.account_id \
         WHERE (a.account_identifier = 'alice@example.com' AND s.external_id = 'c_bob') \
            OR (a.account_identifier = 'bob@example.com' AND s.external_id = 'c_alice')",
    )
    .fetch_one(bridge.service.pool())
    .await
    .expect("crosstalk check");
    assert_eq!(crosstalk, 0, "sessions must never cross account streams");

    // 声明式卡片投影：reasoning 过程卡片落为 `process` 零件，回答落为 `answer` 零件。
    let doc_rows = sqlx::query("SELECT codec, doc_blob FROM web_record_turn_docs")
        .fetch_all(bridge.service.pool())
        .await
        .expect("process doc rows");
    let process_parts: usize = doc_rows
        .iter()
        .map(|row| {
            asset_service::conversations::decode_turn_doc_row(row)
                .expect("decode web turn doc")
                .parts
                .iter()
                .filter(|p| p.kind == "process")
                .count()
        })
        .sum();
    let qa_rows = sqlx::query("SELECT codec, qa_blob FROM web_record_turn_qa")
        .fetch_all(bridge.service.pool())
        .await
        .expect("answered qa rows");
    let answered_turns: usize = qa_rows
        .iter()
        .filter(|row| {
            asset_service::conversations::decode_turn_qa_row(row)
                .expect("decode web turn qa")
                .r
                .is_some_and(|r| !r.is_empty())
        })
        .count();
    assert!(
        process_parts >= 2,
        "reasoning parts must be projected: {process_parts}"
    );
    assert!(
        answered_turns >= 2,
        "answer turns must be projected: {answered_turns}"
    );

    // 全文检索命中。
    let hits = bridge
        .service
        .conversations()
        .search_conversation_records(ConversationSearchParams {
            record_kind: Some("web".to_string()),
            adapter_id: None,
            source_id: None,
            project_path: None,
            query: "aliceremarkablekeyword".to_string(),
            content_types: Vec::new(),
            card_kinds: Vec::new(),
            semantic_roles: Vec::new(),
            include_prompts: None,
            include_cards: None,
            include_answers: None,
            since: None,
            until: None,
            timeline: false,
            limit: None,
            offset: None,
            search_options: None,
        })
        .await
        .expect("search");
    assert!(hits.total_count > 0, "search must hit the ingested body");

    // 水位推进到 `conversation_streams.config_json.web_sync_cursor`。
    let cursors: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM conversation_streams WHERE config_json LIKE '%web_sync_cursor%'",
    )
    .fetch_one(bridge.service.pool())
    .await
    .expect("cursor rows");
    assert_eq!(cursors, 2);

    // 同事务推进 accounts + conversations。
    let accounts_after: i64 =
        sqlx::query_scalar("SELECT revision FROM state_revisions WHERE domain = 'accounts'")
            .fetch_one(bridge.service.pool())
            .await
            .expect("accounts revision");
    let conversations_after: i64 =
        sqlx::query_scalar("SELECT revision FROM state_revisions WHERE domain = 'conversations'")
            .fetch_one(bridge.service.pool())
            .await
            .expect("conversations revision");
    assert!(accounts_after > accounts_before);
    assert!(conversations_after > conversations_before);
}

#[tokio::test(flavor = "multi_thread")]
async fn disabled_account_refuses_new_sessions_and_stays_disabled() {
    let temp = TempHome::new("disabled");
    let bridge = boot(&temp).await;
    let code = bridge
        .service
        .web_bridge()
        .generate_local_web_bridge_pairing_code();
    let (_, body) = pair(&bridge, CHROME_ORIGIN, &code.code).await;
    let token = token_of(&body);

    let first = post(
        bridge.port,
        "/v1/ext/ingest",
        Some(CHROME_ORIGIN),
        Some(&token),
        json!({
            "site_id": "gemini-web",
            "account": {"account_identifier": "carol@example.com"},
            "sessions": [session("c_carol_1", "hello", "firstanswer")],
            "cursor": {"max_updated_at": "2026-12-10T00:00:00Z"}
        }),
    )
    .await;
    assert_eq!(first.status, 200);
    let account_id = first.body.unwrap()["data"]["account_id"]
        .as_str()
        .expect("account id")
        .to_string();

    bridge
        .service
        .accounts()
        .set_account_enabled(AccountSetEnabledParams {
            account_id: account_id.clone(),
            enabled: false,
        })
        .await
        .expect("disable account");

    let refused = post(
        bridge.port,
        "/v1/ext/ingest",
        Some(CHROME_ORIGIN),
        Some(&token),
        json!({
            "site_id": "gemini-web",
            "account": {"account_identifier": "carol@example.com"},
            "sessions": [session("c_carol_2", "hello", "secondanswer")],
            "cursor": {"max_updated_at": "2026-12-11T00:00:00Z"}
        }),
    )
    .await;
    assert_eq!(refused.status, 409, "a disabled account must refuse writes");

    let status: String = sqlx::query_scalar("SELECT status FROM accounts WHERE id = ?1")
        .bind(&account_id)
        .fetch_one(bridge.service.pool())
        .await
        .expect("account status");
    assert_eq!(status, "disabled", "verification must never re-enable");

    let sessions: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM web_record_sessions WHERE external_id = 'c_carol_2'",
    )
    .fetch_one(bridge.service.pool())
    .await
    .expect("session count");
    assert_eq!(sessions, 0);

    // `/v1/ext/poll` 的 disabled_accounts 覆盖该账号。
    let poll = post(
        bridge.port,
        "/v1/ext/poll",
        Some(CHROME_ORIGIN),
        Some(&token),
        json!({"poll_mode":"immediate","supported_sites":["gemini-web"],"inflight_task_ids":[]}),
    )
    .await;
    assert_eq!(poll.status, 200);
    assert_eq!(
        poll.body.unwrap()["data"]["sync_config"]["disabled_accounts"],
        json!([{"site_id":"gemini-web","account_identifier":"carol@example.com"}])
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn migration_upgrades_non_empty_accounts_and_preserves_all_history() {
    let temp = TempHome::new("migration");
    let bridge = boot(&temp).await;
    let pool = bridge.service.pool();
    let _tenant = "default".to_string();
    let now = "2026-12-01T00:00:00Z".to_string();

    // 造两条存量网页账号：一条有邮箱，一条是空壳；两者都带历史会话。
    for (id, identifier, source_id) in [
        (
            "legacy-with-mail",
            Some("legacy@example.com"),
            "legacy-src-a",
        ),
        ("legacy-empty", None, "legacy-src-b"),
    ] {
        sqlx::query(
            "INSERT INTO accounts (id, domain, provider, auth_type, display_name, \
             account_identifier, avatar_url, status, last_verified_at, expires_at, last_error_code, \
             last_error_message, metadata_json, created_at, updated_at) \
             VALUES (?1, 'web', 'google', 'browser_profile', 'legacy', ?2, NULL, 'needs_reauth', \
             NULL, NULL, 'session_expired', 'boom', NULL, ?3, ?3)",
        )
        .bind(id)
        .bind(identifier)
        .bind(&now)
        .execute(pool)
        .await
        .expect("insert legacy account");
        sqlx::query(
            "INSERT INTO web_sync_account_configs (account_id, site_id, browser_engine, \
             browser_binary_stored_path, profile_stored_path, source_id, keep_alive_enabled, \
             keep_alive_interval_hours, last_synced_at) \
             VALUES (?1, 'gemini-web', NULL, NULL, ?2, ?3, 0, 24, NULL)",
        )
        .bind(id)
        .bind(format!("{id}-profile"))
        .bind(source_id)
        .execute(pool)
        .await
        .expect("insert legacy web config");
        sqlx::query(
            "INSERT INTO conversation_streams (id, adapter_id, name, kind, location, \
             config_json, created_at, updated_at) \
             VALUES (?1, 'gemini-web', 'legacy', 'directory', ?2, NULL, ?3, ?3)",
        )
        .bind(source_id)
        .bind(format!("{source_id}-dir"))
        .bind(&now)
        .execute(pool)
        .await
        .expect("insert legacy stream");
        asset_service::conversations::test_support::seed_three_tier_session_sqlx(
            pool,
            &asset_service::conversations::test_support::SeedSessionRow {
                kind: asset_service::conversations::ConversationRecordKind::Web,
                id_hint: &format!("{id}-session"),
                source_id,
                adapter_id: "gemini-web",
                external_id: &format!("{id}-external"),
                title: "legacy session",
                started_at: Some(&now),
                updated_at: Some(&now),
                source_fingerprint: Some("legacy-fp"),
                created_at: &now,
                imported_at: &now,
                ..Default::default()
            },
        )
        .await
        .expect("insert legacy session");
    }

    let sessions_before: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM web_record_sessions")
        .fetch_one(pool)
        .await
        .expect("count sessions");
    let streams_before: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM conversation_streams")
        .fetch_one(pool)
        .await
        .expect("count streams");

    for statement in MIGRATION_SQL.split(";\n") {
        let trimmed = statement.trim();
        if trimmed.is_empty() {
            continue;
        }
        sqlx::query(trimmed)
            .execute(pool)
            .await
            .unwrap_or_else(|error| panic!("migration statement failed: {error}\n{trimmed}"));
    }

    let auth_type: String =
        sqlx::query_scalar("SELECT auth_type FROM accounts WHERE id = 'legacy-with-mail'")
            .fetch_one(pool)
            .await
            .expect("auth type");
    assert_eq!(auth_type, "companion_bridge");

    let status: String =
        sqlx::query_scalar("SELECT status FROM accounts WHERE id = 'legacy-with-mail'")
            .fetch_one(pool)
            .await
            .expect("status");
    assert_eq!(status, "active");

    let error_code: Option<String> =
        sqlx::query_scalar("SELECT last_error_code FROM accounts WHERE id = 'legacy-with-mail'")
            .fetch_one(pool)
            .await
            .expect("error code");
    assert_eq!(error_code, None);

    let source_id: String = sqlx::query_scalar(
        "SELECT source_id FROM web_sync_account_configs WHERE account_id = 'legacy-with-mail'",
    )
    .fetch_one(pool)
    .await
    .expect("source id preserved");
    assert_eq!(source_id, "legacy-src-a");

    let shell: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM accounts WHERE id = 'legacy-empty'")
        .fetch_one(pool)
        .await
        .expect("shell count");
    assert_eq!(shell, 0, "empty-identifier shells must be removed");

    let sessions_after: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM web_record_sessions")
        .fetch_one(pool)
        .await
        .expect("count sessions");
    let streams_after: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM conversation_streams")
        .fetch_one(pool)
        .await
        .expect("count streams");
    assert_eq!(
        sessions_after, sessions_before,
        "history must be 100% preserved"
    );
    assert_eq!(
        streams_after, streams_before,
        "streams must be 100% preserved"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn poll_discovery_bumps_account_revision_and_recovers_needs_reauth() {
    let temp = TempHome::new("poll-recovery");
    let bridge = boot(&temp).await;
    let pool = bridge.service.pool();
    let now = "2026-12-01T00:00:00Z".to_string();

    sqlx::query(
        "INSERT INTO accounts (id, domain, provider, auth_type, display_name, \
         account_identifier, avatar_url, status, last_verified_at, expires_at, last_error_code, \
         last_error_message, metadata_json, created_at, updated_at) \
         VALUES ('reauth-acc', 'web', 'google', 'companion_bridge', 'reauth', 'reauth@example.com', \
         NULL, 'needs_reauth', NULL, NULL, 'stale', 'old error', NULL, ?1, ?1)",
    )
    .bind(&now)
    .execute(pool)
    .await
    .expect("insert needs_reauth account");
    sqlx::query(
        "INSERT INTO web_sync_account_configs (account_id, site_id, browser_engine, \
         browser_binary_stored_path, profile_stored_path, source_id, keep_alive_enabled, \
         keep_alive_interval_hours, last_synced_at) \
         VALUES ('reauth-acc', 'gemini-web', NULL, NULL, 'reauth-profile', 'reauth-src', 0, 24, NULL)",
    )
    .execute(pool)
    .await
    .expect("insert config");
    sqlx::query(
        "INSERT INTO conversation_streams (id, adapter_id, name, kind, location, \
         config_json, created_at, updated_at) \
         VALUES ('reauth-src', 'gemini-web', 'reauth', 'directory', 'reauth-dir', NULL, ?1, ?1)",
    )
    .bind(&now)
    .execute(pool)
    .await
    .expect("insert stream");

    let rev_before: i64 = sqlx::query_scalar(
        "SELECT COALESCE(MAX(revision), 0) FROM state_revisions WHERE domain = 'accounts'",
    )
    .fetch_one(pool)
    .await
    .expect("rev before");

    let code = bridge
        .service
        .web_bridge()
        .generate_local_web_bridge_pairing_code();
    let (_, body) = pair(&bridge, CHROME_ORIGIN, &code.code).await;
    let token = token_of(&body);

    let poll = post(
        bridge.port,
        "/v1/ext/poll",
        Some(CHROME_ORIGIN),
        Some(&token),
        json!({
            "poll_mode": "immediate",
            "supported_sites": ["gemini-web"],
            "inflight_task_ids": [],
            "discovered_accounts": [
                {
                    "site_id": "gemini-web",
                    "account_identifier": "reauth@example.com",
                    "display_name": "Reauth Recovered"
                },
                {
                    "site_id": "gemini-web",
                    "account_identifier": "brandnew@example.com",
                    "display_name": "Brand New"
                }
            ]
        }),
    )
    .await;
    assert_eq!(poll.status, 200);

    let rev_after: i64 = sqlx::query_scalar(
        "SELECT COALESCE(MAX(revision), 0) FROM state_revisions WHERE domain = 'accounts'",
    )
    .fetch_one(pool)
    .await
    .expect("rev after");
    assert!(
        rev_after >= rev_before + 2,
        "poll discovery & creation must advance accounts revision: before={rev_before}, after={rev_after}"
    );

    let (status, error_code, verified_at): (String, Option<String>, Option<String>) =
        sqlx::query_as(
            "SELECT status, last_error_code, last_verified_at FROM accounts WHERE id = 'reauth-acc'",
        )
        .fetch_one(pool)
        .await
        .expect("recovered account");
    assert_eq!(status, "active");
    assert_eq!(error_code, None);
    assert!(verified_at.is_some());
}

#[tokio::test(flavor = "multi_thread")]
async fn companion_sync_skips_fast_when_no_companion_is_online() {
    let temp = TempHome::new("offline");
    let bridge = boot(&temp).await;
    assert!(!bridge
        .service
        .web_bridge()
        .has_online_web_companion()
        .await
        .expect("online check"));

    let started = std::time::Instant::now();
    let handle = bridge
        .service
        .web_bridge()
        .start_web_companion_sync_task(Default::default())
        .expect("start task");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        let snapshot = bridge
            .runtime
            .task_runtime()
            .get(handle.task_id())
            .expect("task snapshot");
        if !snapshot.state.is_active() {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "companion_offline must settle within seconds"
        );
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert!(
        started.elapsed() < std::time::Duration::from_secs(10),
        "no online companion must not hang"
    );
    // 零浏览器拉起：本用例从未创建任何浏览器 Profile 目录。
    assert!(!temp.home().join("web-profiles").exists());
}

#[tokio::test(flavor = "multi_thread")]
async fn bootstrap_after_migration_does_not_resurrect_cleaned_empty_web_shells() {
    let temp = TempHome::new("no-zombie-resurrect");
    // 第一次启动：落盘 schema，插入一个空邮箱僵尸账号与绑定数据流+会话，然后按 14 位迁移清理。
    {
        let bridge = boot(&temp).await;
        let pool = bridge.service.pool();
        let now = "2026-12-01T00:00:00Z".to_string();

        sqlx::query(
            "INSERT INTO accounts (id, domain, provider, auth_type, display_name, \
             account_identifier, avatar_url, status, last_verified_at, expires_at, last_error_code, \
             last_error_message, metadata_json, created_at, updated_at) \
             VALUES ('zombie-empty', 'web', 'google', 'cookie_jar', 'zombie', NULL, NULL, \
             'needs_reauth', NULL, NULL, NULL, NULL, NULL, ?1, ?1)",
        )
        .bind(&now)
        .execute(pool)
        .await
        .expect("insert zombie account");
        sqlx::query(
            "INSERT INTO web_sync_account_configs (account_id, site_id, browser_engine, \
             browser_binary_stored_path, profile_stored_path, source_id, keep_alive_enabled, \
             keep_alive_interval_hours, last_synced_at) \
             VALUES ('zombie-empty', 'gemini-web', NULL, NULL, 'zombie-profile', \
             'zombie-stream', 0, 24, NULL)",
        )
        .execute(pool)
        .await
        .expect("insert zombie config");
        sqlx::query(
            "INSERT INTO conversation_streams (id, adapter_id, name, kind, location, \
             config_json, created_at, updated_at) \
             VALUES ('zombie-stream', 'gemini-web', 'zombie', 'directory', 'zombie-dir', NULL, ?1, ?1)",
        )
        .bind(&now)
        .execute(pool)
        .await
        .expect("insert zombie stream");
        asset_service::conversations::test_support::seed_three_tier_session_sqlx(
            pool,
            &asset_service::conversations::test_support::SeedSessionRow {
                kind: asset_service::conversations::ConversationRecordKind::Web,
                id_hint: "zombie-session",
                source_id: "zombie-stream",
                adapter_id: "gemini-web",
                external_id: "ext-zombie",
                title: "kept history",
                started_at: Some(&now),
                updated_at: Some(&now),
                source_fingerprint: Some("fp-zombie"),
                created_at: &now,
                imported_at: &now,
                ..Default::default()
            },
        )
        .await
        .expect("insert zombie session");

        for statement in MIGRATION_SQL.split(";\n") {
            let trimmed = statement.trim();
            if !trimmed.is_empty() {
                sqlx::query(trimmed)
                    .execute(pool)
                    .await
                    .expect("run migration sql");
            }
        }
    }

    // 第二次真实引导：不能把无账号归属的 `zombie-stream` 重新纳管出僵尸 `cookie_jar` 账号。
    let rebooted = AppService::bootstrap_runtime(temp.db_path(), RuntimeRole::Cli)
        .await
        .expect("reboot runtime");
    let pool = rebooted.db().pool();

    let web_accounts: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM accounts WHERE domain = 'web'")
            .fetch_one(pool)
            .await
            .expect("count web accounts");
    assert_eq!(web_accounts, 0, "cleaned empty shell must stay deleted");

    let kept_streams: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM conversation_streams WHERE id = 'zombie-stream'")
            .fetch_one(pool)
            .await
            .expect("count zombie stream");
    let kept_sessions: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM web_record_sessions \
         WHERE source_id = 'zombie-stream' AND external_id = 'ext-zombie'",
    )
    .fetch_one(pool)
    .await
    .expect("count zombie session");
    assert_eq!(kept_streams, 1);
    assert_eq!(kept_sessions, 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn multi_batch_ingest_counts_only_current_batch_and_enforces_plugin_enablement() {
    let temp = TempHome::new("batch-and-gates");
    let bridge = boot(&temp).await;
    let code = bridge
        .service
        .web_bridge()
        .generate_local_web_bridge_pairing_code();
    let (_, body) = pair(&bridge, CHROME_ORIGIN, &code.code).await;
    let token = token_of(&body);

    // 停用 gemini-web 插件后，ingest 不得越权自动建号。
    bridge
        .service
        .conversations()
        .set_conversation_adapter_enabled("gemini-web", false)
        .await
        .expect("disable gemini-web");
    let blocked = post(
        bridge.port,
        "/v1/ext/ingest",
        Some(CHROME_ORIGIN),
        Some(&token),
        json!({
            "site_id": "gemini-web",
            "account": {"account_identifier": "blocked@example.com"},
            "sessions": [session("c_blocked", "hello", "answer")],
        }),
    )
    .await;
    assert_eq!(blocked.status, 409);
    let created: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM accounts WHERE account_identifier = 'blocked@example.com'",
    )
    .fetch_one(bridge.service.pool())
    .await
    .expect("count blocked accounts");
    assert_eq!(created, 0, "disabled plugin must not auto-create accounts");

    // 重新启用插件后，同一账号连续分两批回传各 1 条会话：第二批只报告 1 条（不重复累加第一批）。
    bridge
        .service
        .conversations()
        .set_conversation_adapter_enabled("gemini-web", true)
        .await
        .expect("enable gemini-web");
    let batch1 = post(
        bridge.port,
        "/v1/ext/ingest",
        Some(CHROME_ORIGIN),
        Some(&token),
        json!({
            "site_id": "gemini-web",
            "account": {"account_identifier": "dana@example.com"},
            "sessions": [session("c_dana_1", "hello 1", "answer 1")],
            "cursor": {"max_updated_at": "2026-12-10T00:00:00Z"}
        }),
    )
    .await;
    assert_eq!(batch1.status, 200);
    assert_eq!(batch1.body.unwrap()["data"]["imported_sessions"], json!(1));

    let batch2 = post(
        bridge.port,
        "/v1/ext/ingest",
        Some(CHROME_ORIGIN),
        Some(&token),
        json!({
            "site_id": "gemini-web",
            "account": {"account_identifier": "dana@example.com"},
            "sessions": [session("c_dana_2", "hello 2", "answer 2")],
            "cursor": {"max_updated_at": "2026-12-11T00:00:00Z"}
        }),
    )
    .await;
    assert_eq!(batch2.status, 200);
    let data = batch2.body.unwrap()["data"].clone();
    assert_eq!(data["imported_sessions"], json!(1));
    assert_eq!(data["changed_sessions"], json!(1));

    // poll 按 supported_sites 与启用态过滤 cursors / enabled_sites。
    let filtered_poll = post(
        bridge.port,
        "/v1/ext/poll",
        Some(CHROME_ORIGIN),
        Some(&token),
        json!({
            "poll_mode": "immediate",
            "supported_sites": ["chatgpt-web"],
            "inflight_task_ids": []
        }),
    )
    .await;
    assert_eq!(filtered_poll.status, 200);
    let sync_config = filtered_poll.body.unwrap()["data"]["sync_config"].clone();
    assert_eq!(sync_config["enabled_sites"], json!([]));
    assert_eq!(sync_config["cursors"], json!([]));

    // 空 supported_sites: [] 也必须严格返回空列表，不能回落成“全站点不过滤”。
    let empty_sites_poll = post(
        bridge.port,
        "/v1/ext/poll",
        Some(CHROME_ORIGIN),
        Some(&token),
        json!({
            "poll_mode": "immediate",
            "supported_sites": [],
            "inflight_task_ids": []
        }),
    )
    .await;
    assert_eq!(empty_sites_poll.status, 200);
    let empty_config = empty_sites_poll.body.unwrap()["data"]["sync_config"].clone();
    assert_eq!(empty_config["enabled_sites"], json!([]));
    assert_eq!(empty_config["cursors"], json!([]));

    // 任务结算端点校验 status 枚举。
    let bad_settlement = post(
        bridge.port,
        "/v1/ext/tasks/companion-test/result",
        Some(CHROME_ORIGIN),
        Some(&token),
        json!({"status": "bogus", "site_reports": []}),
    )
    .await;
    assert_eq!(bad_settlement.status, 400);
}

#[tokio::test(flavor = "multi_thread")]
async fn long_poll_returns_a_concurrently_dispatched_task_in_seconds() {
    // 契约守卫（不是竞态守卫）：桌面端「立即同步」派发的任务必须秒级唤醒正在挂起的
    // `wait` 长轮询，而不是等满 25 秒超时。
    //
    // 说明：`Notify` 的丢唤醒窗口只有纳秒级（`notified()` 创建到首次 poll 之间），从
    // 外部 HTTP 客户端压不到——回退 `enable()` 本用例依然全绿。它守的是端到端契约：
    // 「任务派发 → 长轮询被唤醒 → 返回 200 且带上 task_id」这条链路不能断。
    let temp = TempHome::new("long-poll-wakeup");
    let bridge = boot(&temp).await;
    let code = bridge
        .service
        .web_bridge()
        .generate_local_web_bridge_pairing_code()
        .code;
    let (status, body) = pair(&bridge, CHROME_ORIGIN, &code).await;
    assert_eq!(status, 200);
    let token = token_of(&body);
    let port = bridge.port;
    let state = bridge.runtime.web_bridge_state();

    let mut jitter = 0x9E37_79B9_u32;
    for round in 0..12 {
        let token = token.clone();
        let poll = tokio::spawn(async move {
            post(
                port,
                "/v1/ext/poll",
                Some(CHROME_ORIGIN),
                Some(&token),
                json!({
                    "poll_mode": "wait",
                    "supported_sites": ["gemini-web"],
                    "inflight_task_ids": []
                }),
            )
            .await
        });

        // 抖动 0~3ms：让入队时刻随机落在长轮询启动前后两侧。
        jitter = jitter.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let micros = u64::from(jitter % 3000);
        tokio::time::sleep(std::time::Duration::from_micros(micros)).await;

        state.enqueue_task(asset_service::web_bridge::CompanionSyncTask {
            task_id: format!("companion-wakeup-{round}"),
            site_ids: vec!["gemini-web".to_string()],
            account_identifiers: None,
            mode: "incremental".to_string(),
        });

        let response = tokio::time::timeout(std::time::Duration::from_secs(8), poll)
            .await
            .unwrap_or_else(|_| {
                panic!("round {round}: dispatched task must reach the poll in seconds, not 25s")
            })
            .expect("poll join");
        assert_eq!(response.status, 200, "round {round}");
        assert_eq!(
            response.body.expect("poll body")["data"]["task"]["task_id"],
            json!(format!("companion-wakeup-{round}")),
            "round {round}"
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn set_local_web_bridge_port_persists_setting_and_rebinds_listener() {
    let temp = TempHome::new("port-rebind");
    let bridge = boot(&temp).await;

    let probe = std::net::TcpListener::bind("127.0.0.1:0").expect("reserve next port");
    let next_port = probe.local_addr().expect("addr").port();
    drop(probe);

    let updated = bridge
        .service
        .web_bridge()
        .set_local_web_bridge_port(next_port)
        .await
        .expect("rebind port");
    assert!(updated.running);
    assert_eq!(updated.port, next_port);
    assert!(updated.diagnostic.is_none());

    let hello = post(
        next_port,
        "/v1/hello",
        None,
        None,
        json!({"client": "web-companion", "extension_version": "0.1.0", "protocol_version": 1}),
    )
    .await;
    assert_eq!(hello.status, 200);

    let err = bridge
        .service
        .web_bridge()
        .set_local_web_bridge_port(80)
        .await
        .expect_err("privileged port must be rejected");
    assert!(err.to_string().contains("1024"));
}

#[tokio::test(flavor = "multi_thread")]
async fn cross_end_built_companion_extension_syncs_multi_account_gemini_to_fts() {
    let background_js = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../extensions/web-companion/dist/background.js");
    assert!(
        background_js.exists(),
        "built companion extension missing at {} — run `pnpm web-companion:build` first",
        background_js.display()
    );

    let temp = TempHome::new("cross-end-companion");
    let bridge = boot(&temp).await;
    let pairing = bridge
        .service
        .web_bridge()
        .generate_local_web_bridge_pairing_code();

    let harness_path = temp.root.join("companion-cross-end.mjs");
    let harness_source = r##"
import { pathToFileURL } from "node:url";
import readline from "node:readline";

const port = Number(process.env.BRIDGE_PORT);
const code = process.env.PAIR_CODE;
const backgroundPath = process.env.BACKGROUND_JS;
const extOrigin = "chrome-extension://abcdefghijklmnopabcdefghijklmnop";

const listeners = [];
const alarmListeners = [];
const storage = new Map();

globalThis.chrome = {
  alarms: {
    create() {},
    async clear() { return true; },
    onAlarm: { addListener(fn) { alarmListeners.push(fn); } },
  },
  storage: {
    local: {
      async get(keys) {
        if (keys === null || keys === undefined) return Object.fromEntries(storage.entries());
        const list = Array.isArray(keys) ? keys : [keys];
        const out = {};
        for (const k of list) if (storage.has(k)) out[k] = storage.get(k);
        return out;
      },
      async set(items) {
        for (const [k, v] of Object.entries(items)) storage.set(k, v);
      },
      async remove(keys) {
        const list = Array.isArray(keys) ? keys : [keys];
        for (const k of list) storage.delete(k);
      },
    },
  },
  runtime: {
    getManifest() { return { version: "0.1.0" }; },
    async sendMessage() { return undefined; },
    onMessage: { addListener(fn) { listeners.push(fn); } },
  },
  tabs: {
    async query() { return []; },
  },
};

function htmlForSlot(slot, email) {
  const wiz = {
    SNlM0e: `tok-${slot}`,
    FdrFJe: `sid-${slot}`,
    cfb2h: `bl-${slot}`,
    eptZe: "/_/BardChatUi",
    TuX5cc: "zh-CN",
    oPEP7c: email,
  };
  return `<html><head><script>window.WIZ_global_data = ${JSON.stringify(wiz)};</script></head>`
    + `<body><div aria-label="Google Account: User ${slot} (${email})"></div></body></html>`;
}

function frame(rpcid, inner) {
  const body = JSON.stringify([["wrb.fr", rpcid, JSON.stringify(inner), null, null, null, "generic"]]);
  return `)]}'\n${body.length}\n${body}\n`;
}

function listFrame(items) {
  return frame("MaZiqc", [
    null,
    null,
    items.map(([cid, title, sec]) => [cid, title, null, null, null, [sec, 0]]),
  ]);
}

function detailFrame(cid, rid, user, answer, thoughts) {
  const candidate = new Array(38).fill(null);
  candidate[0] = [null, null, null];
  candidate[1] = [answer];
  candidate[37] = [[thoughts]];
  const turn = [[cid, rid], null, [[user]], [[candidate]]];
  return frame("hNvQHb", [[turn]]);
}

const SLOTS = {
  0: {
    email: "alice@gmail.com",
    cid: "c_alice_cross",
    sec: 1700000100,
    user: "Alice prompt crossend",
    thoughts: "Alice reasoning crossendreasoningkw",
    answer: "Alice answer crossendalicekw",
  },
  1: {
    email: "bob@company.com",
    cid: "c_bob_cross",
    sec: 1700000200,
    user: "Bob prompt crossend",
    thoughts: "Bob reasoning crossendbobthoughts",
    answer: "Bob answer crossendbobkw",
  },
};

let pollAnnounced = false;
const realFetch = globalThis.fetch;
globalThis.fetch = async (url, init = {}) => {
  const parsed = new URL(String(url));
  if (parsed.origin === `http://127.0.0.1:${port}`) {
    if (parsed.pathname === "/v1/ext/poll" && !pollAnnounced) {
      let bodyPollMode = "";
      try {
        bodyPollMode = JSON.parse(String(init.body ?? "{}")).poll_mode ?? "";
      } catch {}
      if (bodyPollMode === "wait") {
        pollAnnounced = true;
        setTimeout(() => process.stdout.write("POLL_READY\n"), 20);
      }
    }
    const headers = new Headers(init.headers ?? {});
    headers.set("Origin", extOrigin);
    return realFetch(url, { ...init, headers });
  }
  if (parsed.hostname === "gemini.google.com") {
    const match = parsed.pathname.match(/^\/u\/(\d+)\/app$/);
    if (match) {
      const slot = Number(match[1]);
      const data = SLOTS[slot];
      if (!data) return new Response("", { status: 404 });
      return new Response(htmlForSlot(slot, data.email), { status: 200 });
    }
    const batchMatch = parsed.pathname.match(/^\/u\/(\d+)\/_\/BardChatUi\/data\/batchexecute$/);
    if (batchMatch) {
      const slot = Number(batchMatch[1]);
      const data = SLOTS[slot];
      if (!data) return new Response("", { status: 404 });
      const rpcid = parsed.searchParams.get("rpcids");
      const freq = new URLSearchParams(String(init.body ?? "")).get("f.req") ?? "[]";
      const innerPayload = JSON.parse(JSON.parse(freq)[0][0][1]);
      if (rpcid === "MaZiqc") {
        const flag = innerPayload[2][0];
        const items = flag === 0 ? [[data.cid, `Title ${data.email}`, data.sec]] : [];
        return new Response(listFrame(items), { status: 200 });
      }
      if (rpcid === "hNvQHb") {
        return new Response(
          detailFrame(data.cid, `r_${data.cid}`, data.user, data.answer, data.thoughts),
          { status: 200 },
        );
      }
    }
  }
  return new Response("", { status: 404 });
};

function sendMessage(msg) {
  return new Promise((resolve, reject) => {
    if (listeners.length === 0) return reject(new Error("no onMessage listener"));
    listeners[0](msg, {}, resolve);
  });
}

await import(pathToFileURL(backgroundPath).href);
await new Promise((r) => setTimeout(r, 40));

const saved = await sendMessage({ type: "save-settings", settings: { port, intervalMinutes: 5 } });
if (!saved?.ok) {
  console.error("save-settings failed", saved);
  process.exit(1);
}
const paired = await sendMessage({ type: "pair", code });
if (!paired?.ok || !paired?.snapshot?.paired) {
  console.error("pair failed", paired);
  process.exit(1);
}
process.stdout.write("PAIRED\n");

const rl = readline.createInterface({ input: process.stdin });
for await (const line of rl) {
  if (line.trim() === "STOP") break;
}
process.exit(0);
"##;
    fs::write(&harness_path, harness_source).expect("write node harness");

    use std::io::{BufRead, BufReader, Write};
    use std::process::{Command, Stdio};

    let mut child = Command::new("node")
        .arg(&harness_path)
        .env("BRIDGE_PORT", bridge.port.to_string())
        .env("PAIR_CODE", &pairing.code)
        .env("BACKGROUND_JS", &background_js)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn node companion harness");

    let mut stdin = child.stdin.take().expect("child stdin");
    let stdout = child.stdout.take().expect("child stdout");
    let stderr = child.stderr.take().expect("child stderr");

    let ready_res = tokio::task::spawn_blocking(move || -> Result<(), String> {
        let mut reader = BufReader::new(stdout);
        let mut saw_paired = false;
        let mut saw_poll = false;
        let mut line = String::new();
        while reader.read_line(&mut line).map_err(|e| e.to_string())? > 0 {
            let trimmed = line.trim();
            if trimmed == "PAIRED" {
                saw_paired = true;
            } else if trimmed == "POLL_READY" {
                saw_poll = true;
            }
            if saw_paired && saw_poll {
                return Ok(());
            }
            line.clear();
        }
        let mut err = String::new();
        let _ = std::io::Read::read_to_string(&mut BufReader::new(stderr), &mut err);
        Err(format!(
            "companion exited before POLL_READY (paired={saw_paired}): {err}"
        ))
    });

    tokio::time::timeout(std::time::Duration::from_secs(10), ready_res)
        .await
        .expect("companion startup timeout")
        .expect("join ready")
        .expect("companion paired & entered long-poll");

    let handle = bridge
        .service
        .web_bridge()
        .start_web_companion_sync_task(Default::default())
        .expect("start companion sync task");

    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(12);
    loop {
        let snap = bridge
            .runtime
            .task_runtime()
            .get(handle.task_id())
            .expect("task snapshot");
        if !snap.state.is_active() {
            assert!(
                format!("{:?}", snap.state)
                    .to_lowercase()
                    .contains("succeeded"),
                "cross-end task must succeed cleanly, got: {:?}",
                snap
            );
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "cross-end companion sync timed out"
        );
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }

    let _ = writeln!(stdin, "STOP");
    let _ = stdin.flush();
    let status = child.wait().expect("wait node harness");
    assert!(status.success(), "node companion exited with {status}");

    // 两个 `/u/0` 与 `/u/1` 账号均被发现、绑定到各自流、落库卡片与全文索引。
    let account_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM accounts WHERE domain = 'web' AND auth_type = 'companion_bridge'",
    )
    .fetch_one(bridge.service.pool())
    .await
    .expect("count accounts");
    assert_eq!(
        account_count, 2,
        "must create both alice & bob companion accounts"
    );

    let doc_rows = sqlx::query("SELECT codec, doc_blob FROM web_record_turn_docs")
        .fetch_all(bridge.service.pool())
        .await
        .expect("count process doc rows");
    let process_parts: usize = doc_rows
        .iter()
        .map(|row| {
            asset_service::conversations::decode_turn_doc_row(row)
                .expect("decode web turn doc")
                .parts
                .iter()
                .filter(|p| p.kind == "process")
                .count()
        })
        .sum();
    assert!(
        process_parts >= 2,
        "built gemini-web driver reasoning must project as process parts, got {process_parts}"
    );

    for query in [
        "crossendalicekw",
        "crossendbobkw",
        "crossendreasoningkw",
        "crossendbobthoughts",
    ] {
        let hits = bridge
            .service
            .conversations()
            .search_conversation_records(ConversationSearchParams {
                record_kind: Some("web".to_string()),
                adapter_id: None,
                source_id: None,
                project_path: None,
                query: query.to_string(),
                content_types: Vec::new(),
                card_kinds: Vec::new(),
                semantic_roles: Vec::new(),
                include_prompts: None,
                include_cards: None,
                include_answers: None,
                since: None,
                until: None,
                timeline: false,
                limit: None,
                offset: None,
                search_options: None,
            })
            .await
            .expect("fts search");
        assert!(hits.total_count > 0, "expected FTS hit for `{query}`");
    }

    let cursors: Vec<String> = sqlx::query_scalar(
        "SELECT config_json FROM conversation_streams WHERE config_json LIKE '%web_sync_cursor%'",
    )
    .fetch_all(bridge.service.pool())
    .await
    .expect("fetch cursor rows");
    assert_eq!(
        cursors.len(),
        2,
        "both slots must persist watermark cursors"
    );
}

const MIGRATION_SQL: &str =
    include_str!("../../../asset_core/migrations/20261210000001_local_web_bridge.sql");

use super::super::params::{AccountListParams, WebAccountsSyncParams};
use super::super::test_support::{
    fixture_root, locked_fake_host_with_exec, open_service_with_fake_browser, seed_v2_site_adapter,
};
use super::*;
use crate::backend::domain::{AccountDomain, AccountStatus, WebBrowserEngine};
use crate::backend::infrastructure::browser_host::test_support::{
    installation, locked_executable, FakeBrowserHost, TestDir,
};
use crate::backend::infrastructure::browser_host::BrowserEngine;
use crate::backend::infrastructure::path_utils::expand_path;
use crate::backend::infrastructure::system_browser::{
    BrowserCookie, BrowserCookieSnapshot, BrowserEngine as SysEngine, BrowserProfile,
    BrowserProfileTarget, BrowserReadError, CookieJar, CookieSameSite, SystemBrowserReader,
};
use crate::backend::infrastructure::tasks::{TaskKind, TaskOutcome, TaskState};
use chrono::{TimeZone, Utc};
use std::collections::HashMap;
use std::fs;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

type CookieFixtureMap = HashMap<(SysEngine, String, String), Result<CookieJar, BrowserReadError>>;

struct FakeSystemBrowserReader {
    profiles: Vec<BrowserProfile>,
    cookies_by_key: Mutex<CookieFixtureMap>,
    list_calls: AtomicUsize,
    read_calls: AtomicUsize,
    recorded_domains: Mutex<Vec<(String, Vec<String>)>>,
    panic_on_read: bool,
}

impl FakeSystemBrowserReader {
    fn new(profiles: Vec<BrowserProfile>) -> Self {
        Self {
            profiles,
            cookies_by_key: Mutex::new(HashMap::new()),
            list_calls: AtomicUsize::new(0),
            read_calls: AtomicUsize::new(0),
            recorded_domains: Mutex::new(Vec::new()),
            panic_on_read: false,
        }
    }

    fn with_panic_on_read(mut self) -> Self {
        self.panic_on_read = true;
        self
    }

    fn set_cookies(
        &self,
        engine: SysEngine,
        profile_id: &str,
        domain: &str,
        res: Result<CookieJar, BrowserReadError>,
    ) {
        self.cookies_by_key
            .lock()
            .unwrap()
            .insert((engine, profile_id.to_string(), domain.to_string()), res);
    }

    fn read_calls(&self) -> usize {
        self.read_calls.load(Ordering::SeqCst)
    }

    fn recorded_domains(&self) -> Vec<(String, Vec<String>)> {
        self.recorded_domains.lock().unwrap().clone()
    }
}

impl SystemBrowserReader for FakeSystemBrowserReader {
    fn list_profiles(&self) -> Result<Vec<BrowserProfile>, BrowserReadError> {
        self.list_calls.fetch_add(1, Ordering::SeqCst);
        Ok(self.profiles.clone())
    }

    fn read_profile_cookies(
        &self,
        target: &BrowserProfileTarget,
        domains: &[String],
    ) -> Result<BrowserCookieSnapshot, BrowserReadError> {
        if self.panic_on_read {
            panic!("read_profile_cookies must not be called here");
        }
        self.read_calls.fetch_add(1, Ordering::SeqCst);
        self.recorded_domains
            .lock()
            .unwrap()
            .push((target.to_string(), domains.to_vec()));

        let guard = self.cookies_by_key.lock().unwrap();
        for domain in domains {
            let key = (
                target.engine(),
                target.profile_id().to_string(),
                domain.clone(),
            );
            if let Some(entry) = guard.get(&key) {
                return match entry {
                    Ok(jar) => Ok(BrowserCookieSnapshot::new(
                        target.engine(),
                        target.profile_id(),
                        jar.clone(),
                        0,
                    )),
                    Err(err) => Err(err.clone()),
                };
            }
        }
        Err(BrowserReadError::NoMatchingCookies {
            domain_count: domains.len(),
        })
    }
}

fn sample_profiles() -> Vec<BrowserProfile> {
    vec![
        BrowserProfile {
            engine: SysEngine::Chrome,
            profile_id: "Default".to_string(),
            profile_name: "Personal".to_string(),
            account_email: Some("personal@gmail.com".to_string()),
            avatar_hint: Some("avatar-1".to_string()),
            is_default_browser: true,
            is_last_used: false,
        },
        BrowserProfile {
            engine: SysEngine::Edge,
            profile_id: "Profile 2".to_string(),
            profile_name: "Work Edge".to_string(),
            account_email: Some("work@contoso.com".to_string()),
            avatar_hint: Some("avatar-edge".to_string()),
            is_default_browser: false,
            is_last_used: true,
        },
    ]
}

fn sample_cookie(name: &str, value: &str, domain: &str) -> BrowserCookie {
    BrowserCookie::new(name, value, domain, "/")
        .expect("cookie")
        .with_security(true, true, CookieSameSite::Strict)
        .with_expiry(Some(Utc.with_ymd_and_hms(2028, 1, 1, 0, 0, 0).unwrap()))
}

fn whoami_and_sync_plugin_js(email: &str, name: &str, expected_secret: &str) -> String {
    format!(
        r#"
const sdk = require(process.env.ASSETIWEAVE_WEB_PLUGIN_SDK);
sdk.runPlugin(async (input) => {{
  const cookies = (input.credentials && input.credentials.cookies) || [];
  const token = cookies.find((c) => c.name === "sid");
  if (!token || token.value !== "{expected_secret}") {{
    return {{
      status: "error",
      error_code: "session_expired",
      error_message: "401 Cookie: sid=" + (token ? token.value : "missing") + " Authorization: Bearer jwt-secret-999"
    }};
  }}
  if (input.action === "whoami") {{
    sdk.emitIdentity({{
      account_identifier: "{email}",
      display_name: "{name}",
      avatar_url: "https://example.com/avatar.png",
      expires_at: "2028-01-01T00:00:00Z"
    }});
    return {{ status: "ok" }};
  }}
  if (input.action === "sync") {{
    return {{ status: "ok", sessions: [], cursor: {{ v: 1 }} }};
  }}
  return {{ status: "error", error_code: "unexpected_action" }};
}});
"#
    )
}

#[tokio::test(flavor = "multi_thread")]
async fn list_system_browser_profiles_returns_chrome_and_edge_metadata_without_reading_cookies() {
    let root = fixture_root("import-list-profiles");
    let host = FakeBrowserHost::new(vec![installation(BrowserEngine::Chrome)]);
    let reader = Arc::new(FakeSystemBrowserReader::new(sample_profiles()).with_panic_on_read());
    let service = open_service_with_fake_browser(&root, host, None)
        .await
        .with_system_browser_reader_for_test(reader.clone());

    let profiles = service
        .list_system_browser_profiles()
        .expect("list profiles must succeed without reading cookies");

    assert_eq!(profiles.len(), 2);
    assert_eq!(profiles[0].browser_engine, WebBrowserEngine::Chrome);
    assert_eq!(profiles[0].profile_id, "Default");
    assert!(profiles[0].is_default_browser);
    assert_eq!(profiles[1].browser_engine, WebBrowserEngine::Edge);
    assert_eq!(profiles[1].profile_id, "Profile 2");
    assert_eq!(profiles[1].profile_name, "Work Edge");
    assert_eq!(
        profiles[1].account_email.as_deref(),
        Some("work@contoso.com")
    );
    assert!(!profiles[1].is_default_browser);
    assert!(profiles[1].is_last_used);
    assert_eq!(reader.read_calls(), 0);

    drop(service);
    let _ = fs::remove_dir_all(&root);
}

#[tokio::test(flavor = "multi_thread")]
async fn browser_profile_import_from_non_default_edge_profile_creates_isolated_account_and_syncs_independently(
) {
    let root = fixture_root("import-edge-single");
    let dir = TestDir::new("import-edge-single");
    let (_c_lock, chrome_exe) = locked_executable(&dir, BrowserEngine::Chrome);
    let (_e_lock, edge_exe) = locked_executable(&dir, BrowserEngine::Edge);
    let mut chrome_inst = installation(BrowserEngine::Chrome);
    chrome_inst.executable = chrome_exe;
    let mut edge_inst = installation(BrowserEngine::Edge);
    edge_inst.executable = edge_exe.clone();
    let host = FakeBrowserHost::new(vec![chrome_inst, edge_inst])
        .with_default_engine(BrowserEngine::Chrome);

    let reader = Arc::new(FakeSystemBrowserReader::new(sample_profiles()));
    reader.set_cookies(
        SysEngine::Edge,
        "Profile 2",
        "chatgpt-web.example.com",
        Ok(CookieJar::new(vec![sample_cookie(
            "sid",
            "edge-secret-token-123",
            "chatgpt-web.example.com",
        )])),
    );

    let service = open_service_with_fake_browser(&root, host.clone(), None)
        .await
        .with_system_browser_reader_for_test(reader.clone());

    let plugin_js =
        whoami_and_sync_plugin_js("alice@openai.com", "Alice Edge", "edge-secret-token-123");
    seed_v2_site_adapter(
        &service,
        &root,
        "chatgpt-web",
        &["http", "headless"],
        &plugin_js,
    )
    .await;

    let result = service
        .import_web_account_from_browser_profile(WebAccountBrowserImportParams {
            browser_engine: WebBrowserEngine::Edge,
            profile_id: "Profile 2".to_string(),
            site_ids: vec!["chatgpt-web".to_string()],
            site_id: None,
            keep_alive_enabled: true,
        })
        .await
        .expect("import from Edge Profile 2 succeeds");

    assert_eq!(result.browser_engine, WebBrowserEngine::Edge);
    assert_eq!(result.profile_id, "Profile 2");
    assert_eq!(result.created_count, 1);
    assert_eq!(result.merged_count, 0);
    assert_eq!(result.failed_count, 0);
    assert_eq!(
        reader.recorded_domains(),
        vec![(
            "edge:Profile 2".to_string(),
            vec!["chatgpt-web.example.com".to_string()]
        )]
    );

    let item = &result.items[0];
    assert_eq!(item.status, WebAccountImportItemStatus::Created);
    let view = item.account.as_ref().expect("account view");
    assert_eq!(view.account.domain, AccountDomain::Web);
    assert_eq!(view.account.status, AccountStatus::Active);
    assert_eq!(
        view.account.account_identifier.as_deref(),
        Some("alice@openai.com")
    );
    assert_eq!(view.account.display_name, "Alice Edge");
    let web_sync = view.web_sync.as_ref().expect("web_sync");
    assert_eq!(web_sync.browser_engine, Some(WebBrowserEngine::Edge));
    assert_eq!(
        expand_path(web_sync.browser_binary_stored_path.as_deref().unwrap()).unwrap(),
        edge_exe
    );
    assert!(web_sync.keep_alive_enabled);
    assert!(expand_path(&web_sync.profile_stored_path).unwrap().is_dir());

    let stored_creds = service
        .account_credential_store()
        .read(&view.account.id)
        .unwrap()
        .expect("0600 credentials stored");
    let jar = stored_creds.cookie_jar.expect("cookie jar");
    assert_eq!(jar.cookies.len(), 1);
    assert_eq!(jar.cookies[0].value, "edge-secret-token-123");
    assert_eq!(jar.cookies[0].same_site.as_deref(), Some("Strict"));
    assert!(jar.cookies[0].http_only);
    assert!(jar.cookies[0].secure);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let path = service
            .account_credential_store()
            .path_for(&view.account.id)
            .unwrap();
        let mode = fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
    }

    // 导入后彻底脱离原浏览器：把 SystemBrowserReader 换成 panic 实现仍可独立同步与校验。
    let decoupled = service
        .clone()
        .with_system_browser_reader_for_test(Arc::new(
            FakeSystemBrowserReader::new(vec![]).with_panic_on_read(),
        ));
    let sync_report = decoupled
        .sync_web_accounts_with_context(
            WebAccountsSyncParams {
                account_ids: vec![view.account.id.clone()],
                site_id: None,
                mode: crate::backend::application::ConversationSyncMode::Incremental,
                allow_interactive: Some(false),
            },
            super::super::WebSyncTrigger::BackgroundSilent,
            None,
        )
        .await
        .expect("decoupled sync succeeds without touching host browser");
    assert_eq!(sync_report.succeeded_count, 1);

    drop(decoupled);
    drop(service);
    let _ = fs::remove_dir_all(&root);
}

#[tokio::test(flavor = "multi_thread")]
async fn reimporting_same_site_and_identifier_dedups_refreshes_creds_and_restores_active() {
    let root = fixture_root("import-dedup");
    let dir = TestDir::new("import-dedup");
    let (host, _) = locked_fake_host_with_exec(&dir, BrowserEngine::Chrome);
    let reader = Arc::new(FakeSystemBrowserReader::new(sample_profiles()));
    reader.set_cookies(
        SysEngine::Chrome,
        "Default",
        "chatgpt-web.example.com",
        Ok(CookieJar::new(vec![sample_cookie(
            "sid",
            "token-v1-secret",
            "chatgpt-web.example.com",
        )])),
    );
    let service = open_service_with_fake_browser(&root, host, None)
        .await
        .with_system_browser_reader_for_test(reader.clone());

    let plugin_js = r#"
const sdk = require(process.env.ASSETIWEAVE_WEB_PLUGIN_SDK);
sdk.runPlugin(async (input) => {
  const sid = ((input.credentials && input.credentials.cookies) || []).find((c) => c.name === "sid");
  if (!sid || !sid.value.startsWith("token-")) {
    return { status: "error", error_code: "session_expired", error_message: "bad token" };
  }
  sdk.emitIdentity({
    account_identifier: "alice@openai.com",
    display_name: sid.value === "token-v1-secret" ? "Alice V1" : "Alice V2"
  });
  return { status: "ok" };
});
"#;
    seed_v2_site_adapter(&service, &root, "chatgpt-web", &["http"], plugin_js).await;

    let first = service
        .import_web_account_from_browser_profile(WebAccountBrowserImportParams {
            browser_engine: WebBrowserEngine::Chrome,
            profile_id: "Default".to_string(),
            site_ids: vec!["chatgpt-web".to_string()],
            site_id: None,
            keep_alive_enabled: false,
        })
        .await
        .expect("first import");
    assert_eq!(first.created_count, 1);
    let account_id = first.items[0].account.as_ref().unwrap().account.id.clone();
    let source_id = first.items[0]
        .account
        .as_ref()
        .unwrap()
        .web_sync
        .as_ref()
        .unwrap()
        .source_id
        .clone();

    service
        .mark_account_needs_reauth(&account_id, "session_expired", Some("expired"))
        .await
        .expect("mark needs_reauth");

    // 换新 Cookie 再次从浏览器 Profile 导入：应命中同一账号并恢复 Active。
    reader.set_cookies(
        SysEngine::Chrome,
        "Default",
        "chatgpt-web.example.com",
        Ok(CookieJar::new(vec![sample_cookie(
            "sid",
            "token-v2-secret",
            "chatgpt-web.example.com",
        )])),
    );
    let second = service
        .import_web_account_from_browser_profile(WebAccountBrowserImportParams {
            browser_engine: WebBrowserEngine::Chrome,
            profile_id: "Default".to_string(),
            site_ids: vec!["chatgpt-web".to_string()],
            site_id: None,
            keep_alive_enabled: false,
        })
        .await
        .expect("second import merges");
    assert_eq!(second.created_count, 0);
    assert_eq!(second.merged_count, 1);
    let merged_view = second.items[0].account.as_ref().unwrap();
    assert_eq!(merged_view.account.id, account_id);
    assert_eq!(merged_view.account.status, AccountStatus::Active);
    assert_eq!(merged_view.account.display_name, "Alice V2");
    assert_eq!(merged_view.account.last_error_code, None);
    assert_eq!(merged_view.web_sync.as_ref().unwrap().source_id, source_id);

    let all_accounts = service
        .list_accounts(AccountListParams::default())
        .await
        .unwrap();
    assert_eq!(all_accounts.len(), 1);
    let source_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM conversation_sources WHERE adapter_id = 'chatgpt-web'",
    )
    .fetch_one(service.pool())
    .await
    .unwrap();
    assert_eq!(source_count, 1);
    let stored = service
        .account_credential_store()
        .read(&account_id)
        .unwrap()
        .unwrap();
    assert_eq!(
        stored.cookie_jar.unwrap().cookies[0].value,
        "token-v2-secret"
    );

    drop(service);
    let _ = fs::remove_dir_all(&root);
}

#[tokio::test(flavor = "multi_thread")]
async fn multi_site_browser_import_runs_in_pipeline_with_partial_success_isolation() {
    let root = fixture_root("import-multi-partial");
    let dir = TestDir::new("import-multi-partial");
    let (host, _) = locked_fake_host_with_exec(&dir, BrowserEngine::Chrome);
    let reader = Arc::new(FakeSystemBrowserReader::new(sample_profiles()));
    reader.set_cookies(
        SysEngine::Chrome,
        "Default",
        "chatgpt-web.example.com",
        Ok(CookieJar::new(vec![sample_cookie(
            "sid",
            "chatgpt-valid-token",
            "chatgpt-web.example.com",
        )])),
    );
    // gemini-web 故意不放 Cookie -> 触发 NoMatchingCookies ("no_site_cookies_found")
    reader.set_cookies(
        SysEngine::Chrome,
        "Default",
        "qwen-web.example.com",
        Ok(CookieJar::new(vec![sample_cookie(
            "sid",
            "qwen-expired-token",
            "qwen-web.example.com",
        )])),
    );

    let service = open_service_with_fake_browser(&root, host, None)
        .await
        .with_system_browser_reader_for_test(reader);

    let ok_plugin =
        whoami_and_sync_plugin_js("ok@openai.com", "ChatGPT User", "chatgpt-valid-token");
    let qwen_plugin =
        whoami_and_sync_plugin_js("qwen@example.com", "Qwen User", "different-valid-token");
    seed_v2_site_adapter(&service, &root, "chatgpt-web", &["http"], &ok_plugin).await;
    seed_v2_site_adapter(&service, &root, "gemini-web", &["http"], &ok_plugin).await;
    seed_v2_site_adapter(&service, &root, "qwen-web", &["http"], &qwen_plugin).await;

    let result = service
        .import_web_account_from_browser_profile(WebAccountBrowserImportParams {
            browser_engine: WebBrowserEngine::Chrome,
            profile_id: "Default".to_string(),
            site_ids: vec![
                "chatgpt-web".to_string(),
                "gemini-web".to_string(),
                "qwen-web".to_string(),
            ],
            site_id: None,
            keep_alive_enabled: false,
        })
        .await
        .expect("batch import returns partial success result");

    assert_eq!(result.created_count, 1);
    assert_eq!(result.merged_count, 0);
    assert_eq!(result.failed_count, 2);
    let task_id = result.task_id.as_deref().expect("pipeline task_id set");
    let snapshot = service
        .runtime
        .task_runtime()
        .get(task_id)
        .expect("task snapshot recorded");
    assert_eq!(snapshot.kind, TaskKind::WebAccountImport);
    assert_eq!(snapshot.state, TaskState::Succeeded);
    assert_eq!(snapshot.outcome, Some(TaskOutcome::PartialSuccess));

    assert_eq!(result.items[0].site_id, "chatgpt-web");
    assert_eq!(result.items[0].status, WebAccountImportItemStatus::Created);
    assert_eq!(result.items[1].site_id, "gemini-web");
    assert_eq!(result.items[1].status, WebAccountImportItemStatus::Failed);
    assert_eq!(
        result.items[1].error_code.as_deref(),
        Some("no_site_cookies_found")
    );
    assert_eq!(result.items[2].site_id, "qwen-web");
    assert_eq!(result.items[2].status, WebAccountImportItemStatus::Failed);
    assert_eq!(
        result.items[2].error_code.as_deref(),
        Some("session_expired")
    );
    // 确保失败站点里的 Cookie / Bearer 绝不泄漏到错误信息与任务快照里
    let qwen_err = result.items[2].error_message.as_deref().unwrap_or("");
    assert!(!qwen_err.contains("qwen-expired-token"));
    assert!(!qwen_err.contains("jwt-secret-999"));
    let snap_json = serde_json::to_string(&snapshot).unwrap();
    assert!(!snap_json.contains("qwen-expired-token"));
    assert!(!snap_json.contains("chatgpt-valid-token"));

    let accounts = service
        .list_accounts(AccountListParams::default())
        .await
        .unwrap();
    assert_eq!(accounts.len(), 1);
    assert_eq!(
        accounts[0].web_sync.as_ref().unwrap().site_id,
        "chatgpt-web"
    );

    drop(service);
    let _ = fs::remove_dir_all(&root);
}

#[tokio::test(flavor = "multi_thread")]
async fn browser_import_permission_denied_fails_with_structured_code_and_zero_db_writes() {
    let root = fixture_root("import-denied");
    let dir = TestDir::new("import-denied");
    let (host, _) = locked_fake_host_with_exec(&dir, BrowserEngine::Chrome);
    let reader = Arc::new(FakeSystemBrowserReader::new(sample_profiles()));
    reader.set_cookies(
        SysEngine::Chrome,
        "Default",
        "chatgpt-web.example.com",
        Err(BrowserReadError::PermissionDenied),
    );
    let service = open_service_with_fake_browser(&root, host, None)
        .await
        .with_system_browser_reader_for_test(reader);
    let plugin = whoami_and_sync_plugin_js("a@b.com", "A", "x");
    seed_v2_site_adapter(&service, &root, "chatgpt-web", &["http"], &plugin).await;

    let err = service
        .import_web_account_from_browser_profile(WebAccountBrowserImportParams {
            browser_engine: WebBrowserEngine::Chrome,
            profile_id: "Default".to_string(),
            site_ids: vec!["chatgpt-web".to_string()],
            site_id: None,
            keep_alive_enabled: false,
        })
        .await
        .expect_err("permission denied must fail");
    assert_eq!(err.code(), "browser_permission_denied");
    assert!(err.retryable());
    assert!(service
        .list_accounts(AccountListParams::default())
        .await
        .unwrap()
        .is_empty());

    drop(service);
    let _ = fs::remove_dir_all(&root);
}

#[tokio::test(flavor = "multi_thread")]
async fn manual_import_supports_curl_cookie_header_and_json_with_dedup_and_redaction() {
    let root = fixture_root("import-manual");
    let dir = TestDir::new("import-manual");
    let (host, _) = locked_fake_host_with_exec(&dir, BrowserEngine::Chrome);
    let service = open_service_with_fake_browser(&root, host, None).await;

    let plugin = whoami_and_sync_plugin_js(
        "manual@openai.com",
        "Manual User",
        "manual-secret-token-777",
    );
    seed_v2_site_adapter(&service, &root, "chatgpt-web", &["http"], &plugin).await;

    // 1. cURL（带潜在 shell 注入片段，纯词法解析绝不执行）
    let curl_input = "curl 'https://chatgpt-web.example.com/api/auth/session' \\\n  -H 'User-Agent: Mozilla/5.0 SafeCurl' \\\n  -H 'X-Ignore: $(touch /tmp/should-never-run)' \\\n  -H 'Cookie: sid=manual-secret-token-777; theme=dark'";
    let created = service
        .import_web_account_from_manual_input(WebAccountManualImportParams {
            site_id: "chatgpt-web".to_string(),
            input: curl_input.to_string(),
            format: None,
            display_name: None,
            keep_alive_enabled: false,
        })
        .await
        .expect("cURL manual import succeeds");
    assert!(created.created);
    assert_eq!(created.format, ManualCredentialFormatKind::Curl);
    assert_eq!(
        created.account.account.account_identifier.as_deref(),
        Some("manual@openai.com")
    );
    let account_id = created.account.account.id.clone();

    // 2. Cookie Header（自动识别并去重合并同一账号）
    let header_res = service
        .import_web_account_from_manual_input(WebAccountManualImportParams {
            site_id: "chatgpt-web".to_string(),
            input: "Cookie: sid=manual-secret-token-777".to_string(),
            format: None,
            display_name: None,
            keep_alive_enabled: false,
        })
        .await
        .expect("Cookie header manual import merges");
    assert!(!header_res.created);
    assert_eq!(header_res.format, ManualCredentialFormatKind::CookieHeader);
    assert_eq!(header_res.account.account.id, account_id);

    // 3. JSON Cookie 数组
    let json_input = r#"[{"name":"sid","value":"manual-secret-token-777","domain":"chatgpt-web.example.com","httpOnly":true,"secure":true,"sameSite":"Lax"}]"#;
    let json_res = service
        .import_web_account_from_manual_input(WebAccountManualImportParams {
            site_id: "chatgpt-web".to_string(),
            input: json_input.to_string(),
            format: None,
            display_name: None,
            keep_alive_enabled: false,
        })
        .await
        .expect("JSON manual import merges");
    assert!(!json_res.created);
    assert_eq!(json_res.format, ManualCredentialFormatKind::Json);
    assert_eq!(json_res.account.account.id, account_id);

    // 4. 失效凭据被拒绝、不留脏账号且错误消息彻底脱敏
    let expired_err = service
        .import_web_account_from_manual_input(WebAccountManualImportParams {
            site_id: "chatgpt-web".to_string(),
            input: "sid=expired-secret-token-999".to_string(),
            format: Some(ManualCredentialFormatKind::CookieHeader),
            display_name: None,
            keep_alive_enabled: false,
        })
        .await
        .expect_err("expired manual cookie must be rejected");
    assert_eq!(expired_err.code(), "session_expired");
    let rendered_err = expired_err.to_string();
    assert!(!rendered_err.contains("expired-secret-token-999"));
    assert!(!rendered_err.contains("jwt-secret-999"));
    assert!(rendered_err.contains("[REDACTED]"));

    // 5. 危险/畸形输入（如 -b @file）被清晰拒绝，不留脏数据
    let bad_curl_err = service
        .import_web_account_from_manual_input(WebAccountManualImportParams {
            site_id: "chatgpt-web".to_string(),
            input: "curl https://chatgpt-web.example.com -b @/etc/passwd".to_string(),
            format: Some(ManualCredentialFormatKind::Curl),
            display_name: None,
            keep_alive_enabled: false,
        })
        .await
        .expect_err("file-reading curl must be rejected");
    assert_eq!(bad_curl_err.code(), "manual_curl_option_unsupported");
    assert!(!bad_curl_err.to_string().contains("/etc/passwd"));

    assert_eq!(
        service
            .list_accounts(AccountListParams::default())
            .await
            .unwrap()
            .len(),
        1
    );

    drop(service);
    let _ = fs::remove_dir_all(&root);
}

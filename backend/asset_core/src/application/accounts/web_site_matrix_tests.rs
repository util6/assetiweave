//! 三站点 AppService 级链路矩阵（Issue #271 / AC2、AC3）。
//!
//! 覆盖 `chatgpt-web` / `gemini-web` / `qwen-web` 三个官方站点 id 的四条链路：
//!
//! 1. `whoami` / verify：身份（邮箱、显示名、头像、过期时间）解析并落库，拦截分支归为
//!    `needs_reauth` 且绝不弹交互窗口；
//! 2. 增量 sync：首轮全量、次轮走增量（cursor / 同步态推进），记录写入
//!    `web_record_sessions` 并与账号 `source_id` 关联；
//! 3. 拦截接管续跑：`need_interactive` → 任务进入 `waiting_interactive` → 交互窗口接管 →
//!    验证完成后续跑到成功；窗口关闭 / 超时只跳过该账号；
//! 4. 凭据回写：插件回写的新 Cookie / token 落入凭据快照（0600）与账号隔离 Profile。
//!
//! 站点差异性：每个站点的 fixture 插件按真实协议形态构造（chatgpt 的
//! `accessToken` + `user.email`、gemini 的 `SAPISID` + 轮转 Cookie、qwen 的
//! `tongyi_sso_ticket` + 整包 cookie jar），三站点脚本互不复用。
//!
//! 另有一条契约测试直接读取 `builtin-assets/adapters/<site>/conversation-adapter.json`，
//! 把测试锚定在真实内置适配器契约上（协议版本、入口文件、能力与模式集合）。

use super::test_support::{
    cookie_credentials, count_web_records, create_web_account, default_fake_host, fixture_root,
    open_service_with_fake_browser, seed_v2_site_adapter,
};
use super::web_sync_orchestrator::load_source_sync_cursor;
use super::{
    AccountVerifyParams, WebAccountSyncItemStatus, WebAccountsSyncParams, WebAccountsSyncResult,
    WebSyncTrigger,
};
use crate::backend::application::{AppService, ConversationSyncMode, ConversationSyncParams};
use crate::backend::domain::{
    AccountCredentialSnapshot, AccountStatus, CredentialCookie, CredentialCookieJar,
};
use crate::backend::infrastructure::browser_host::test_support::FakeBrowserHost;
use crate::backend::infrastructure::browser_host::BrowserLaunchMode;
use crate::backend::infrastructure::path_utils::expand_path;
use crate::backend::infrastructure::tasks::{stages, StageStatus, TaskKind, TaskState};
use crate::backend::store::load_conversation_stream_sqlx;
use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

const TENANT: &str = "default";
const SCENARIO_COOKIE: &str = "fixture_scenario";

struct SiteProfile {
    site_id: &'static str,
    session_cookie: &'static str,
    session_value: &'static str,
    cookie_domain: &'static str,
    expected_identifier: &'static str,
    expected_display: &'static str,
    expected_avatar: &'static str,
    expected_expires: Option<&'static str>,
    /// 插件回写的新 Cookie 名称与值（站点真实协议里的会话/轮转凭据）。
    rotated_cookie: &'static str,
    rotated_value: &'static str,
    /// 与轮转凭据一起回写的伴随 Cookie（cf_clearance / SAPISID / cna）。
    companion_cookie: &'static str,
    /// verify 是否必须升级到 headless 才能拿到身份。
    verify_uses_headless: bool,
    /// 触发拦截分支的 scenario 值。
    reauth_scenario: &'static str,
    /// 拦截分支应落库的错误码。
    reauth_error_code: &'static str,
    /// 接管窗口的目标 URL。
    takeover_target: &'static str,
    /// 插件返回并写入来源 `config_json.web_sync_cursor` 的游标。
    cursor_json: &'static str,
    plugin_js: &'static str,
}

const CHATGPT_PLUGIN: &str = r#"
// chatgpt-web fixture：复刻真实插件的线上协议形状
//   GET /api/auth/session -> { accessToken, expires, user: { email, name, image } }
//   GET /backend-api/conversations -> 分页 items[]，会话详情走 mapping 树
// chatgpt.com 的 /api/auth/session 通常被 Cloudflare Turnstile 拦在 L1，必须由 L2 headless 带 Cookie 重试。
const fs = require("node:fs");
const path = require("node:path");
const sdk = require(process.env.ASSETIWEAVE_WEB_PLUGIN_SDK);

const AUTH_SESSION = {
  accessToken: "eyJhbGciOiJSUzI1NiJ9.chatgpt-access-token",
  expires: "2027-03-01T00:00:00.000Z",
  user: {
    email: "alice@openai.com",
    name: "Alice Chen",
    image: "https://cdn.oaistatic.com/assets/alice.png"
  }
};

// 真实插件回写的是「轮转后的会话 Cookie + cf_clearance」，而不是只回写新增项。
const ROTATED_JAR = [
  { name: "sid", value: "chatgpt-rotated-sid", domain: "chatgpt.com", path: "/", http_only: true, secure: true },
  { name: "__Secure-next-auth.session-token", value: "chatgpt-session-token", domain: "chatgpt.com", path: "/", http_only: true, secure: true },
  { name: "cf_clearance", value: "chatgpt-cf-clearance", domain: "chatgpt.com", path: "/", http_only: true, secure: true }
];

function scenarioOf(input) {
  const cookies = (input.credentials && input.credentials.cookies) || [];
  const marker = cookies.find((cookie) => cookie.name === "fixture_scenario");
  return marker ? marker.value : "ok";
}

function trace(input, label) {
  fs.appendFileSync(path.join(input.work_dir, "requests.log"), `${input.action}:${input.mode}:${label}\n`);
}

function writeBack(input) {
  const cookies = ROTATED_JAR.slice();
  const marker = ((input.credentials && input.credentials.cookies) || [])
    .find((cookie) => cookie.name === "fixture_scenario");
  if (marker) cookies.push(marker);
  sdk.emitCredentialsUpdated({
    cookies,
    user_agent: "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) chatgpt-web-fixture",
    extra: { accessToken: AUTH_SESSION.accessToken, email: AUTH_SESSION.user.email }
  });
}

function needInteractive(reason, targetUrl, message) {
  sdk.emitNeedInteractive({ reason, target_url: targetUrl, message });
}

sdk.runPlugin(async (input) => {
  const scenario = scenarioOf(input);
  const interactive = input.mode === "interactive";

  if (scenario === "slow") {
    if (!interactive) {
      trace(input, "challenge");
      needInteractive("challenge", "https://chatgpt.com/api/auth/session", "Cloudflare Turnstile");
      return { status: "error", error_code: "challenge_required", error_message: "Cloudflare Turnstile" };
    }
    trace(input, "waiting_user");
    await sdk.sleep(5000);
    return { status: "ok", sessions: [] };
  }

  if (!interactive && (scenario === "login_required" || (scenario === "ok" && input.action !== "sync" && input.mode === "http"))) {
    const loginRequired = scenario === "login_required";
    trace(input, loginRequired ? "login_required" : "challenge");
    needInteractive(
      loginRequired ? "login_required" : "challenge",
      loginRequired ? "https://chatgpt.com/auth/login" : "https://chatgpt.com/api/auth/session",
      loginRequired ? "401 session expired" : "Cloudflare Turnstile"
    );
    return {
      status: "error",
      error_code: loginRequired ? "session_expired" : "challenge_required",
      error_message: loginRequired ? "401 session expired" : "Cloudflare Turnstile"
    };
  }

  if (!interactive && scenario === "challenge") {
    trace(input, "challenge");
    needInteractive("challenge", "https://chatgpt.com/api/auth/session", "Cloudflare Turnstile");
    return { status: "error", error_code: "challenge_required", error_message: "Cloudflare Turnstile" };
  }

  sdk.emitIdentity({
    account_identifier: AUTH_SESSION.user.email,
    display_name: AUTH_SESSION.user.name,
    avatar_url: AUTH_SESSION.user.image,
    expires_at: AUTH_SESSION.expires
  });
  writeBack(input);

  if (input.action !== "sync") {
    trace(input, "ok");
    return { status: "ok", sessions: [] };
  }

  const incremental = Boolean(input.cursor);
  trace(input, incremental ? "incremental" : "full");
  const sessions = incremental
    ? [{
        external_id: "conv-chatgpt-3",
        title: "Third chat",
        turns: [{ turn_index: 0, user_text: "delta?", parts: [{ role: "assistant", kind: "text", text: "delta" }] }]
      }]
    : [
        {
          external_id: "conv-chatgpt-1",
          title: "First chat",
          turns: [{ turn_index: 0, user_text: "hello", parts: [{ role: "assistant", kind: "text", text: "hi" }] }]
        },
        {
          external_id: "conv-chatgpt-2",
          title: "Second chat",
          turns: [{ turn_index: 0, user_text: "again", parts: [{ role: "assistant", kind: "text", text: "sure" }] }]
        }
      ];
  return {
    status: "ok",
    cursor: { since: "2026-12-01T00:00:00Z", last_update_time: incremental ? 1764543600 : 1764540000 },
    sessions
  };
});
"#;

const GEMINI_PLUGIN: &str = r#"
// gemini-web fixture：复刻 Google 侧的真实协议形状
//   - Cookie：__Secure-1PSID（会话）+ SAPISID（API 签名），服务端会轮转 __Secure-1PSIDTS
//   - 身份：batchexecute 结果里解出 [{ email, displayName, photo, sapisid }]
// gemini.google.com 在欧盟区会插入 consent interstital，需要交互接管。
const fs = require("node:fs");
const path = require("node:path");
const sdk = require(process.env.ASSETIWEAVE_WEB_PLUGIN_SDK);

const GOOGLE_ACCOUNT = {
  email: "alice@gmail.com",
  displayName: "Alice Wang",
  photo: "https://lh3.googleusercontent.com/a/avatar123",
  sapisid: "SAPISID-gemini-fixture"
};

const ROTATED_JAR = [
  { name: "__Secure-1PSID", value: "gemini-psid-1", domain: ".google.com", path: "/", http_only: true, secure: true, same_site: "None" },
  { name: "__Secure-1PSIDTS", value: "gemini-rotated-ts", domain: ".google.com", path: "/", http_only: true, secure: true, same_site: "None" },
  { name: "SAPISID", value: GOOGLE_ACCOUNT.sapisid, domain: ".google.com", path: "/", http_only: false, secure: true }
];

function scenarioOf(input) {
  const cookies = (input.credentials && input.credentials.cookies) || [];
  const marker = cookies.find((cookie) => cookie.name === "fixture_scenario");
  return marker ? marker.value : "ok";
}

function trace(input, label) {
  fs.appendFileSync(path.join(input.work_dir, "requests.log"), `${input.action}:${input.mode}:${label}\n`);
}

function writeBack(input) {
  const cookies = ROTATED_JAR.slice();
  const marker = ((input.credentials && input.credentials.cookies) || [])
    .find((cookie) => cookie.name === "fixture_scenario");
  if (marker) cookies.push(marker);
  sdk.emitCredentialsUpdated({
    cookies,
    user_agent: "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) gemini-web-fixture",
    extra: { sapisid: GOOGLE_ACCOUNT.sapisid, email: GOOGLE_ACCOUNT.email }
  });
}

function needInteractive(targetUrl, message) {
  sdk.emitNeedInteractive({ reason: "challenge", target_url: targetUrl, message });
}

sdk.runPlugin(async (input) => {
  const scenario = scenarioOf(input);
  const interactive = input.mode === "interactive";

  if (scenario === "slow" && !interactive) {
    trace(input, "challenge");
    needInteractive("https://gemini.google.com/app", "consent interstitial");
    return { status: "error", error_code: "challenge_required", error_message: "consent interstitial" };
  }
  if (scenario === "slow" && interactive) {
    trace(input, "waiting_user");
    await sdk.sleep(5000);
    return { status: "ok", sessions: [] };
  }
  if (scenario === "challenge" && !interactive) {
    trace(input, "challenge");
    needInteractive("https://gemini.google.com/app", "consent interstitial");
    return { status: "error", error_code: "challenge_required", error_message: "consent interstitial" };
  }

  sdk.emitIdentity({
    account_identifier: GOOGLE_ACCOUNT.email,
    display_name: GOOGLE_ACCOUNT.displayName,
    avatar_url: GOOGLE_ACCOUNT.photo
  });
  writeBack(input);

  if (input.action !== "sync") {
    trace(input, "ok");
    return { status: "ok", sessions: [] };
  }

  const incremental = Boolean(input.cursor);
  trace(input, incremental ? "incremental" : "full");
  const sessions = incremental
    ? [{
        external_id: "gemini-chat-3",
        title: "Gemini third chat",
        turns: [{ turn_index: 0, user_text: "delta", parts: [{ role: "assistant", kind: "text", text: "gemini delta" }] }]
      }]
    : [
        {
          external_id: "gemini-chat-1",
          title: "Gemini first chat",
          turns: [{ turn_index: 0, user_text: "hello", parts: [{ role: "assistant", kind: "text", text: "gemini hi" }] }]
        },
        {
          external_id: "gemini-chat-2",
          title: "Gemini second chat",
          turns: [{ turn_index: 0, user_text: "again", parts: [{ role: "assistant", kind: "text", text: "gemini sure" }] }]
        }
      ];
  return {
    status: "ok",
    cursor: { since: "2026-12-02T00:00:00Z", listed_sessions: incremental ? 3 : 2, changed_sessions: sessions.length },
    sessions
  };
});
"#;

const QWEN_PLUGIN: &str = r#"
// qwen-web fixture：复刻千问侧的真实协议形状
//   - GET /api/user/info -> { data: { userInfo: { userId, nickname, avatarUrl } } }
//   - 鉴权靠整包 cookie jar（tongyi_sso_ticket + cna + x5sec），ticket 过期是 401
//   - 会话分页游标带 ticket_version
const fs = require("node:fs");
const path = require("node:path");
const sdk = require(process.env.ASSETIWEAVE_WEB_PLUGIN_SDK);

const USER_INFO = {
  data: {
    userInfo: {
      userId: "uid-qwen-001",
      nickname: "千问测试用户",
      avatarUrl: "https://example.test/avatar.png"
    }
  }
};

const ROTATED_JAR = [
  { name: "tongyi_sso_ticket", value: "qwen-fresh-ticket", domain: "qianwen.com", path: "/", http_only: true, secure: true, same_site: "Lax" },
  { name: "cna", value: "qwen-cna-fixture", domain: "qianwen.com", path: "/", http_only: false, secure: false },
  { name: "x5sec", value: "qwen-x5sec-fixture", domain: "qianwen.com", path: "/", http_only: true, secure: true }
];

function scenarioOf(input) {
  const cookies = (input.credentials && input.credentials.cookies) || [];
  const marker = cookies.find((cookie) => cookie.name === "fixture_scenario");
  return marker ? marker.value : "ok";
}

function trace(input, label) {
  fs.appendFileSync(path.join(input.work_dir, "requests.log"), `${input.action}:${input.mode}:${label}\n`);
}

function writeBack(input) {
  const cookies = ROTATED_JAR.slice();
  const marker = ((input.credentials && input.credentials.cookies) || [])
    .find((cookie) => cookie.name === "fixture_scenario");
  if (marker) cookies.push(marker);
  sdk.emitCredentialsUpdated({
    cookies,
    user_agent: "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) qwen-web-fixture",
    extra: { ticket_version: 7 }
  });
}

function needLogin(input) {
  trace(input, "login_required");
  sdk.emitNeedInteractive({
    reason: "login_required",
    target_url: "https://www.qianwen.com/login",
    message: "tongyi_sso_ticket expired"
  });
  return { status: "error", error_code: "session_expired", error_message: "tongyi_sso_ticket expired" };
}

sdk.runPlugin(async (input) => {
  const scenario = scenarioOf(input);
  const interactive = input.mode === "interactive";

  if (scenario === "slow" && !interactive) {
    return needLogin(input);
  }
  if (scenario === "slow" && interactive) {
    trace(input, "waiting_user");
    await sdk.sleep(5000);
    return { status: "ok", sessions: [] };
  }
  if (scenario === "challenge" && !interactive) {
    return needLogin(input);
  }

  sdk.emitIdentity({
    account_identifier: USER_INFO.data.userInfo.userId,
    display_name: USER_INFO.data.userInfo.nickname,
    avatar_url: USER_INFO.data.userInfo.avatarUrl
  });
  writeBack(input);

  if (input.action !== "sync") {
    trace(input, "ok");
    return { status: "ok", sessions: [] };
  }

  const incremental = Boolean(input.cursor);
  trace(input, incremental ? "incremental" : "full");
  const sessions = incremental
    ? [{
        external_id: "qwen-chat-3",
        title: "千问第三轮",
        turns: [{ turn_index: 0, user_text: "增量", parts: [{ role: "assistant", kind: "text", text: "千问增量" }] }]
      }]
    : [
        {
          external_id: "qwen-chat-1",
          title: "千问第一轮",
          turns: [{ turn_index: 0, user_text: "你好", parts: [{ role: "assistant", kind: "text", text: "你好，我是千问" }] }]
        },
        {
          external_id: "qwen-chat-2",
          title: "千问第二轮",
          turns: [{ turn_index: 0, user_text: "再问", parts: [{ role: "assistant", kind: "text", text: "千问再答" }] }]
        }
      ];
  return {
    status: "ok",
    cursor: { since: "2026-12-03T00:00:00Z", ticket_version: 7 },
    sessions
  };
});
"#;

const SITES: [SiteProfile; 3] = [
    SiteProfile {
        site_id: "chatgpt-web",
        session_cookie: "sid",
        session_value: "chatgpt-initial-sid",
        cookie_domain: "chatgpt.com",
        expected_identifier: "alice@openai.com",
        expected_display: "Alice Chen",
        expected_avatar: "https://cdn.oaistatic.com/assets/alice.png",
        expected_expires: Some("2027-03-01T00:00:00.000Z"),
        rotated_cookie: "sid",
        rotated_value: "chatgpt-rotated-sid",
        companion_cookie: "cf_clearance",
        verify_uses_headless: true,
        reauth_scenario: "login_required",
        reauth_error_code: "session_expired",
        takeover_target: "https://chatgpt.com/auth/login",
        cursor_json: r#"{"since":"2026-12-01T00:00:00Z","last_update_time":1764543600}"#,
        plugin_js: CHATGPT_PLUGIN,
    },
    SiteProfile {
        site_id: "gemini-web",
        session_cookie: "__Secure-1PSID",
        session_value: "gemini-initial-psid",
        cookie_domain: ".google.com",
        expected_identifier: "alice@gmail.com",
        expected_display: "Alice Wang",
        expected_avatar: "https://lh3.googleusercontent.com/a/avatar123",
        expected_expires: None,
        rotated_cookie: "__Secure-1PSIDTS",
        rotated_value: "gemini-rotated-ts",
        companion_cookie: "SAPISID",
        verify_uses_headless: false,
        reauth_scenario: "challenge",
        reauth_error_code: "challenge_required",
        takeover_target: "https://gemini.google.com/app",
        cursor_json: r#"{"since":"2026-12-02T00:00:00Z","listed_sessions":3,"changed_sessions":1}"#,
        plugin_js: GEMINI_PLUGIN,
    },
    SiteProfile {
        site_id: "qwen-web",
        session_cookie: "tongyi_sso_ticket",
        session_value: "qwen-expired-ticket",
        cookie_domain: "qianwen.com",
        expected_identifier: "uid-qwen-001",
        expected_display: "千问测试用户",
        expected_avatar: "https://example.test/avatar.png",
        expected_expires: None,
        rotated_cookie: "tongyi_sso_ticket",
        rotated_value: "qwen-fresh-ticket",
        companion_cookie: "cna",
        verify_uses_headless: false,
        reauth_scenario: "challenge",
        reauth_error_code: "session_expired",
        takeover_target: "https://www.qianwen.com/login",
        cursor_json: r#"{"since":"2026-12-03T00:00:00Z","ticket_version":7}"#,
        plugin_js: QWEN_PLUGIN,
    },
];

async fn boot_site(
    root: &Path,
    site: &SiteProfile,
    interactive_timeout: Option<Duration>,
) -> (AppService, Arc<FakeBrowserHost>) {
    let host = default_fake_host();
    let service = open_service_with_fake_browser(root, host.clone(), interactive_timeout).await;
    seed_v2_site_adapter(
        &service,
        root,
        site.site_id,
        &["http", "headless", "interactive"],
        site.plugin_js,
    )
    .await;
    (service, host)
}

/// 站点初始凭据：真实会话 Cookie + 控制 fixture 分支的标记 Cookie。
fn site_credentials(site: &SiteProfile, scenario: &str) -> AccountCredentialSnapshot {
    let mut snapshot =
        cookie_credentials(site.session_cookie, site.session_value, site.cookie_domain);
    let mut cookies = snapshot
        .cookie_jar
        .take()
        .map(|jar| jar.cookies)
        .unwrap_or_default();
    cookies.push(CredentialCookie {
        name: SCENARIO_COOKIE.to_string(),
        value: scenario.to_string(),
        domain: site.cookie_domain.to_string(),
        path: Some("/".to_string()),
        expires_at: None,
        http_only: true,
        secure: true,
        same_site: None,
    });
    snapshot.cookie_jar = Some(CredentialCookieJar { cookies });
    snapshot
}

async fn create_site_account(
    service: &AppService,
    site: &SiteProfile,
    display_name: &str,
    scenario: &str,
) -> super::dto::AccountView {
    create_web_account(
        service,
        site.site_id,
        display_name,
        None,
        None,
        Some(site_credentials(site, scenario)),
        false,
    )
    .await
}

#[cfg(unix)]
fn assert_credential_mode_0600(service: &AppService, account_id: &str) {
    use std::os::unix::fs::PermissionsExt;
    let path = service
        .account_credential_store()
        .path_for(account_id)
        .expect("credential snapshot path");
    let mode = fs::metadata(path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o600, "credential snapshot must be 0600");
}

#[cfg(not(unix))]
fn assert_credential_mode_0600(_service: &AppService, _account_id: &str) {}

async fn assert_isolated_profile(service: &AppService, account_id: &str) {
    let root = service.runtime.config().web_profiles_root.clone();
    let account = service.get_account(account_id).await.expect("load account");
    let profile = account
        .web_sync
        .as_ref()
        .map(|web| web.profile_stored_path.clone())
        .expect("web sync profile path");
    let profile = expand_path(&profile).expect("expand profile path");
    assert!(
        profile.starts_with(&root),
        "profile {} must live under {}",
        profile.display(),
        root.display()
    );
    assert!(profile.ends_with(account_id));
}

fn stored_cookie_values(service: &AppService, account_id: &str) -> Vec<(String, String)> {
    service
        .account_credential_store()
        .read(account_id)
        .expect("read credential snapshot")
        .expect("credential snapshot stored")
        .cookie_jar
        .expect("cookie jar")
        .cookies
        .into_iter()
        .map(|cookie| (cookie.name, cookie.value))
        .collect()
}

async fn source_cursor(service: &AppService, source_id: &str) -> Option<serde_json::Value> {
    let source = load_conversation_stream_sqlx(service.db.pool(), TENANT, source_id)
        .await
        .expect("load source")
        .expect("source present");
    load_source_sync_cursor(&source)
}

#[tokio::test(flavor = "multi_thread")]
async fn whoami_verify_matrix_lands_identity_and_classifies_reauth_per_site() {
    for site in SITES.iter() {
        let root = fixture_root(&format!("matrix-verify-{}", site.site_id));
        let (service, host) = boot_site(&root, site, Some(Duration::from_secs(10))).await;

        // --- 正常身份：站点各自的 payload 形状必须映射到统一身份字段并落库。
        let account = create_site_account(&service, site, "Pending Identity", "ok").await;
        let verified = service
            .verify_account(AccountVerifyParams {
                account_id: account.account.id.clone(),
            })
            .await
            .unwrap_or_else(|err| panic!("{} verify failed: {err}", site.site_id));
        assert!(verified.verified, "{} identity rejected", site.site_id);
        assert_eq!(verified.status, AccountStatus::Active);
        if site.verify_uses_headless {
            assert_eq!(
                host.launch_count(),
                1,
                "{} must upgrade to headless",
                site.site_id
            );
            assert_eq!(host.last_launch().mode, BrowserLaunchMode::Headless);
        } else {
            assert_eq!(
                host.launch_count(),
                0,
                "{} whoami must stay on L1 http",
                site.site_id
            );
        }

        let reloaded = service.get_account(&account.account.id).await.unwrap();
        assert_eq!(
            reloaded.account.account_identifier.as_deref(),
            Some(site.expected_identifier),
            "{} identity identifier",
            site.site_id
        );
        assert_eq!(reloaded.account.display_name, site.expected_display);
        assert_eq!(
            reloaded.account.avatar_url.as_deref(),
            Some(site.expected_avatar)
        );
        assert_eq!(
            reloaded.account.expires_at.as_deref(),
            site.expected_expires,
            "{} identity expiry",
            site.site_id
        );

        let cookies = stored_cookie_values(&service, &account.account.id);
        assert!(
            cookies
                .iter()
                .any(|(name, value)| name == site.rotated_cookie && value == site.rotated_value),
            "{} must persist the rotated cookie, got {cookies:?}",
            site.site_id
        );
        assert!(
            cookies
                .iter()
                .any(|(name, _)| name == site.companion_cookie),
            "{} must persist {}=cookie",
            site.site_id,
            site.companion_cookie
        );
        assert_credential_mode_0600(&service, &account.account.id);
        assert_isolated_profile(&service, &account.account.id).await;
        if site.verify_uses_headless {
            assert_eq!(host.last_process().terminate_calls(), 1);
        }

        // --- 拦截分支：challenge / login_required 归为 needs_reauth，且绝不弹交互窗口。
        let blocked =
            create_site_account(&service, site, "Blocked Identity", site.reauth_scenario).await;
        let blocked_result = service
            .verify_account(AccountVerifyParams {
                account_id: blocked.account.id.clone(),
            })
            .await
            .expect("verify completes for blocked account");
        assert!(!blocked_result.verified, "{} must not verify", site.site_id);
        assert_eq!(blocked_result.status, AccountStatus::NeedsReauth);
        assert_eq!(
            blocked_result.error_code.as_deref(),
            Some(site.reauth_error_code),
            "{} reauth classification",
            site.site_id
        );
        assert!(
            !host
                .launches()
                .iter()
                .any(|launch| matches!(launch.mode, BrowserLaunchMode::Interactive { .. })),
            "{} verify must never pop the takeover window",
            site.site_id
        );
        let blocked_reloaded = service.get_account(&blocked.account.id).await.unwrap();
        assert_eq!(blocked_reloaded.account.status, AccountStatus::NeedsReauth);
        assert_eq!(
            blocked_reloaded.account.last_error_code.as_deref(),
            Some(site.reauth_error_code)
        );
        // 拦截分支不臆造凭据：初始 Cookie 原样保留。
        let blocked_cookies = stored_cookie_values(&service, &blocked.account.id);
        assert!(blocked_cookies
            .iter()
            .any(|(name, value)| name == site.session_cookie && value == site.session_value));

        drop(service);
        let _ = fs::remove_dir_all(&root);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn incremental_sync_matrix_persists_records_cursor_and_rotated_credentials_per_site() {
    for site in SITES.iter() {
        let root = fixture_root(&format!("matrix-sync-{}", site.site_id));
        let (service, _host) = boot_site(&root, site, Some(Duration::from_secs(10))).await;
        let account = create_site_account(&service, site, "Sync Identity", "ok").await;
        let web_sync = account.web_sync.clone().expect("web sync config");
        let expected_cursor: serde_json::Value =
            serde_json::from_str(site.cursor_json).expect("cursor json");

        // --- 首轮全量：cursor 为空，插件返回两段会话。
        let first = service
            .sync_conversations(ConversationSyncParams {
                source_id: Some(web_sync.source_id.clone()),
                adapter_id: None,
                record_kind: Some("web".to_string()),
                mode: ConversationSyncMode::Full,
                dry_run: false,
            })
            .await
            .unwrap_or_else(|err| panic!("{} full sync failed: {err}", site.site_id));
        assert_eq!(
            first["results"][0]["session_count"].as_u64(),
            Some(2),
            "{} full sync session count",
            site.site_id
        );
        assert_eq!(
            count_web_records(&service, &web_sync.source_id).await,
            2,
            "{} full sync must write records under the account source id",
            site.site_id
        );
        assert_eq!(
            source_cursor(&service, &web_sync.source_id)
                .await
                .and_then(|cursor| cursor.get("since").cloned()),
            expected_cursor.get("since").cloned(),
            "{} must persist the plugin cursor",
            site.site_id
        );
        let synced = service.get_account(&account.account.id).await.unwrap();
        assert_eq!(synced.account.status, AccountStatus::Active);
        assert!(
            synced
                .web_sync
                .as_ref()
                .and_then(|web| web.last_synced_at.as_deref())
                .is_some(),
            "{} must stamp last_synced_at",
            site.site_id
        );

        // --- 次轮增量：游标回灌给插件，只新增 1 条记录。
        let second = service
            .sync_conversations(ConversationSyncParams {
                source_id: Some(web_sync.source_id.clone()),
                adapter_id: None,
                record_kind: Some("web".to_string()),
                mode: ConversationSyncMode::Incremental,
                dry_run: false,
            })
            .await
            .unwrap_or_else(|err| panic!("{} incremental sync failed: {err}", site.site_id));
        assert_eq!(
            second["results"][0]["session_count"].as_u64(),
            Some(1),
            "{} incremental sync session count",
            site.site_id
        );
        assert_eq!(
            count_web_records(&service, &web_sync.source_id).await,
            3,
            "{} incremental sync must append exactly one new record",
            site.site_id
        );
        assert_eq!(
            source_cursor(&service, &web_sync.source_id).await,
            Some(expected_cursor.clone()),
            "{} incremental sync must advance the persisted cursor",
            site.site_id
        );

        // 插件侧 trace 证明首轮 cursor 为空、次轮收到上一轮的 cursor。
        let trace = fs::read_to_string(
            service
                .web_account_work_dir(site.site_id, &account.account.id)
                .join("requests.log"),
        )
        .expect("plugin trace");
        let lines: Vec<&str> = trace.lines().collect();
        assert_eq!(
            lines,
            vec!["sync:http:full", "sync:http:incremental"],
            "{} must switch from full to incremental",
            site.site_id
        );

        // --- 凭据回写：同步期间轮转的新 Cookie 必须落盘（0600）。
        let cookies = stored_cookie_values(&service, &account.account.id);
        assert!(
            cookies
                .iter()
                .any(|(name, value)| name == site.rotated_cookie && value == site.rotated_value),
            "{} sync must persist rotated credentials, got {cookies:?}",
            site.site_id
        );
        assert_credential_mode_0600(&service, &account.account.id);
        assert_isolated_profile(&service, &account.account.id).await;

        drop(service);
        let _ = fs::remove_dir_all(&root);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn takeover_matrix_resumes_after_challenge_and_only_the_blocked_account_waits() {
    for site in SITES.iter() {
        let root = fixture_root(&format!("matrix-takeover-{}", site.site_id));
        let (service, host) = boot_site(&root, site, Some(Duration::from_secs(10))).await;

        let healthy = create_site_account(&service, site, "Healthy", "ok").await;
        let blocked =
            create_site_account(&service, site, "Needs Takeover", site.reauth_scenario).await;
        let healthy_source = healthy.web_sync.clone().unwrap().source_id;
        let blocked_source = blocked.web_sync.clone().unwrap().source_id;

        let mut rx = service.runtime.task_runtime().subscribe();
        let handle = service
            .start_web_accounts_sync_task(WebAccountsSyncParams {
                account_ids: vec![healthy.account.id.clone(), blocked.account.id.clone()],
                site_id: None,
                mode: ConversationSyncMode::Incremental,
                allow_interactive: Some(true),
            })
            .expect("start batch sync task");
        let snapshot = handle
            .wait_until_finished(service.runtime.task_runtime())
            .await
            .expect("batch finished");

        assert_eq!(snapshot.kind, TaskKind::WebAccountSync);
        assert_eq!(snapshot.state, TaskState::Succeeded, "{}", site.site_id);

        let waiting = snapshot
            .stages
            .iter()
            .find(|stage| stage.id == stages::WAITING_INTERACTIVE)
            .expect("waiting_interactive stage must be part of the pipeline");
        assert_eq!(
            waiting.status,
            StageStatus::Succeeded,
            "{} waiting_interactive must finish after takeover",
            site.site_id
        );

        let result: WebAccountsSyncResult =
            serde_json::from_value(snapshot.result.expect("batch result")).expect("decode batch");
        assert_eq!(result.succeeded_count, 2, "{}", site.site_id);
        assert_eq!(result.failed_count, 0, "{}", site.site_id);
        assert_eq!(
            result.takeover_queue_order,
            vec![blocked.account.id.clone()],
            "{} only the blocked account may enter the takeover queue",
            site.site_id
        );
        let blocked_item = result
            .items
            .iter()
            .find(|item| item.account_id == blocked.account.id)
            .expect("blocked item");
        assert_eq!(blocked_item.status, WebAccountSyncItemStatus::Succeeded);
        assert!(
            blocked_item.interactive_used,
            "{} takeover must run in the interactive window",
            site.site_id
        );
        let healthy_item = result
            .items
            .iter()
            .find(|item| item.account_id == healthy.account.id)
            .expect("healthy item");
        assert_eq!(healthy_item.status, WebAccountSyncItemStatus::Succeeded);
        assert!(!healthy_item.interactive_used, "{}", site.site_id);

        // 用户在窗口完成验证后必须续跑到写库完成。
        assert_eq!(
            count_web_records(&service, &blocked_source).await,
            2,
            "{} takeover must persist the resumed sync",
            site.site_id
        );
        assert_eq!(count_web_records(&service, &healthy_source).await, 2);
        assert!(host.launches().iter().any(|launch| matches!(
            &launch.mode,
            BrowserLaunchMode::Interactive { target_url } if target_url == site.takeover_target
        )));

        let resumed = service.get_account(&blocked.account.id).await.unwrap();
        assert_eq!(resumed.account.status, AccountStatus::Active);
        assert_eq!(
            resumed.account.account_identifier.as_deref(),
            Some(site.expected_identifier)
        );
        let cookies = stored_cookie_values(&service, &blocked.account.id);
        assert!(cookies
            .iter()
            .any(|(name, value)| name == site.rotated_cookie && value == site.rotated_value));
        assert_credential_mode_0600(&service, &blocked.account.id);

        // 接管期间必须通过统一任务事件流对外广播 waiting_interactive 元数据。
        let mut saw_waiting_metadata = false;
        while let Ok(event) = rx.try_recv() {
            if event.task_id != snapshot.task_id {
                continue;
            }
            if event
                .metadata
                .as_ref()
                .and_then(|meta| meta.get("account_id"))
                .and_then(|value| value.as_str())
                == Some(blocked.account.id.as_str())
            {
                saw_waiting_metadata = true;
            }
        }
        assert!(
            saw_waiting_metadata,
            "{} waiting_interactive metadata must surface on the unified task stream",
            site.site_id
        );

        drop(service);
        let _ = fs::remove_dir_all(&root);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn takeover_timeout_matrix_skips_only_the_timed_out_account() {
    for site in SITES.iter() {
        let root = fixture_root(&format!("matrix-timeout-{}", site.site_id));
        let (service, host) = boot_site(&root, site, Some(Duration::from_millis(700))).await;

        let slow = create_site_account(&service, site, "Slow Window", "slow").await;
        let healthy = create_site_account(&service, site, "Healthy", "ok").await;
        let slow_source = slow.web_sync.clone().unwrap().source_id;
        let healthy_source = healthy.web_sync.clone().unwrap().source_id;

        let result = service
            .sync_web_accounts_with_context(
                WebAccountsSyncParams {
                    account_ids: vec![slow.account.id.clone(), healthy.account.id.clone()],
                    site_id: None,
                    mode: ConversationSyncMode::Incremental,
                    allow_interactive: Some(true),
                },
                WebSyncTrigger::ManualInteractive,
                None,
            )
            .await
            .expect("batch completes even when one window times out");

        assert_eq!(result.skipped_count, 1, "{}", site.site_id);
        assert_eq!(result.succeeded_count, 1, "{}", site.site_id);
        let slow_item = result
            .items
            .iter()
            .find(|item| item.account_id == slow.account.id)
            .expect("slow item");
        assert_eq!(
            slow_item.status,
            WebAccountSyncItemStatus::SkippedTimeout,
            "{} timed out window must only skip that account",
            site.site_id
        );
        let healthy_item = result
            .items
            .iter()
            .find(|item| item.account_id == healthy.account.id)
            .expect("healthy item");
        assert_eq!(healthy_item.status, WebAccountSyncItemStatus::Succeeded);

        assert_eq!(
            count_web_records(&service, &slow_source).await,
            0,
            "{} timed out account must not persist records",
            site.site_id
        );
        assert_eq!(count_web_records(&service, &healthy_source).await, 2);
        let slow_account = service.get_account(&slow.account.id).await.unwrap();
        assert_eq!(slow_account.account.status, AccountStatus::NeedsReauth);
        assert_eq!(
            slow_account.account.last_error_code.as_deref(),
            Some("interactive_timeout")
        );
        let healthy_account = service.get_account(&healthy.account.id).await.unwrap();
        assert_eq!(healthy_account.account.status, AccountStatus::Active);
        assert_eq!(
            host.launches()
                .iter()
                .filter(|launch| matches!(launch.mode, BrowserLaunchMode::Interactive { .. }))
                .count(),
            1,
            "{} only the blocked account may pop a window",
            site.site_id
        );

        drop(service);
        let _ = fs::remove_dir_all(&root);
    }
}

#[test]
fn builtin_site_manifests_pin_the_v2_web_plugin_contract() {
    let repo_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let cases: [(&str, &str); 3] = [
        (
            "chatgpt-web",
            include_str!(
                "../../../../../builtin-assets/adapters/chatgpt-web/conversation-adapter.json"
            ),
        ),
        (
            "gemini-web",
            include_str!(
                "../../../../../builtin-assets/adapters/gemini-web/conversation-adapter.json"
            ),
        ),
        (
            "qwen-web",
            include_str!(
                "../../../../../builtin-assets/adapters/qwen-web/conversation-adapter.json"
            ),
        ),
    ];

    for (site_id, raw) in cases {
        let manifest: serde_json::Value =
            serde_json::from_str(raw).unwrap_or_else(|err| panic!("{site_id} manifest: {err}"));
        assert_eq!(
            manifest["id"].as_str(),
            Some(site_id),
            "manifest id must match its directory"
        );
        assert_eq!(
            manifest["web_plugin_protocol"].as_u64(),
            Some(2),
            "{site_id} must speak web plugin protocol v2"
        );

        let names = |key: &str| -> Vec<String> {
            manifest[key]
                .as_array()
                .unwrap_or_else(|| panic!("{site_id} {key} must be an array"))
                .iter()
                .filter_map(|value| value.as_str().map(str::to_string))
                .collect()
        };
        for capability in ["login", "whoami", "sync"] {
            assert!(
                names("web_capabilities").contains(&capability.to_string()),
                "{site_id} must declare {capability} capability"
            );
        }
        for mode in ["http", "headless", "interactive"] {
            assert!(
                names("web_modes").contains(&mode.to_string()),
                "{site_id} must declare {mode} mode"
            );
        }

        let entry = manifest["web_runtime"]["entry"]
            .as_str()
            .unwrap_or_else(|| panic!("{site_id} web_runtime.entry is required"));
        let adapter_dir = repo_root.join("builtin-assets/adapters").join(site_id);
        let entry_path = adapter_dir.join(entry);
        assert!(
            entry_path.is_file(),
            "{site_id} web_runtime.entry {} must exist in the repository (looked at {})",
            entry,
            entry_path.display()
        );
        assert!(
            !names("target_domains").is_empty(),
            "{site_id} must declare target domains"
        );
    }
}

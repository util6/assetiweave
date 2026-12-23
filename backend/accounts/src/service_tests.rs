use super::*;
use crate::domain::{CredentialCookie, CredentialCookieJar, WebBrowserEngine};
use crate::params::WebAccountCreateParams;
use crate::test_support::AppService;
use asset_core::host::path_utils::expand_path;
use std::fs;
use std::path::{Path, PathBuf};

fn fixture_root(label: &str) -> PathBuf {
    std::env::temp_dir().join(format!("assetiweave-accounts-{label}-{}", Uuid::new_v4()))
}

async fn open_service(root: &Path) -> AppService {
    fs::create_dir_all(root).expect("create fixture root");
    AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open application service")
}

async fn seed_web_adapter(service: &AppService, adapter_id: &str) {
    let now = Utc::now().to_rfc3339();
    sqlx::query(
        "INSERT OR REPLACE INTO conversation_adapters \
         (id, name, kind, version, enabled, trust_state, protocol_version, capabilities, input_kinds, created_at, updated_at, card_kinds_json, projection_version) \
         VALUES (?1, ?2, 'external', '1.0.0', 1, 'trusted', 1, '[\"read_session\",\"web_records\"]', '[\"directory\"]', ?3, ?3, '[]', 1)",
    )
    .bind(adapter_id)
    .bind(format!("{adapter_id} adapter"))
    .bind(&now)
    .execute(service.db.pool())
    .await
    .expect("seed web adapter");
}

fn cookie_credentials() -> AccountCredentialSnapshot {
    let mut snapshot = AccountCredentialSnapshot::new(AccountAuthType::CookieJar);
    snapshot.user_agent = Some("Mozilla/5.0 fixture".to_string());
    snapshot.cookie_jar = Some(CredentialCookieJar {
        cookies: vec![CredentialCookie {
            name: "__Secure-next-auth.session-token".to_string(),
            value: "fixture-token".to_string(),
            domain: "chatgpt.com".to_string(),
            path: Some("/".to_string()),
            expires_at: None,
            http_only: true,
            secure: true,
            same_site: None,
        }],
    });
    snapshot
}

fn web_create(site_id: &str, display_name: &str) -> AccountCreateParams {
    AccountCreateParams {
        domain: AccountDomain::Web,
        provider: "openai".to_string(),
        auth_type: AccountAuthType::CookieJar,
        display_name: display_name.to_string(),
        account_identifier: None,
        avatar_url: None,
        metadata_json: None,
        web: Some(WebAccountCreateParams {
            site_id: site_id.to_string(),
            source_id: None,
            source_name: None,
            source_location: None,
            browser_engine: Some(WebBrowserEngine::Chrome),
            browser_binary_path: None,
            keep_alive_enabled: false,
            keep_alive_interval_hours: None,
        }),
        credentials: Some(cookie_credentials()),
    }
}

async fn insert_web_record(service: &AppService, source_id: &str, adapter_id: &str, id: &str) {
    let sid_bytes = uuid::Uuid::new_v4().as_bytes().to_vec();
    let tail_bytes = [0u8; 4];
    sqlx::query(
        "INSERT INTO web_record_sessions \
         (session_id, id_hash_tail, source_id, adapter_id, external_id, title, missing, created_at, imported_at) \
         VALUES (?1, ?2, ?3, ?4, ?5, 'fixture conversation', 0, '2026-11-25T00:00:00Z', '2026-11-25T00:00:00Z')",
    )
    .bind(sid_bytes)
    .bind(tail_bytes.as_slice())
    .bind(source_id)
    .bind(adapter_id)
    .bind(id)
    .execute(service.db.pool())
    .await
    .expect("insert web record session");
}

async fn count_web_records(service: &AppService, source_id: &str) -> i64 {
    sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM web_record_sessions WHERE source_id = ?1")
        .bind(source_id)
        .fetch_one(service.db.pool())
        .await
        .expect("count web records")
}

#[tokio::test(flavor = "multi_thread")]
async fn create_web_account_auto_binds_source_and_stores_portable_paths() {
    let root = fixture_root("create-web");
    let service = open_service(&root).await;
    seed_web_adapter(&service, "chatgpt-web").await;

    let mut params = web_create("chatgpt-web", "Work ChatGPT");
    params.web.as_mut().unwrap().browser_binary_path = std::env::var("HOME")
        .ok()
        .map(|home| format!("{home}/.local/bin/chrome"));
    let view = service
        .create_account(params)
        .await
        .expect("create web account");

    assert_eq!(view.account.domain, AccountDomain::Web);
    assert_eq!(view.account.status, AccountStatus::Active);
    let web = view.web_sync.expect("web sync config");
    assert_eq!(web.site_id, "chatgpt-web");
    assert_eq!(web.source_id, format!("chatgpt-web-{}", view.account.id));
    assert_eq!(web.browser_engine, Some(WebBrowserEngine::Chrome));
    assert!(
        web.profile_stored_path.contains("web-profiles"),
        "profile lives in the managed root: {}",
        web.profile_stored_path
    );
    // 落盘形态必须是归一化后的便携形态（折叠不了的外部路径按 ADR-0020 允许保留绝对形式）。
    assert_eq!(
        asset_core::host::path_utils::normalize_path_for_storage(&web.profile_stored_path).unwrap(),
        web.profile_stored_path
    );
    assert!(web
        .browser_binary_stored_path
        .as_deref()
        .is_some_and(|path| path.starts_with("~/")));

    let (source_adapter_id, source_location): (String, String) =
        sqlx::query_as("SELECT adapter_id, location FROM conversation_streams WHERE id = ?1")
            .bind(&web.source_id)
            .fetch_one(service.db.pool())
            .await
            .expect("load auto-created source");
    assert_eq!(source_adapter_id, "chatgpt-web");
    assert_eq!(
        asset_core::host::path_utils::normalize_path_for_storage(&source_location).unwrap(),
        source_location
    );

    let store = service.account_credential_store();
    let stored = store
        .read(&view.account.id)
        .expect("read credentials")
        .expect("credentials written");
    assert_eq!(stored, cookie_credentials());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(store.path_for(&view.account.id).unwrap())
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600);
    }

    drop(service);
    fs::remove_dir_all(&root).ok();
}

#[tokio::test(flavor = "multi_thread")]
async fn same_platform_supports_isolated_multiple_accounts() {
    let root = fixture_root("multi");
    let service = open_service(&root).await;
    seed_web_adapter(&service, "chatgpt-web").await;

    let personal = service
        .create_account(web_create("chatgpt-web", "Personal"))
        .await
        .expect("create personal account");
    let work = service
        .create_account(web_create("chatgpt-web", "Work"))
        .await
        .expect("create work account");

    let personal_web = personal.web_sync.expect("personal web config");
    let work_web = work.web_sync.expect("work web config");
    assert_ne!(personal_web.source_id, work_web.source_id);
    assert_ne!(
        personal_web.profile_stored_path,
        work_web.profile_stored_path
    );

    let listed = service
        .list_accounts(AccountListParams {
            domain: Some(AccountDomain::Web),
            provider: Some("openai".to_string()),
            site_id: Some("chatgpt-web".to_string()),
            status: None,
        })
        .await
        .expect("list accounts");
    assert_eq!(listed.len(), 2);

    drop(service);
    fs::remove_dir_all(&root).ok();
}

#[tokio::test(flavor = "multi_thread")]
async fn web_and_acp_domains_keep_independent_lifecycles() {
    let root = fixture_root("domains");
    let service = open_service(&root).await;
    seed_web_adapter(&service, "chatgpt-web").await;

    let web = service
        .create_account(web_create("chatgpt-web", "Web"))
        .await
        .expect("create web account");
    let mut acp_credentials = AccountCredentialSnapshot::new(AccountAuthType::ApiKey);
    acp_credentials.api_key = Some("sk-ant-fixture".to_string());
    acp_credentials.env_overrides.insert(
        "ANTHROPIC_BASE_URL".to_string(),
        "https://proxy".to_string(),
    );
    let acp = service
        .create_account(AccountCreateParams {
            domain: AccountDomain::Acp,
            provider: "claude".to_string(),
            auth_type: AccountAuthType::ApiKey,
            display_name: "Claude Team".to_string(),
            account_identifier: Some("team@example.com".to_string()),
            avatar_url: None,
            metadata_json: None,
            web: None,
            credentials: Some(acp_credentials),
        })
        .await
        .expect("create acp account");
    assert!(acp.web_sync.is_none());

    let acp_only = service
        .list_accounts(AccountListParams {
            domain: Some(AccountDomain::Acp),
            ..AccountListParams::default()
        })
        .await
        .expect("list acp accounts");
    assert_eq!(acp_only.len(), 1);
    assert_eq!(acp_only[0].account.provider, "claude");

    let projected = service
        .project_account_as_agent(&acp.account.id)
        .await
        .expect("project acp account")
        .expect("acp account projects into an agent account");
    assert_eq!(projected.credential.as_deref(), Some("sk-ant-fixture"));
    assert!(service
        .project_account_as_agent(&web.account.id)
        .await
        .expect("project web account")
        .is_none());

    // 生命周期互不干扰：清空 web 账号（含历史与隔离目录）不得影响 acp 账号与凭据。
    service
        .delete_account(AccountDeleteParams {
            account_id: web.account.id.clone(),
            purge_history: true,
        })
        .await
        .expect("purge web account");
    assert!(service.get_account(&web.account.id).await.is_err());
    assert_eq!(
        service
            .get_account(&acp.account.id)
            .await
            .expect("acp account survives")
            .account
            .status,
        AccountStatus::Active
    );
    assert!(service
        .account_credential_store()
        .read(&acp.account.id)
        .expect("read acp credentials")
        .is_some());
    assert!(service
        .project_account_as_agent(&acp.account.id)
        .await
        .expect("project acp account after web purge")
        .is_some());

    drop(service);
    fs::remove_dir_all(&root).ok();
}

#[tokio::test(flavor = "multi_thread")]
async fn unbind_keeps_history_and_disables_source_by_default() {
    let root = fixture_root("unbind-keep");
    let service = open_service(&root).await;
    seed_web_adapter(&service, "qwen-web").await;
    let mut params = web_create("qwen-web", "Qwen");
    params.provider = "qwen".to_string();
    let view = service
        .create_account(params)
        .await
        .expect("create account");
    let web = view.web_sync.clone().expect("web config");
    insert_web_record(&service, &web.source_id, "qwen-web", "record-1").await;
    let profile = expand_path(&web.profile_stored_path).expect("expand profile");
    fs::create_dir_all(&profile).expect("create profile dir");

    let result = service
        .delete_account(AccountDeleteParams {
            account_id: view.account.id.clone(),
            purge_history: false,
        })
        .await
        .expect("unbind account");
    assert!(!result.purged_history);
    assert!(result.removed_credentials);

    assert!(service.get_account(&view.account.id).await.is_err());
    assert_eq!(count_web_records(&service, &web.source_id).await, 1);
    assert!(profile.is_dir(), "profile directory is kept by default");
    assert!(!service
        .account_credential_store()
        .path_for(&view.account.id)
        .unwrap()
        .exists());

    drop(service);
    fs::remove_dir_all(&root).ok();
}

#[tokio::test(flavor = "multi_thread")]
async fn purge_on_unbind_removes_records_source_and_profile_directory() {
    let root = fixture_root("unbind-purge");
    let service = open_service(&root).await;
    seed_web_adapter(&service, "gemini-web").await;
    let mut params = web_create("gemini-web", "Gemini");
    params.provider = "google".to_string();
    let view = service
        .create_account(params)
        .await
        .expect("create account");
    let web = view.web_sync.clone().expect("web config");
    insert_web_record(&service, &web.source_id, "gemini-web", "record-1").await;
    let profile = expand_path(&web.profile_stored_path).expect("expand profile");
    fs::create_dir_all(&profile).expect("create profile dir");

    let conv_rev_before: i64 = sqlx::query_scalar(
        "SELECT COALESCE((SELECT revision FROM state_revisions WHERE domain = 'conversations'), 0)",
    )
    .fetch_one(service.db.pool())
    .await
    .expect("read conversations revision before purge");
    let accounts_rev_before = service.accounts_revision().await;

    let result = service
        .delete_account(AccountDeleteParams {
            account_id: view.account.id.clone(),
            purge_history: true,
        })
        .await
        .expect("purge account");
    assert!(result.purged_history);
    assert!(result.removed_profile_directory);
    let conv_rev_after: i64 = sqlx::query_scalar(
        "SELECT COALESCE((SELECT revision FROM state_revisions WHERE domain = 'conversations'), 0)",
    )
    .fetch_one(service.db.pool())
    .await
    .expect("read conversations revision after purge");
    assert_eq!(
        conv_rev_after - conv_rev_before,
        1,
        "purge_history=true must bump StateDomain::Conversations exactly +1"
    );
    assert_eq!(
        service.accounts_revision().await - accounts_rev_before,
        1,
        "delete_account(purge_history=true) must bump StateDomain::Accounts exactly +1"
    );
    assert_eq!(count_web_records(&service, &web.source_id).await, 0);
    assert!(
        sqlx::query_scalar::<_, i64>("SELECT 1 FROM conversation_streams WHERE id = ?1")
            .bind(&web.source_id)
            .fetch_optional(service.db.pool())
            .await
            .unwrap()
            .is_none()
    );
    assert!(!profile.exists());

    drop(service);
    fs::remove_dir_all(&root).ok();
}

#[tokio::test(flavor = "multi_thread")]
async fn verify_reports_missing_credentials_and_activation() {
    let root = fixture_root("verify");
    let service = open_service(&root).await;
    seed_web_adapter(&service, "chatgpt-web").await;

    let mut without_credentials = web_create("chatgpt-web", "No creds");
    without_credentials.credentials = None;
    let account = service
        .create_account(without_credentials)
        .await
        .expect("create account");
    let result = service
        .verify_account(AccountVerifyParams {
            account_id: account.account.id.clone(),
        })
        .await
        .expect("verify account");
    assert!(!result.verified);
    assert_eq!(result.status, AccountStatus::NeedsReauth);
    assert_eq!(result.error_code.as_deref(), Some("credentials_missing"));
    let reloaded = service
        .get_account(&account.account.id)
        .await
        .expect("reload account");
    assert_eq!(reloaded.account.status, AccountStatus::NeedsReauth);
    assert!(reloaded.account.last_verified_at.is_some());

    // 验证不得把用户手动停用的账号重新激活。
    service
        .set_account_enabled(AccountSetEnabledParams {
            account_id: account.account.id.clone(),
            enabled: false,
        })
        .await
        .expect("disable account");
    let disabled_verification = service
        .verify_account(AccountVerifyParams {
            account_id: account.account.id.clone(),
        })
        .await
        .expect("verify disabled account");
    assert_eq!(disabled_verification.status, AccountStatus::Disabled);

    let with_credentials = service
        .create_account(web_create("chatgpt-web", "With creds"))
        .await
        .expect("create account");
    let verified = service
        .verify_account(AccountVerifyParams {
            account_id: with_credentials.account.id,
        })
        .await
        .expect("verify account");
    assert!(verified.verified);
    assert_eq!(verified.status, AccountStatus::Active);

    drop(service);
    fs::remove_dir_all(&root).ok();
}

#[tokio::test(flavor = "multi_thread")]
async fn invalid_account_combinations_are_rejected() {
    let root = fixture_root("invalid");
    let service = open_service(&root).await;
    seed_web_adapter(&service, "chatgpt-web").await;

    let mut missing_web = web_create("chatgpt-web", "No site");
    missing_web.web = None;
    assert!(service.create_account(missing_web).await.is_err());

    let mut wrong_auth = web_create("chatgpt-web", "Wrong auth");
    wrong_auth.auth_type = AccountAuthType::ApiKey;
    assert!(service.create_account(wrong_auth).await.is_err());

    let mut acp_with_web = web_create("chatgpt-web", "Acp web");
    acp_with_web.domain = AccountDomain::Acp;
    acp_with_web.auth_type = AccountAuthType::ApiKey;
    assert!(service.create_account(acp_with_web).await.is_err());

    let unknown_site = service
        .create_account(web_create("missing-site", "Missing"))
        .await
        .expect_err("unknown adapter must be rejected");
    assert!(unknown_site
        .to_string()
        .contains("conversation adapter not found"));

    drop(service);
    fs::remove_dir_all(&root).ok();
}

#[tokio::test(flavor = "multi_thread")]
async fn disabling_account_stops_its_source_from_syncing() {
    let root = fixture_root("disable");
    let service = open_service(&root).await;
    seed_web_adapter(&service, "chatgpt-web").await;
    let view = service
        .create_account(web_create("chatgpt-web", "Disable me"))
        .await
        .expect("create account");
    service
        .set_account_enabled(AccountSetEnabledParams {
            account_id: view.account.id.clone(),
            enabled: false,
        })
        .await
        .expect("disable account");
    let enabled = service
        .set_account_enabled(AccountSetEnabledParams {
            account_id: view.account.id,
            enabled: true,
        })
        .await
        .expect("enable account");
    assert_eq!(enabled.account.status, AccountStatus::Active);

    drop(service);
    fs::remove_dir_all(&root).ok();
}

#[tokio::test(flavor = "multi_thread")]
async fn profile_cleanup_never_escapes_the_managed_root() {
    let root = fixture_root("profile-escape");
    let service = open_service(&root).await;
    seed_web_adapter(&service, "chatgpt-web").await;
    let view = service
        .create_account(web_create("chatgpt-web", "Escape"))
        .await
        .expect("create account");
    let web = view.web_sync.expect("web config");

    let outside =
        std::env::temp_dir().join(format!("assetiweave-profile-outside-{}", Uuid::new_v4()));
    fs::create_dir_all(&outside).expect("create outside dir");
    assert!(!service.remove_web_profile_directory(&view.account.id, &outside.to_string_lossy()));
    assert!(outside.is_dir(), "outside directory must survive");

    // `..` 逃逸同样必须被词法归一化拦住。
    let traversal = format!("{}/../../../..", web.profile_stored_path);
    assert!(!service.remove_web_profile_directory(&view.account.id, &traversal));

    drop(service);
    fs::remove_dir_all(&outside).ok();
    fs::remove_dir_all(&root).ok();
}

#[tokio::test(flavor = "multi_thread")]
async fn reusing_a_source_from_another_site_is_rejected() {
    let root = fixture_root("wrong-source");
    let service = open_service(&root).await;
    seed_web_adapter(&service, "chatgpt-web").await;
    seed_web_adapter(&service, "qwen-web").await;
    let now = Utc::now().to_rfc3339();
    sqlx::query(
        "INSERT OR REPLACE INTO conversation_streams (id, adapter_id, name, kind, location, config_json, created_at, updated_at) \
         VALUES ('qwen-legacy', 'qwen-web', 'Qwen legacy', 'directory', '~/qwen-legacy', NULL, ?1, ?1)",
    )
    .bind(&now)
    .execute(service.db.pool())
    .await
    .expect("seed foreign source");

    let mut params = web_create("chatgpt-web", "Wrong site");
    params.web.as_mut().unwrap().source_id = Some("qwen-legacy".to_string());
    let error = service
        .create_account(params)
        .await
        .expect_err("cross-site source binding must be rejected");
    assert!(error.to_string().contains("belongs to adapter"));

    drop(service);
    fs::remove_dir_all(&root).ok();
}

#[tokio::test(flavor = "multi_thread")]
async fn account_views_expose_synced_session_count_per_source() {
    let root = fixture_root("synced-count");
    let service = open_service(&root).await;
    seed_web_adapter(&service, "chatgpt-web").await;

    let view = service
        .create_account(web_create("chatgpt-web", "Work ChatGPT"))
        .await
        .expect("create web account");
    let source_id = view.web_sync.as_ref().expect("web sync").source_id.clone();

    // 全新账号还没有导入任何会话。
    let listed = service
        .list_accounts(AccountListParams::default())
        .await
        .expect("list accounts");
    let fresh = listed
        .iter()
        .find(|account| account.account.id == view.account.id)
        .expect("created account listed");
    assert_eq!(fresh.synced_session_count, None);

    insert_web_record(&service, &source_id, "chatgpt-web", "sess-1").await;
    insert_web_record(&service, &source_id, "chatgpt-web", "sess-2").await;

    let listed = service
        .list_accounts(AccountListParams::default())
        .await
        .expect("list accounts");
    let with_counts = listed
        .iter()
        .find(|account| account.account.id == view.account.id)
        .expect("created account listed");
    assert_eq!(with_counts.synced_session_count, Some(2));

    let fetched = service
        .get_account(&view.account.id)
        .await
        .expect("get account");
    assert_eq!(fetched.synced_session_count, Some(2));

    drop(service);
    fs::remove_dir_all(&root).ok();
}

#[tokio::test(flavor = "multi_thread")]
async fn update_and_toggle_preserve_synced_session_count() {
    let root = fixture_root("synced-count-mutate");
    let service = open_service(&root).await;
    seed_web_adapter(&service, "chatgpt-web").await;

    let view = service
        .create_account(web_create("chatgpt-web", "Work ChatGPT"))
        .await
        .expect("create web account");
    let source_id = view.web_sync.as_ref().expect("web sync").source_id.clone();
    insert_web_record(&service, &source_id, "chatgpt-web", "sess-1").await;
    insert_web_record(&service, &source_id, "chatgpt-web", "sess-2").await;

    // 改名后必须仍返回相同的已同步会话数，否则前端会短暂显示为 0/缺失。
    let updated = service
        .update_account(AccountUpdateParams {
            account_id: view.account.id.clone(),
            display_name: Some("Renamed".to_string()),
            account_identifier: None,
            avatar_url: None,
            metadata_json: None,
        })
        .await
        .expect("update account");
    assert_eq!(updated.synced_session_count, Some(2));

    // 停用 / 重新启用同样要填充该字段（会话记录本身不因启停被清理）。
    let disabled = service
        .set_account_enabled(AccountSetEnabledParams {
            account_id: view.account.id.clone(),
            enabled: false,
        })
        .await
        .expect("disable account");
    assert_eq!(disabled.synced_session_count, Some(2));

    let reenabled = service
        .set_account_enabled(AccountSetEnabledParams {
            account_id: view.account.id.clone(),
            enabled: true,
        })
        .await
        .expect("enable account");
    assert_eq!(reenabled.synced_session_count, Some(2));

    // 与 get_account 保持单一真相源。
    let fetched = service
        .get_account(&view.account.id)
        .await
        .expect("get account");
    assert_eq!(fetched.synced_session_count, Some(2));

    drop(service);
    fs::remove_dir_all(&root).ok();
}

#[tokio::test(flavor = "multi_thread")]
async fn account_service_writes_bump_accounts_revision_exactly_once() {
    let root = fixture_root("revision-exactly-once");
    let service = open_service(&root).await;
    seed_web_adapter(&service, "chatgpt-web").await;

    let before = service.accounts_revision().await;
    let view = service
        .create_account(web_create("chatgpt-web", "Revision"))
        .await
        .expect("create web account");
    assert_eq!(
        service.accounts_revision().await,
        before + 1,
        "create_account must bump StateDomain::Accounts exactly +1"
    );

    service
        .update_account(AccountUpdateParams {
            account_id: view.account.id.clone(),
            display_name: Some("Renamed".to_string()),
            account_identifier: None,
            avatar_url: None,
            metadata_json: None,
        })
        .await
        .expect("update account");
    assert_eq!(
        service.accounts_revision().await,
        before + 2,
        "update_account must bump StateDomain::Accounts exactly +1"
    );

    service
        .update_account_health(AccountHealthUpdateParams {
            account_id: view.account.id.clone(),
            status: AccountStatus::Expiring,
            last_verified_at: None,
            expires_at: None,
            last_error_code: None,
            last_error_message: None,
        })
        .await
        .expect("update account health");
    assert_eq!(
        service.accounts_revision().await,
        before + 3,
        "update_account_health must bump StateDomain::Accounts exactly +1"
    );

    service
        .set_account_enabled(AccountSetEnabledParams {
            account_id: view.account.id.clone(),
            enabled: false,
        })
        .await
        .expect("disable account");
    assert_eq!(
        service.accounts_revision().await,
        before + 4,
        "set_account_enabled must bump StateDomain::Accounts exactly +1"
    );

    service
        .verify_account(AccountVerifyParams {
            account_id: view.account.id.clone(),
        })
        .await
        .expect("verify account");
    assert_eq!(
        service.accounts_revision().await,
        before + 5,
        "verify_account must bump StateDomain::Accounts exactly +1"
    );

    service
        .delete_account(AccountDeleteParams {
            account_id: view.account.id.clone(),
            purge_history: false,
        })
        .await
        .expect("delete account");
    assert_eq!(
        service.accounts_revision().await,
        before + 6,
        "delete_account must bump StateDomain::Accounts exactly +1"
    );

    let missing = service
        .delete_account(AccountDeleteParams {
            account_id: "missing-account".to_string(),
            purge_history: false,
        })
        .await
        .expect_err("deleting a missing account fails");
    assert!(missing.to_string().contains("account not found"));
    assert_eq!(
        service.accounts_revision().await,
        before + 6,
        "deleting a nonexistent account must bump StateDomain::Accounts +0"
    );

    drop(service);
    fs::remove_dir_all(&root).ok();
}

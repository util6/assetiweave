use assert_cmd::Command;
use asset_service::accounts::{
    AccountAuthType, AccountCreateParams, AccountCredentialSnapshot, AccountDomain,
    AccountSetEnabledParams, CredentialCookie, CredentialCookieJar, WebAccountCreateParams,
    WebBrowserEngine,
};
use asset_service::conversations::{
    ConversationAdapter, ConversationAdapterKind, ConversationAdapterTrustState,
    ConversationSourceKind,
};
use asset_service::AppService;
use asset_service::RuntimeRole;
use chrono::Utc;
use serde_json::Value;
use std::path::Path;

fn isolated_aiwc(home: &Path) -> Command {
    let mut command = Command::cargo_bin("aiwc").expect("aiwc binary is built");
    command
        .env("HOME", home)
        .env("ASSETIWEAVE_HOME", home)
        .env("ASSETIWEAVE_DB_PATH", home.join("app.db"));
    command
}

async fn seed_web_adapter(service: &AppService, adapter_id: &str) {
    let now = Utc::now().to_rfc3339();
    let adapter = ConversationAdapter {
        id: adapter_id.to_string(),
        name: format!("{adapter_id} adapter"),
        kind: ConversationAdapterKind::External,
        version: "1.0.0".to_string(),
        enabled: true,
        manifest_path: None,
        executable_path: None,
        content_hash: None,
        trusted_hash: None,
        trust_state: ConversationAdapterTrustState::Trusted,
        protocol_version: Some(1),
        capabilities: vec!["read_session".to_string(), "web_records".to_string()],
        input_kinds: vec![ConversationSourceKind::Directory],
        card_contract_version: None,
        card_kinds: Vec::new(),
        projection_version: Some(1),
        app_kind: None,
        created_at: now.clone(),
        updated_at: now,
    };
    asset_service::conversations::upsert_conversation_adapter_sqlx(service.pool(), &adapter)
        .await
        .expect("seed web adapter");
}

fn cookie_snapshot() -> AccountCredentialSnapshot {
    let mut snapshot = AccountCredentialSnapshot::new(AccountAuthType::CookieJar);
    snapshot.user_agent = Some("Mozilla/5.0 test".to_string());
    snapshot.cookie_jar = Some(CredentialCookieJar {
        cookies: vec![CredentialCookie {
            name: "__Secure-next-auth.session-token".to_string(),
            value: "secret-cookie-value-never-printed".to_string(),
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

struct SeededAccounts {
    web_valid_id: String,
    web_missing_creds_id: String,
    acp_valid_id: String,
    disabled_id: String,
}

async fn seed_test_accounts(home: &Path) -> SeededAccounts {
    let runtime = AppService::bootstrap_runtime(home.join("app.db"), RuntimeRole::Cli)
        .await
        .expect("bootstrap isolated runtime");
    let service = AppService::from_runtime(&runtime);
    seed_web_adapter(&service, "chatgpt-web").await;
    seed_web_adapter(&service, "qwen-web").await;

    let web_valid = service
        .accounts()
        .create_account(AccountCreateParams {
            domain: AccountDomain::Web,
            provider: "openai".to_string(),
            auth_type: AccountAuthType::CookieJar,
            display_name: "Work ChatGPT".to_string(),
            account_identifier: Some("alice@example.com".to_string()),
            avatar_url: None,
            metadata_json: None,
            web: Some(WebAccountCreateParams {
                site_id: "chatgpt-web".to_string(),
                source_id: None,
                source_name: None,
                source_location: None,
                browser_engine: Some(WebBrowserEngine::Chrome),
                browser_binary_path: None,
                keep_alive_enabled: false,
                keep_alive_interval_hours: None,
            }),
            credentials: Some(cookie_snapshot()),
        })
        .await
        .expect("create valid web account");

    let web_missing_creds = service
        .accounts()
        .create_account(AccountCreateParams {
            domain: AccountDomain::Web,
            provider: "qwen".to_string(),
            auth_type: AccountAuthType::CookieJar,
            display_name: "Qwen Needs Login".to_string(),
            account_identifier: Some("qwen-user@example.com".to_string()),
            avatar_url: None,
            metadata_json: None,
            web: Some(WebAccountCreateParams {
                site_id: "qwen-web".to_string(),
                source_id: None,
                source_name: None,
                source_location: None,
                browser_engine: Some(WebBrowserEngine::Chrome),
                browser_binary_path: None,
                keep_alive_enabled: false,
                keep_alive_interval_hours: None,
            }),
            credentials: None,
        })
        .await
        .expect("create web account without credentials");

    let mut acp_creds = AccountCredentialSnapshot::new(AccountAuthType::ApiKey);
    acp_creds.api_key = Some("sk-acp-secret-never-printed".to_string());
    let acp_valid = service
        .accounts()
        .create_account(AccountCreateParams {
            domain: AccountDomain::Acp,
            provider: "claude".to_string(),
            auth_type: AccountAuthType::ApiKey,
            display_name: "Claude ACP".to_string(),
            account_identifier: Some("team@example.com".to_string()),
            avatar_url: None,
            metadata_json: None,
            web: None,
            credentials: Some(acp_creds),
        })
        .await
        .expect("create valid acp account");

    let disabled = service
        .accounts()
        .create_account(AccountCreateParams {
            domain: AccountDomain::Acp,
            provider: "codex".to_string(),
            auth_type: AccountAuthType::ApiKey,
            display_name: "Disabled Codex".to_string(),
            account_identifier: Some("disabled@example.com".to_string()),
            avatar_url: None,
            metadata_json: None,
            web: None,
            credentials: Some({
                let mut creds = AccountCredentialSnapshot::new(AccountAuthType::ApiKey);
                creds.api_key = Some("sk-disabled".to_string());
                creds
            }),
        })
        .await
        .expect("create disabled account");
    service
        .accounts()
        .set_account_enabled(AccountSetEnabledParams {
            account_id: disabled.account.id.clone(),
            enabled: false,
        })
        .await
        .expect("disable account");

    SeededAccounts {
        web_valid_id: web_valid.account.id,
        web_missing_creds_id: web_missing_creds.account.id,
        acp_valid_id: acp_valid.account.id,
        disabled_id: disabled.account.id,
    }
}

#[test]
fn account_list_supports_empty_table_and_json_contract() {
    let temp = tempfile::tempdir().expect("tempdir");
    isolated_aiwc(temp.path())
        .args(["doctor", "--format", "json"])
        .assert()
        .success();

    let table_assert = isolated_aiwc(temp.path())
        .args(["account", "list"])
        .assert()
        .success();
    let table_stdout = String::from_utf8(table_assert.get_output().stdout.clone()).unwrap();
    assert!(
        table_stdout.contains("No accounts found."),
        "{table_stdout}"
    );

    let json_assert = isolated_aiwc(temp.path())
        .args(["account", "list", "--format", "json"])
        .assert()
        .success();
    let json_stdout = String::from_utf8(json_assert.get_output().stdout.clone()).unwrap();
    let json: Value = serde_json::from_str(&json_stdout).unwrap();
    assert_eq!(json["ok"], true);
    assert_eq!(json["data"], serde_json::json!([]));
}

#[test]
fn account_list_filters_by_domain_and_provider_in_table_and_json() {
    let temp = tempfile::tempdir().expect("tempdir");
    let rt = tokio::runtime::Runtime::new().unwrap();
    let seeded = rt.block_on(seed_test_accounts(temp.path()));

    // 1. Full list (table) shows all 4 accounts and never leaks secrets
    let all_table = isolated_aiwc(temp.path())
        .args(["account", "list"])
        .assert()
        .success();
    let table_out = String::from_utf8(all_table.get_output().stdout.clone()).unwrap();
    assert!(table_out.contains(&seeded.web_valid_id), "{table_out}");
    assert!(table_out.contains("alice@example.com"), "{table_out}");
    assert!(table_out.contains("openai (chatgpt-web)"), "{table_out}");
    assert!(table_out.contains("Total: 4 accounts"), "{table_out}");
    assert!(!table_out.contains("secret-cookie-value-never-printed"));
    assert!(!table_out.contains("sk-acp-secret-never-printed"));

    // 2. Filter by --domain web (json)
    let web_json_assert = isolated_aiwc(temp.path())
        .args(["account", "list", "--domain", "web", "--format", "json"])
        .assert()
        .success();
    let web_json: Value = serde_json::from_slice(&web_json_assert.get_output().stdout).unwrap();
    assert_eq!(web_json["ok"], true);
    let web_items = web_json["data"].as_array().unwrap();
    assert_eq!(web_items.len(), 2);
    assert!(web_items.iter().all(|item| item["domain"] == "web"));

    // 3. Filter by --domain acp --provider claude
    let acp_json_assert = isolated_aiwc(temp.path())
        .args([
            "acc",
            "ls",
            "--domain",
            "acp",
            "--provider",
            "claude",
            "--format",
            "json",
        ])
        .assert()
        .success();
    let acp_json: Value = serde_json::from_slice(&acp_json_assert.get_output().stdout).unwrap();
    assert_eq!(acp_json["ok"], true);
    let acp_items = acp_json["data"].as_array().unwrap();
    assert_eq!(acp_items.len(), 1);
    assert_eq!(acp_items[0]["id"], seeded.acp_valid_id);
    assert_eq!(acp_items[0]["provider"], "claude");
    assert_eq!(acp_items[0]["account_identifier"], "team@example.com");
    assert_eq!(acp_items[0]["status"], "active");

    // 4. Filter by --site and --status (including needs_reauth alias)
    let site_json_assert = isolated_aiwc(temp.path())
        .args([
            "account",
            "list",
            "--site",
            "chatgpt-web",
            "--status",
            "active",
            "--format",
            "json",
        ])
        .assert()
        .success();
    let site_json: Value = serde_json::from_slice(&site_json_assert.get_output().stdout).unwrap();
    let site_items = site_json["data"].as_array().unwrap();
    assert_eq!(site_items.len(), 1);
    assert_eq!(site_items[0]["id"], seeded.web_valid_id);
    assert_eq!(site_items[0]["site_id"], "chatgpt-web");

    let disabled_list_assert = isolated_aiwc(temp.path())
        .args([
            "account", "list", "--status", "disabled", "--format", "json",
        ])
        .assert()
        .success();
    let disabled_list_json: Value =
        serde_json::from_slice(&disabled_list_assert.get_output().stdout).unwrap();
    let disabled_items = disabled_list_json["data"].as_array().unwrap();
    assert_eq!(disabled_items.len(), 1);
    assert_eq!(disabled_items[0]["id"], seeded.disabled_id);

    // After verify fails due to missing credentials, --status needs_reauth matches it
    isolated_aiwc(temp.path())
        .args(["account", "verify", &seeded.web_missing_creds_id])
        .assert()
        .failure();

    let reauth_list_assert = isolated_aiwc(temp.path())
        .args([
            "account",
            "list",
            "--status",
            "needs_reauth",
            "--format",
            "json",
        ])
        .assert()
        .success();
    let reauth_list_json: Value =
        serde_json::from_slice(&reauth_list_assert.get_output().stdout).unwrap();
    let reauth_items = reauth_list_json["data"].as_array().unwrap();
    assert_eq!(reauth_items.len(), 1);
    assert_eq!(reauth_items[0]["id"], seeded.web_missing_creds_id);
}

#[test]
fn account_verify_returns_zero_for_valid_and_nonzero_for_missing_or_reauth() {
    let temp = tempfile::tempdir().expect("tempdir");
    let rt = tokio::runtime::Runtime::new().unwrap();
    let seeded = rt.block_on(seed_test_accounts(temp.path()));

    // 1. Valid account -> exit 0 + identity summary (JSON & Table)
    let valid_json_assert = isolated_aiwc(temp.path())
        .args([
            "account",
            "verify",
            &seeded.web_valid_id,
            "--format",
            "json",
        ])
        .assert()
        .success();
    let valid_json: Value = serde_json::from_slice(&valid_json_assert.get_output().stdout).unwrap();
    assert_eq!(valid_json["ok"], true);
    assert_eq!(valid_json["data"]["account_id"], seeded.web_valid_id);
    assert_eq!(valid_json["data"]["verified"], true);
    assert_eq!(valid_json["data"]["status"], "active");
    assert_eq!(valid_json["data"]["display_name"], "Work ChatGPT");
    assert_eq!(
        valid_json["data"]["account_identifier"],
        "alice@example.com"
    );
    assert!(valid_json["data"]["last_verified_at"].is_string());

    let valid_table_assert = isolated_aiwc(temp.path())
        .args(["account", "verify", &seeded.acp_valid_id])
        .assert()
        .success();
    let valid_table = String::from_utf8(valid_table_assert.get_output().stdout.clone()).unwrap();
    assert!(valid_table.contains("Claude ACP"), "{valid_table}");
    assert!(valid_table.contains("team@example.com"), "{valid_table}");
    assert!(valid_table.contains("active"), "{valid_table}");

    // 2. Missing credentials (needs_reauth) -> non-zero exit + clear diagnostic
    let reauth_json_assert = isolated_aiwc(temp.path())
        .args([
            "account",
            "verify",
            &seeded.web_missing_creds_id,
            "--format",
            "json",
        ])
        .assert()
        .failure();
    let reauth_json: Value =
        serde_json::from_slice(&reauth_json_assert.get_output().stdout).unwrap();
    assert_eq!(reauth_json["ok"], false);
    assert_eq!(reauth_json["error"]["code"], "ACCOUNT_NEEDS_REAUTH");
    assert_eq!(
        reauth_json["error"]["details"]["account_id"],
        seeded.web_missing_creds_id
    );
    assert_eq!(reauth_json["error"]["details"]["status"], "needs_reauth");
    assert_eq!(reauth_json["error"]["details"]["verified"], false);

    let reauth_table_assert = isolated_aiwc(temp.path())
        .args(["account", "verify", &seeded.web_missing_creds_id])
        .assert()
        .failure();
    let reauth_stdout = String::from_utf8(reauth_table_assert.get_output().stdout.clone()).unwrap();
    let reauth_stderr = String::from_utf8(reauth_table_assert.get_output().stderr.clone()).unwrap();
    assert!(reauth_stdout.contains("needs_reauth"), "{reauth_stdout}");
    assert!(
        reauth_stderr.contains("credentials_missing")
            || reauth_stderr.contains("verification failed"),
        "{reauth_stderr}"
    );

    // 3. Disabled account -> non-zero exit + ACCOUNT_DISABLED diagnostic
    let disabled_assert = isolated_aiwc(temp.path())
        .args(["account", "verify", &seeded.disabled_id, "--format", "json"])
        .assert()
        .failure();
    let disabled_json: Value =
        serde_json::from_slice(&disabled_assert.get_output().stdout).unwrap();
    assert_eq!(disabled_json["ok"], false);
    assert_eq!(disabled_json["error"]["code"], "ACCOUNT_DISABLED");

    // 4. Non-existent account -> non-zero exit + ACCOUNT_NOT_FOUND
    let missing_assert = isolated_aiwc(temp.path())
        .args([
            "account",
            "verify",
            "missing-account-id",
            "--format",
            "json",
        ])
        .assert()
        .failure();
    let missing_json: Value = serde_json::from_slice(&missing_assert.get_output().stdout).unwrap();
    assert_eq!(missing_json["ok"], false);
    assert_eq!(missing_json["error"]["code"], "ACCOUNT_NOT_FOUND");
    assert_eq!(missing_json["error"]["hint"], "run 'aiwc account list'");
}

#[test]
fn companion_bridge_account_verifies_without_cookie_file() {
    let temp = tempfile::tempdir().expect("tempdir");
    let rt = tokio::runtime::Runtime::new().unwrap();
    let account_id = rt.block_on(async {
        let runtime = AppService::bootstrap_runtime(temp.path().join("app.db"), RuntimeRole::Cli)
            .await
            .expect("bootstrap isolated runtime");
        let service = AppService::from_runtime(&runtime);
        seed_web_adapter(&service, "gemini-web").await;

        let created = service
            .accounts()
            .create_account(AccountCreateParams {
                domain: AccountDomain::Web,
                provider: "google".to_string(),
                auth_type: AccountAuthType::CompanionBridge,
                display_name: "Personal Gemini".to_string(),
                account_identifier: Some("alice@gmail.com".to_string()),
                avatar_url: None,
                metadata_json: None,
                web: Some(WebAccountCreateParams {
                    site_id: "gemini-web".to_string(),
                    source_id: None,
                    source_name: None,
                    source_location: None,
                    browser_engine: None,
                    browser_binary_path: None,
                    keep_alive_enabled: false,
                    keep_alive_interval_hours: None,
                }),
                credentials: None,
            })
            .await
            .expect("create companion_bridge account");
        created.account.id
    });

    let verify_table = isolated_aiwc(temp.path())
        .args(["account", "verify", &account_id])
        .assert()
        .success();
    let stdout = String::from_utf8(verify_table.get_output().stdout.clone()).unwrap();
    assert!(
        stdout.contains("Browser companion bridge configuration passed verification."),
        "{stdout}"
    );
}

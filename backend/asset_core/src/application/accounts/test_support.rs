#![allow(dead_code)]

use crate::backend::application::accounts::params::{AccountCreateParams, WebAccountCreateParams};
use crate::backend::application::AppService;
use crate::backend::domain::{
    provider_for_site_id, AccountAuthType, AccountCredentialSnapshot, AccountDomain,
    ConversationAdapter, ConversationAdapterKind, ConversationAdapterTrustState,
    ConversationSourceKind, CredentialCookie, CredentialCookieJar, WebBrowserEngine,
};
use crate::backend::infrastructure::browser_host::test_support::{
    installation, locked_executable, FakeBrowserHost, TestDir,
};
use crate::backend::infrastructure::browser_host::BrowserEngine;
use chrono::Utc;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use uuid::Uuid;

pub(crate) const TENANT: &str = "default";

pub(crate) fn fixture_root(label: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("assetiweave-web265-{label}-{}", Uuid::new_v4()));
    fs::create_dir_all(&dir).expect("create fixture root");
    dir
}

pub(crate) async fn open_service_with_fake_browser(
    root: &Path,
    host: Arc<FakeBrowserHost>,
    interactive_timeout: Option<Duration>,
) -> AppService {
    fs::create_dir_all(root).expect("create fixture root");
    AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open AppService")
        .with_browser_host_for_test(host, interactive_timeout)
}

pub(crate) fn default_fake_host() -> Arc<FakeBrowserHost> {
    FakeBrowserHost::new(vec![
        installation(BrowserEngine::Chrome),
        installation(BrowserEngine::Edge),
    ])
    .with_default_engine(BrowserEngine::Chrome)
}

pub(crate) fn locked_fake_host_with_exec(
    dir: &TestDir,
    engine: BrowserEngine,
) -> (Arc<FakeBrowserHost>, PathBuf) {
    let (_locked, exe_path) = locked_executable(dir, engine);
    let mut inst = installation(engine);
    inst.executable = exe_path.clone();
    let host = FakeBrowserHost::new(vec![inst]).with_default_engine(engine);
    (host, exe_path)
}

pub(crate) async fn seed_v2_site_adapter(
    service: &AppService,
    root: &Path,
    site_id: &str,
    modes: &[&str],
    plugin_js: &str,
) -> PathBuf {
    let adapter_dir = root.join("adapters").join(site_id);
    fs::create_dir_all(&adapter_dir).expect("create adapter dir");
    fs::write(adapter_dir.join("plugin.cjs"), plugin_js).expect("write plugin.cjs");
    let manifest_path = adapter_dir.join("conversation-adapter.json");
    fs::write(
        &manifest_path,
        serde_json::json!({
            "schema_version": 1,
            "id": site_id,
            "name": format!("{site_id} v2"),
            "version": "2.0.0",
            "protocol_version": 1,
            "runtime": { "type": "node", "entry": "plugin.cjs", "version": ">=20" },
            "capabilities": ["web_records", "read_session", "login", "whoami", "sync"],
            "input_kinds": ["directory"],
            "web_plugin_protocol": 2,
            "site_url": format!("https://{site_id}.example.com/"),
            "target_domains": [format!("{site_id}.example.com")],
            "web_modes": modes
        })
        .to_string(),
    )
    .expect("write conversation-adapter.json");

    let validation = crate::backend::infrastructure::conversations::validate_external_adapter(
        crate::backend::infrastructure::conversations::ExternalAdapterValidateParams {
            manifest_path: manifest_path.to_string_lossy().to_string(),
        },
    )
    .expect("validate v2 adapter manifest");

    let now = Utc::now().to_rfc3339();
    let adapter = ConversationAdapter {
        id: site_id.to_string(),
        name: format!("{site_id} v2"),
        kind: ConversationAdapterKind::External,
        version: "2.0.0".to_string(),
        enabled: true,
        manifest_path: Some(manifest_path.to_string_lossy().to_string()),
        executable_path: Some(validation.executable_path),
        content_hash: Some(validation.content_hash.clone()),
        trusted_hash: Some(validation.content_hash),
        trust_state: ConversationAdapterTrustState::Trusted,
        protocol_version: Some(1),
        capabilities: vec!["web_records".to_string(), "read_session".to_string()],
        input_kinds: vec![ConversationSourceKind::Directory],
        card_contract_version: None,
        card_kinds: Vec::new(),
        projection_version: Some(1),
        app_kind: None,
        created_at: now.clone(),
        updated_at: now,
    };
    crate::backend::store::upsert_conversation_adapter_sqlx(service.db.pool(), TENANT, &adapter)
        .await
        .expect("seed v2 adapter");
    // #346: participation is the `plugin_enablements` declaration. Fixtures install the
    // adapter directly, so they must also declare it enabled like a real install.
    service
        .declare_adapter_plugin_enabled(site_id)
        .await
        .expect("declare seeded web plugin enabled");
    adapter_dir
}

pub(crate) fn cookie_credentials(
    name: &str,
    value: &str,
    domain: &str,
) -> AccountCredentialSnapshot {
    let mut snapshot = AccountCredentialSnapshot::new(AccountAuthType::CookieJar);
    snapshot.user_agent = Some("Mozilla/5.0 Test".to_string());
    snapshot.cookie_jar = Some(CredentialCookieJar {
        cookies: vec![CredentialCookie {
            name: name.to_string(),
            value: value.to_string(),
            domain: domain.to_string(),
            path: Some("/".to_string()),
            expires_at: None,
            http_only: true,
            secure: true,
            same_site: None,
        }],
    });
    snapshot
}

pub(crate) async fn create_web_account(
    service: &AppService,
    site_id: &str,
    display_name: &str,
    engine: Option<WebBrowserEngine>,
    browser_binary_path: Option<String>,
    credentials: Option<AccountCredentialSnapshot>,
    keep_alive_enabled: bool,
) -> super::dto::AccountView {
    service
        .create_account(AccountCreateParams {
            domain: AccountDomain::Web,
            provider: provider_for_site_id(site_id),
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
                browser_engine: engine,
                browser_binary_path,
                keep_alive_enabled,
                keep_alive_interval_hours: None,
            }),
            credentials,
        })
        .await
        .expect("create web account")
}

pub(crate) async fn count_web_records(service: &AppService, source_id: &str) -> i64 {
    sqlx::query_scalar::<_, i64>(
        "SELECT COUNT(*) FROM web_record_sessions WHERE tenant_id = ?1 AND source_id = ?2",
    )
    .bind(TENANT)
    .bind(source_id)
    .fetch_one(service.db.pool())
    .await
    .expect("count web records")
}

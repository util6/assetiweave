use super::super::params::AccountListParams;
use super::*;
use crate::backend::domain::{
    ConversationAdapter, ConversationAdapterKind, ConversationAdapterTrustState,
    ConversationSource, ConversationSourceKind,
};
use crate::backend::infrastructure::path_utils::expand_path;
use sqlx::AssertSqlSafe;
use std::fs;
use std::path::{Path, PathBuf};

const TENANT: &str = "default";

fn fixture_root(label: &str) -> PathBuf {
    std::env::temp_dir().join(format!(
        "assetiweave-adoption-{label}-{}",
        uuid::Uuid::new_v4()
    ))
}

async fn open_service(root: &Path) -> AppService {
    fs::create_dir_all(root).expect("create fixture root");
    AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open application service")
}

async fn seed_adapter(service: &AppService, adapter_id: &str, capabilities: &[&str]) {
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
        capabilities: capabilities.iter().map(|value| value.to_string()).collect(),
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
        .expect("seed adapter");
}

async fn seed_source(
    service: &AppService,
    source_id: &str,
    adapter_id: &str,
    location: &str,
    enabled: bool,
) {
    let now = Utc::now().to_rfc3339();
    let source = ConversationSource {
        id: source_id.to_string(),
        adapter_id: adapter_id.to_string(),
        name: format!("{adapter_id} legacy"),
        kind: ConversationSourceKind::Directory,
        location: location.to_string(),
        config_json: None,
        enabled,
        last_synced_at: Some("2026-11-01T00:00:00Z".to_string()),
        last_sync_status: Some("completed".to_string()),
        created_at: now.clone(),
        updated_at: now,
    };
    crate::backend::store::upsert_conversation_source_sqlx(service.db.pool(), TENANT, &source)
        .await
        .expect("seed conversation source");
}

async fn insert_web_record(service: &AppService, source_id: &str, adapter_id: &str, id: &str) {
    sqlx::query(AssertSqlSafe(
        "INSERT INTO web_record_sessions (\
            tenant_id, id, source_id, adapter_id, external_id, title, missing, created_at, imported_at\
         ) VALUES (?1, ?2, ?3, ?4, ?2, 'legacy conversation', 0, ?5, ?5)"
            .to_string(),
    ))
    .bind(TENANT)
    .bind(id)
    .bind(source_id)
    .bind(adapter_id)
    .bind("2026-11-01T00:00:00Z")
    .execute(service.db.pool())
    .await
    .expect("insert web record");
}

async fn count_web_records(service: &AppService, source_id: &str) -> i64 {
    sqlx::query_scalar::<_, i64>(
        "SELECT COUNT(*) FROM web_record_sessions WHERE tenant_id = ?1 AND source_id = ?2",
    )
    .bind(TENANT)
    .bind(source_id)
    .fetch_one(service.db.pool())
    .await
    .expect("count web records")
}

#[tokio::test(flavor = "multi_thread")]
async fn startup_adopts_legacy_web_sources_idempotently_without_touching_records() {
    let root = fixture_root("idempotent");
    let db_path = root.join("app.db");
    let service = open_service(&root).await;
    seed_adapter(&service, "chatgpt-web", &["read_session", "web_records"]).await;
    let location = root.join("legacy-chatgpt");
    seed_source(
        &service,
        "legacy-chatgpt-source",
        "chatgpt-web",
        &location.to_string_lossy(),
        true,
    )
    .await;
    insert_web_record(&service, "legacy-chatgpt-source", "chatgpt-web", "record-1").await;
    insert_web_record(&service, "legacy-chatgpt-source", "chatgpt-web", "record-2").await;
    drop(service);

    let reopened = AppService::open_with_db_path(db_path.clone())
        .await
        .expect("reopen service");
    let accounts = reopened
        .list_accounts(AccountListParams::default())
        .await
        .expect("list accounts");
    assert_eq!(accounts.len(), 1, "legacy source becomes one web account");
    let account = &accounts[0];
    assert_eq!(account.account.domain, AccountDomain::Web);
    assert_eq!(account.account.provider, "openai");
    assert_eq!(account.account.status, AccountStatus::NeedsReauth);
    assert!(account
        .account
        .metadata_json
        .as_deref()
        .is_some_and(|value| value.contains("legacy-chatgpt-source")));
    let web = account.web_sync.as_ref().expect("web sync config");
    assert_eq!(web.site_id, "chatgpt-web");
    assert_eq!(web.source_id, "legacy-chatgpt-source");
    assert_eq!(
        crate::backend::infrastructure::path_utils::normalize_path_for_storage(
            &web.profile_stored_path
        )
        .unwrap(),
        web.profile_stored_path
    );
    assert_eq!(
        count_web_records(&reopened, "legacy-chatgpt-source").await,
        2
    );
    drop(reopened);

    // 第二次启动必须零新增、零重复导入。
    let third = AppService::open_with_db_path(db_path)
        .await
        .expect("reopen service again");
    assert_eq!(
        third
            .list_accounts(AccountListParams::default())
            .await
            .expect("list accounts")
            .len(),
        1
    );
    assert_eq!(count_web_records(&third, "legacy-chatgpt-source").await, 2);
    let source = crate::backend::store::load_conversation_source_sqlx(
        third.db.pool(),
        TENANT,
        "legacy-chatgpt-source",
    )
    .await
    .unwrap()
    .expect("source still present");
    assert!(source.enabled);

    drop(third);
    fs::remove_dir_all(&root).ok();
}

#[tokio::test(flavor = "multi_thread")]
async fn legacy_probe_credentials_are_imported_into_the_credential_store() {
    let root = fixture_root("credentials");
    let db_path = root.join("app.db");
    let service = open_service(&root).await;
    seed_adapter(&service, "chatgpt-web", &["read_session", "web_records"]).await;
    let location = root.join("legacy-chatgpt");
    fs::create_dir_all(location.join("requests")).expect("create legacy probe dir");
    fs::write(
        location.join("requests").join("auth-probe.json"),
        serde_json::json!({
            "method": "GET",
            "url": "https://chatgpt.com",
            "headers": {
                "Cookie": "__Secure-next-auth.session-token=legacy-token; oai-did=device-1",
                "User-Agent": "Mozilla/5.0 legacy"
            }
        })
        .to_string(),
    )
    .expect("write legacy probe");
    seed_source(
        &service,
        "legacy-chatgpt-source",
        "chatgpt-web",
        &location.to_string_lossy(),
        true,
    )
    .await;
    drop(service);

    let reopened = AppService::open_with_db_path(db_path)
        .await
        .expect("reopen");
    let accounts = reopened
        .list_accounts(AccountListParams::default())
        .await
        .unwrap();
    let account = &accounts[0].account;
    let snapshot = reopened
        .account_credential_store()
        .read(&account.id)
        .expect("read credentials")
        .expect("legacy probe adopted");
    assert_eq!(snapshot.auth_type, AccountAuthType::CookieJar);
    assert_eq!(snapshot.user_agent.as_deref(), Some("Mozilla/5.0 legacy"));
    let cookies = snapshot.cookie_jar.expect("cookie jar").cookies;
    assert_eq!(cookies.len(), 2);
    assert_eq!(cookies[0].name, "__Secure-next-auth.session-token");
    assert_eq!(cookies[0].value, "legacy-token");

    drop(reopened);
    fs::remove_dir_all(&root).ok();
}

#[tokio::test(flavor = "multi_thread")]
async fn disabled_and_non_web_sources_are_not_adopted() {
    let root = fixture_root("skip");
    let db_path = root.join("app.db");
    let service = open_service(&root).await;
    seed_adapter(&service, "chatgpt-web", &["read_session", "web_records"]).await;
    seed_adapter(&service, "codex", &["read_session"]).await;
    seed_source(
        &service,
        "disabled-web",
        "chatgpt-web",
        "~/disabled-web",
        false,
    )
    .await;
    seed_source(&service, "codex-source", "codex", "~/codex", true).await;
    drop(service);

    let reopened = AppService::open_with_db_path(db_path)
        .await
        .expect("reopen");
    assert!(reopened
        .list_accounts(AccountListParams::default())
        .await
        .unwrap()
        .is_empty());

    drop(reopened);
    fs::remove_dir_all(&root).ok();
}

#[tokio::test(flavor = "multi_thread")]
async fn adopted_profile_directory_lives_under_the_managed_root() {
    let root = fixture_root("profile-root");
    let db_path = root.join("app.db");
    let service = open_service(&root).await;
    seed_adapter(&service, "gemini-web", &["web_records"]).await;
    seed_source(
        &service,
        "legacy-gemini",
        "gemini-web",
        "~/legacy-gemini",
        true,
    )
    .await;
    drop(service);

    let reopened = AppService::open_with_db_path(db_path)
        .await
        .expect("reopen");
    let accounts = reopened
        .list_accounts(AccountListParams::default())
        .await
        .unwrap();
    let web = accounts[0].web_sync.as_ref().unwrap();
    let profile = expand_path(&web.profile_stored_path).expect("expand profile");
    let managed_root = &reopened.runtime.config().web_profiles_root;
    assert!(profile.starts_with(managed_root));
    assert!(profile.ends_with(&accounts[0].account.id));

    drop(reopened);
    fs::remove_dir_all(&root).ok();
}

#[test]
fn legacy_probe_parser_is_defensive() {
    assert!(parse_legacy_probe("not-json").is_none());
    assert!(parse_legacy_probe(r#"{"headers":{}}"#).is_none());
    assert!(parse_legacy_probe(r#"{"headers":{"Cookie":""}}"#).is_none());
    let snapshot =
        parse_legacy_probe(r#"{"headers":{"cookie":"a=1; broken; b=2","user-agent":"UA"}}"#)
            .expect("parsed");
    assert_eq!(snapshot.user_agent.as_deref(), Some("UA"));
    let cookies = snapshot.cookie_jar.unwrap().cookies;
    assert_eq!(cookies.len(), 2);
    assert_eq!(cookies[1].name, "b");
}

#[test]
fn legacy_account_ids_are_stable_and_path_safe() {
    let first = legacy_account_id("legacy-chatgpt-source");
    let second = legacy_account_id("legacy-chatgpt-source");
    assert_eq!(first, second);
    assert_ne!(first, legacy_account_id("another-source"));
    assert!(first.starts_with("legacy-web-"));
    assert!(first
        .chars()
        .all(|ch| ch.is_ascii_alphanumeric() || ch == '-'));
}

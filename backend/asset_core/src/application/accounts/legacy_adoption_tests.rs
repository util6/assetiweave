// #410 已关闭启动期自动纳管，以免把 14 位迁移清理掉的空邮箱僵尸网页账号壳重新复活；
// 以下测试直接调用 `adopt_legacy_web_sources()` 验证其幂等性与凭据迁入行为，直至 #413 退役。

use super::super::params::AccountListParams;
use super::*;
use crate::backend::domain::{
    ConversationAdapter, ConversationAdapterKind, ConversationAdapterTrustState,
    ConversationSourceKind, ConversationStream,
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
    seed_adapter_in(service, TENANT, adapter_id, capabilities).await;
}

async fn seed_adapter_in(
    service: &AppService,
    tenant_id: &str,
    adapter_id: &str,
    capabilities: &[&str],
) {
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
    crate::backend::store::upsert_conversation_adapter_sqlx(service.db.pool(), tenant_id, &adapter)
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
    seed_source_in(service, TENANT, source_id, adapter_id, location, enabled).await;
}

async fn seed_source_in(
    service: &AppService,
    tenant_id: &str,
    source_id: &str,
    adapter_id: &str,
    location: &str,
    _enabled: bool,
) {
    let now = Utc::now().to_rfc3339();
    let source = ConversationStream {
        id: source_id.to_string(),
        adapter_id: adapter_id.to_string(),
        name: format!("{adapter_id} legacy"),
        kind: ConversationSourceKind::Directory,
        location: location.to_string(),
        config_json: None,
        created_at: now.clone(),
        updated_at: now,
    };
    crate::backend::store::upsert_conversation_stream_sqlx(service.db.pool(), tenant_id, &source)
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
    reopened
        .adopt_legacy_web_sources()
        .await
        .expect("adopt legacy web sources");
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

    // 第二次调用必须零新增、零重复导入。
    let third = AppService::open_with_db_path(db_path)
        .await
        .expect("reopen service again");
    assert_eq!(
        third
            .adopt_legacy_web_sources()
            .await
            .expect("adopt legacy web sources again"),
        0
    );
    assert_eq!(
        third
            .list_accounts(AccountListParams::default())
            .await
            .expect("list accounts")
            .len(),
        1
    );
    assert_eq!(count_web_records(&third, "legacy-chatgpt-source").await, 2);
    let _source = crate::backend::store::load_conversation_stream_sqlx(
        third.db.pool(),
        TENANT,
        "legacy-chatgpt-source",
    )
    .await
    .unwrap()
    .expect("source still present");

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
    reopened
        .adopt_legacy_web_sources()
        .await
        .expect("adopt legacy web sources");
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
async fn non_web_sources_are_not_adopted() {
    let root = fixture_root("skip");
    let db_path = root.join("app.db");
    let service = open_service(&root).await;
    seed_adapter(&service, "codex", &["read_session"]).await;
    seed_source(&service, "codex-source", "codex", "~/codex", true).await;
    drop(service);

    let reopened = AppService::open_with_db_path(db_path)
        .await
        .expect("reopen");
    assert_eq!(
        reopened
            .adopt_legacy_web_sources()
            .await
            .expect("adopt legacy web sources"),
        0
    );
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
    reopened
        .adopt_legacy_web_sources()
        .await
        .expect("adopt legacy web sources");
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

#[tokio::test(flavor = "multi_thread")]
async fn harvester_only_third_party_source_is_adopted_without_conversation_adapter_manifest() {
    let root = fixture_root("harvester-only");
    let db_path = root.join("app.db");
    let service = open_service(&root).await;

    // 旧版第三方网页来源只带 harvester.json，没有 conversation-adapter.json，
    // 甚至没有注册过的适配器行——纳管路径必须靠 `-web` 后缀语义兜住。
    let location = root.join("thirdparty-web");
    fs::create_dir_all(&location).expect("create legacy dir");
    let harvester = serde_json::json!({
        "schema_version": 1,
        "id": "thirdparty-web-harvester",
        "entrypoint": ["harvest.cjs"]
    })
    .to_string();
    fs::write(location.join("harvester.json"), &harvester).expect("write harvester.json");
    fs::write(
        location.join("harvest.cjs"),
        r#"// third-party legacy harvester placeholder
"#,
    )
    .expect("write harvest.cjs");
    seed_source(
        &service,
        "thirdparty-web-source",
        "thirdparty-web",
        &location.to_string_lossy(),
        true,
    )
    .await;
    drop(service);

    let reopened = AppService::open_with_db_path(db_path)
        .await
        .expect("reopen");
    reopened
        .adopt_legacy_web_sources()
        .await
        .expect("adopt legacy web sources");
    let accounts = reopened
        .list_accounts(AccountListParams::default())
        .await
        .expect("list accounts");
    assert_eq!(
        accounts.len(),
        1,
        "harvester.json-only web source must still be adopted"
    );
    let account = &accounts[0];
    assert_eq!(account.account.domain, AccountDomain::Web);
    assert_eq!(account.account.status, AccountStatus::NeedsReauth);
    assert_eq!(account.account.provider, "thirdparty-web");
    let web = account.web_sync.as_ref().expect("web sync config");
    assert_eq!(web.site_id, "thirdparty-web");
    assert_eq!(web.source_id, "thirdparty-web-source");
    assert_eq!(
        web.last_synced_at, None,
        "the sync watermark now lives in conversation_sync_cursors, not the stream"
    );
    assert!(
        !location.join("conversation-adapter.json").exists(),
        "fixture must stay manifest-free to keep the regression meaningful"
    );
    assert_eq!(
        fs::read_to_string(location.join("harvester.json")).unwrap(),
        harvester,
        "adoption must not rewrite the legacy harvester manifest"
    );

    drop(reopened);
    fs::remove_dir_all(&root).ok();
}

#[tokio::test(flavor = "multi_thread")]
async fn legacy_adoption_lands_accounts_inside_non_default_tenant_only() {
    let root = fixture_root("tenant-scope");
    let db_path = root.join("app.db");
    let service = open_service(&root).await;

    let principal_id = service.request_context().principal.id.clone();
    let tenant = crate::backend::store::create_local_tenant_sqlx(
        service.db.pool(),
        &principal_id,
        "Team B",
        Some("team-b"),
    )
    .await
    .expect("create team-b tenant");
    assert_eq!(tenant.id, "team-b");

    let location = root.join("legacy-gemini");
    seed_adapter_in(&service, "team-b", "gemini-web", &["web_records"]).await;
    seed_source_in(
        &service,
        "team-b",
        "team-b-gemini-source",
        "gemini-web",
        &location.to_string_lossy(),
        true,
    )
    .await;
    // 默认租户里也放一个来源，验证租户隔离：默认租户纳管不应看到 team-b 的来源。
    let default_location = root.join("default-chatgpt");
    seed_adapter(&service, "chatgpt-web", &["web_records"]).await;
    seed_source(
        &service,
        "default-chatgpt-source",
        "chatgpt-web",
        &default_location.to_string_lossy(),
        true,
    )
    .await;

    let team_service = service.for_tenant("team-b").await.expect("switch tenant");
    let adopted = team_service
        .adopt_legacy_web_sources()
        .await
        .expect("adopt in team-b");
    assert_eq!(adopted, 1, "only the team-b source is visible in team-b");

    let team_accounts = team_service
        .list_accounts(AccountListParams::default())
        .await
        .expect("list team-b accounts");
    assert_eq!(team_accounts.len(), 1);
    assert_eq!(team_accounts[0].account.provider, "google");
    let web = team_accounts[0].web_sync.as_ref().expect("web sync config");
    assert_eq!(web.site_id, "gemini-web");
    assert_eq!(web.source_id, "team-b-gemini-source");
    let profile = expand_path(&web.profile_stored_path).expect("expand profile");
    assert!(profile.starts_with(&team_service.runtime.config().web_profiles_root));

    // 幂等：同一租户再次纳管零新增。
    assert_eq!(
        team_service
            .adopt_legacy_web_sources()
            .await
            .expect("idempotent adopt"),
        0
    );

    // 默认租户只应纳管自己的来源，且看不到 team-b 的账号。
    let default_service = service.for_tenant("default").await.expect("default tenant");
    assert_eq!(
        default_service
            .adopt_legacy_web_sources()
            .await
            .expect("adopt in default"),
        1
    );
    let default_accounts = default_service
        .list_accounts(AccountListParams::default())
        .await
        .expect("list default accounts");
    assert_eq!(default_accounts.len(), 1);
    assert_eq!(
        default_accounts[0].web_sync.as_ref().unwrap().source_id,
        "default-chatgpt-source"
    );
    let team_ids: Vec<String> = team_accounts
        .iter()
        .map(|view| view.account.id.clone())
        .collect();
    assert!(
        !default_accounts
            .iter()
            .any(|view| team_ids.contains(&view.account.id)),
        "tenant accounts must never leak into the default tenant"
    );

    // 重开服务后按租户重放仍幂等。
    drop(default_service);
    drop(team_service);
    drop(service);
    let reopened = AppService::open_with_db_path(db_path)
        .await
        .expect("reopen");
    assert_eq!(
        reopened
            .for_tenant("team-b")
            .await
            .expect("switch tenant")
            .adopt_legacy_web_sources()
            .await
            .expect("replay adopt"),
        0
    );

    drop(reopened);
    fs::remove_dir_all(&root).ok();
}

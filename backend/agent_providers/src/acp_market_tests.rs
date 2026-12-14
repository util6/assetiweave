use std::collections::HashMap;

use agent_contracts::DriverKind;
use chrono::{DateTime, Utc};
use plugin_manager::UpdateStatus;

use super::*;
use crate::domain::{ProviderRuntimeRecord, RuntimeForm, RuntimeSource};
use crate::test_support::{
    unreachable_registry_url, MockRegistryReply, MockRegistryServer, TestService,
};

fn now() -> DateTime<Utc> {
    Utc::now()
}

fn registry_fixture() -> String {
    r#"{
      "version": "1.0.0",
      "agents": [
        {"id":"codex-acp","name":"Codex","version":"2.12.1","description":"ACP wrapper for Codex",
         "distribution":{"npx":{"package":"@agentclientprotocol/codex-acp@2.12.1"}}},
        {"id":"gemini","name":"Gemini CLI","version":"0.71.1","description":"Google's AI coding agent",
         "distribution":{"npx":{"package":"@google/gemini-cli@0.71.1","args":["--acp"]}}},
        {"id":"github-copilot-cli","name":"GitHub Copilot","version":"1.0.116","description":"copilot agent",
         "distribution":{"npx":{"package":"@github/copilot@1.0.116","args":["--acp"]}}},
        {"id":"kiro","name":"Kiro CLI","version":"3.6.2","description":"kiro agent",
         "distribution":{"binary":{"darwin-aarch64":{"archive":"https://x/k.tar.gz","cmd":"./kiro"}}}},
        {"id":"opencode","name":"OpenCode","version":"2.4.2","description":"opencode agent",
         "distribution":{"binary":{"darwin-aarch64":{"archive":"https://x/o.zip","cmd":"./opencode"}}}}
      ]
    }"#
    .to_string()
}

fn runtime(driver: DriverKind, version: &str) -> ProviderRuntimeRecord {
    ProviderRuntimeRecord {
        driver,
        source: RuntimeSource::Managed,
        form: None,
        binary_path: None,
        managed_dir: None,
        version: Some(version.to_string()),
        launch_args: Vec::new(),
        env: Default::default(),
        updated_at: now(),
    }
}

fn installed_map(entries: &[(DriverKind, &str)]) -> HashMap<DriverKind, ProviderRuntimeRecord> {
    entries
        .iter()
        .map(|(driver, version)| (driver.clone(), runtime(driver.clone(), version)))
        .collect()
}

fn snapshot(bytes: &str) -> AcpRegistrySnapshot {
    parse_snapshot(bytes.as_bytes()).expect("valid snapshot")
}

#[test]
fn synthesizes_the_five_core_engines_first_then_the_registry_in_order() {
    let snapshot = snapshot(ACP_MARKET_BUILTIN);
    // Expected registry order is derived from the snapshot itself (structural,
    // not a pinned id list): the shipped catalog is a live upstream snapshot
    // whose membership drifts, so only the *ordering* invariant is asserted.
    let expected_registry: Vec<String> = snapshot
        .agents
        .iter()
        .filter(|agent| first_class_driver_for_registry_id(&agent.id).is_none())
        .map(|agent| agent.id.clone())
        .collect();
    let catalog = synthesize(
        snapshot,
        AcpMarketSourceState::Remote,
        now(),
        None,
        &HashMap::new(),
    );
    let ids: Vec<String> = catalog
        .entries
        .iter()
        .map(|entry| entry.id.clone())
        .collect();

    // The five first-party engines lead the catalog in a fixed order, whether or
    // not the registry published anything for them.
    assert_eq!(
        &ids[..CORE_ENGINE_IDS.len()],
        CORE_ENGINE_IDS.as_slice(),
        "core engines lead in fixed order"
    );
    assert_eq!(
        &ids[CORE_ENGINE_IDS.len()..],
        expected_registry.as_slice(),
        "registry order preserved after the core block"
    );
    assert!(
        expected_registry.len() >= 40,
        "official snapshot carries the long tail"
    );

    // Wrapper aliases never survive as their own card.
    for alias in [
        "codex-acp",
        "claude-acp",
        "antigravity-acp",
        "opencode-v2",
        "codebuddy-code",
    ] {
        assert!(
            !ids.iter().any(|id| id == alias),
            "{alias} folds into its core engine"
        );
    }
    // Exactly one OpenCode card, however many aliases the registry shipped.
    assert_eq!(ids.iter().filter(|id| *id == "opencode").count(), 1);
    assert!(!catalog.is_empty());
}

#[test]
fn core_engine_entries_are_partitioned_and_carry_managed_metadata() {
    let catalog = synthesize(
        snapshot(ACP_MARKET_BUILTIN),
        AcpMarketSourceState::Remote,
        now(),
        None,
        &HashMap::new(),
    );
    let find = |id: &str| {
        catalog
            .entries
            .iter()
            .find(|entry| entry.id == id)
            .unwrap_or_else(|| panic!("{id} entry"))
    };

    for id in CORE_ENGINE_IDS {
        let entry = find(id);
        assert_eq!(entry.catalog_tier, AcpCatalogTier::FirstClass, "{id} tier");
        assert!(
            entry.builtin_driver.is_some(),
            "{id} names its built-in driver"
        );
        assert!(
            !entry.name.trim().is_empty() && !entry.description.trim().is_empty(),
            "{id} is always presentable"
        );
    }

    // Managed delivery only for the two ACP engines the app owns.
    for (id, driver, managed, guide) in [
        (
            "codex",
            DriverKind::Codex,
            false,
            Some("https://developers.openai.com/codex/cli"),
        ),
        (
            "claude",
            DriverKind::Claude,
            false,
            Some("https://docs.claude.com/en/docs/claude-code/setup"),
        ),
        (
            "antigravity",
            DriverKind::Antigravity,
            false,
            Some("https://antigravity.google/"),
        ),
        ("opencode", DriverKind::OpenCode, true, None),
        ("codebuddy", DriverKind::CodeBuddy, true, None),
    ] {
        let entry = find(id);
        assert_eq!(entry.builtin_driver, Some(driver), "{id} driver");
        assert_eq!(entry.managed_install_supported, managed, "{id} managed");
        assert_eq!(entry.install_guide_url.as_deref(), guide, "{id} guide");
    }

    // Every other entry is a plain registry card.
    for entry in catalog
        .entries
        .iter()
        .filter(|entry| !CORE_ENGINE_IDS.contains(&entry.id.as_str()))
    {
        assert_eq!(entry.catalog_tier, AcpCatalogTier::Registry);
        assert_eq!(entry.builtin_driver, None);
        assert_eq!(entry.install_guide_url, None);
    }
}

#[test]
fn core_engines_are_synthesized_even_when_the_registry_omits_them() {
    let json = r#"{"agents":[
      {"id":"kiro","name":"Kiro CLI","version":"3.6.2","description":"kiro agent",
       "distribution":{"npx":{"package":"kiro@3.6.2"}}}
    ]}"#;
    let catalog = synthesize(
        snapshot(json),
        AcpMarketSourceState::Remote,
        now(),
        None,
        &HashMap::new(),
    );
    assert_eq!(catalog.entries.len(), CORE_ENGINE_IDS.len() + 1);
    for id in CORE_ENGINE_IDS {
        let entry = catalog
            .entries
            .iter()
            .find(|entry| entry.id == id)
            .unwrap_or_else(|| panic!("{id} is synthesized"));
        assert_eq!(entry.catalog_tier, AcpCatalogTier::FirstClass);
        assert!(
            entry.distributions.is_empty(),
            "{id} declares no distribution without a registry entry"
        );
        assert!(!entry.installed && !entry.managed);
        assert!(entry.update.is_none());
    }
}

#[test]
fn codebuddy_code_aligns_to_the_codebuddy_driver() {
    assert_eq!(
        first_class_driver_for_registry_id("codebuddy-code"),
        Some(DriverKind::CodeBuddy)
    );
    assert_eq!(
        runtime_driver_for_agent("codebuddy-code"),
        DriverKind::CodeBuddy
    );
    assert_eq!(runtime_driver_for_agent("codebuddy"), DriverKind::CodeBuddy);
    assert_eq!(
        runtime_driver_for_agent("opencode-v2"),
        DriverKind::OpenCode
    );
    // Unrelated ids keep their own runtime family (this is not fuzzy matching).
    assert_eq!(
        runtime_driver_for_agent("kiro"),
        DriverKind::Custom("kiro".to_string())
    );

    let json = r#"{"agents":[
      {"id":"codebuddy-code","name":"CodeBuddy","version":"1.4.0","description":"codebuddy",
       "distribution":{"npx":{"package":"codebuddy-code@1.4.0"}}}
    ]}"#;
    let installed = installed_map(&[(DriverKind::CodeBuddy, "1.4.0")]);
    let catalog = synthesize(
        snapshot(json),
        AcpMarketSourceState::Remote,
        now(),
        None,
        &installed,
    );
    let codebuddy: Vec<_> = catalog
        .entries
        .iter()
        .filter(|entry| entry.id == "codebuddy")
        .collect();
    assert_eq!(codebuddy.len(), 1, "exactly one CodeBuddy core card");
    let entry = codebuddy[0];
    assert_eq!(entry.builtin_driver, Some(DriverKind::CodeBuddy));
    assert!(entry.installed, "reads the CodeBuddy ledger row");
    assert_eq!(entry.local_version.as_deref(), Some("1.4.0"));
    assert_eq!(entry.update, Some(UpdateStatus::UpToDate));
    assert!(entry.managed_install_supported);
}

#[test]
fn builtin_snapshot_carries_brand_metadata_for_every_entry() {
    let catalog = synthesize(
        snapshot(ACP_MARKET_BUILTIN),
        AcpMarketSourceState::Remote,
        now(),
        None,
        &HashMap::new(),
    );
    assert!(catalog.entries.len() >= 40);
    // Only registry cards are backed by the shipped snapshot; core engines are
    // synthesized and may legitimately carry no distribution or icon.
    for entry in catalog
        .entries
        .iter()
        .filter(|entry| entry.catalog_tier == AcpCatalogTier::Registry)
    {
        assert!(!entry.name.trim().is_empty(), "{} has a name", entry.id);
        assert!(
            !entry.description.trim().is_empty(),
            "{} has a description",
            entry.id
        );
        assert!(
            !entry.distributions.is_empty(),
            "{} declares a distribution",
            entry.id
        );
        let icon = entry
            .icon_url
            .as_deref()
            .unwrap_or_else(|| panic!("{} ships an icon", entry.id));
        assert!(
            icon.starts_with(ACP_TRUSTED_ICON_PREFIX),
            "{} icon is on the trusted CDN: {icon}",
            entry.id
        );
    }
}

#[test]
fn default_registry_source_points_at_the_official_cdn() {
    assert_eq!(
        ACP_REGISTRY_SOURCE,
        "https://cdn.agentclientprotocol.com/registry/v1/latest/registry.json"
    );
}

#[test]
fn parses_brand_metadata_and_only_trusts_official_cdn_icons() {
    let json = r#"{"agents":[
      {"id":"branded","name":"Branded","version":"1.0.0","description":"d",
       "repository":"https://github.com/acme/branded","website":"https://branded.dev",
       "authors":["Acme","Jane Doe"],"license":"MIT",
       "license_url":"https://github.com/acme/branded/blob/main/LICENSE",
       "icon":"https://cdn.agentclientprotocol.com/registry/v1/latest/branded.svg",
       "distribution":{"npx":{"package":"branded@1.0.0"}}},
      {"id":"foreign-icon","name":"Foreign","version":"1.0.0","description":"d",
       "icon":"https://evil.example/branded.svg",
       "distribution":{"npx":{"package":"foreign@1.0.0"}}},
      {"id":"plain-http-icon","name":"Plain","version":"1.0.0","description":"d",
       "icon":"http://cdn.agentclientprotocol.com/registry/v1/latest/plain.svg",
       "distribution":{"npx":{"package":"plain@1.0.0"}}},
      {"id":"lookalike-icon","name":"Lookalike","version":"1.0.0","description":"d",
       "icon":"https://cdn.agentclientprotocol.com.evil.example/x.svg",
       "distribution":{"npx":{"package":"look@1.0.0"}}}
    ]}"#;
    let catalog = synthesize(
        snapshot(json),
        AcpMarketSourceState::Remote,
        now(),
        None,
        &HashMap::new(),
    );
    let find = |id: &str| {
        catalog
            .entries
            .iter()
            .find(|entry| entry.id == id)
            .expect("entry")
    };

    let branded = find("branded");
    assert_eq!(
        branded.icon_url.as_deref(),
        Some("https://cdn.agentclientprotocol.com/registry/v1/latest/branded.svg")
    );
    assert_eq!(
        branded.repository_url.as_deref(),
        Some("https://github.com/acme/branded")
    );
    assert_eq!(branded.website_url.as_deref(), Some("https://branded.dev"));
    assert_eq!(
        branded.authors,
        vec!["Acme".to_string(), "Jane Doe".to_string()]
    );
    assert_eq!(branded.license.as_deref(), Some("MIT"));
    assert_eq!(
        branded.license_url.as_deref(),
        Some("https://github.com/acme/branded/blob/main/LICENSE")
    );

    // Only `https://cdn.agentclientprotocol.com/` icons survive; every other
    // host, scheme or lookalike domain degrades to no icon so the UI falls back
    // to its monogram badge instead of loading an untrusted remote image.
    for id in ["foreign-icon", "plain-http-icon", "lookalike-icon"] {
        assert_eq!(find(id).icon_url, None, "{id} must not keep its icon");
    }
}

#[test]
fn opencode_and_opencode_v2_fold_into_one_catalog_entry() {
    let opencode = DriverKind::OpenCode;
    // The registry ships `opencode` and `opencode-v2` as two entries that both
    // run the same binary, so both must resolve to one ledger key *and* one
    // catalog card.
    assert_eq!(runtime_driver_for_agent("opencode"), opencode);
    assert_eq!(runtime_driver_for_agent("opencode-v2"), opencode);
    // An unrelated id keeps its own runtime family (this is not fuzzy matching).
    assert_eq!(
        runtime_driver_for_agent("kiro"),
        DriverKind::Custom("kiro".to_string())
    );

    let json = r#"{"agents":[
      {"id":"opencode","name":"OpenCode","version":"2.4.5","description":"opencode",
       "distribution":{"binary":{"darwin-aarch64":{"archive":"https://x/o.zip","cmd":"./opencode"}}}},
      {"id":"opencode-v2","name":"OpenCode v2","version":"2.4.5",
       "description":"Compatibility entry for existing opencode-v2 installations",
       "distribution":{"binary":{"darwin-aarch64":{"archive":"https://x/o.zip","cmd":"./opencode"}}}}
    ]}"#;
    let installed = installed_map(&[(opencode.clone(), "2.4.5")]);
    let catalog = synthesize(
        snapshot(json),
        AcpMarketSourceState::Remote,
        now(),
        None,
        &installed,
    );
    let entries: Vec<_> = catalog
        .entries
        .iter()
        .filter(|entry| entry.builtin_driver == Some(opencode.clone()))
        .collect();
    assert_eq!(entries.len(), 1, "one OpenCode card for both registry ids");
    let entry = entries[0];
    assert_eq!(entry.id, "opencode");
    assert_eq!(entry.name, "OpenCode");
    assert!(entry.installed, "reads the installed ledger entry");
    assert_eq!(entry.local_version.as_deref(), Some("2.4.5"));
    assert_eq!(entry.update, Some(UpdateStatus::UpToDate));
    assert!(entry.managed_install_supported);
    assert!(!catalog
        .entries
        .iter()
        .any(|entry| entry.id == "opencode-v2"));
}

#[test]
fn canonical_core_id_wins_over_a_wrapper_alias() {
    let json = r#"{"agents":[
      {"id":"codex-acp","name":"Codex ACP Wrapper","version":"0.9.0","description":"wrapper",
       "distribution":{"npx":{"package":"@agentclientprotocol/codex-acp@0.9.0"}}},
      {"id":"codex","name":"Codex","version":"1.0.0","description":"canonical",
       "distribution":{"npx":{"package":"codex@1.0.0"}}}
    ]}"#;
    let catalog = synthesize(
        snapshot(json),
        AcpMarketSourceState::Remote,
        now(),
        None,
        &HashMap::new(),
    );
    let entry = catalog
        .entries
        .iter()
        .find(|entry| entry.id == "codex")
        .expect("codex core card");
    assert_eq!(
        entry.name, "Codex",
        "the canonical id supplies the metadata"
    );
    assert_eq!(entry.version, "1.0.0");
}

#[test]
fn first_class_mapping_is_explicit() {
    assert_eq!(
        first_class_driver_for_registry_id("codex-acp"),
        Some(DriverKind::Codex)
    );
    assert_eq!(
        first_class_driver_for_registry_id("claude-code"),
        Some(DriverKind::Claude)
    );
    assert_eq!(
        first_class_driver_for_registry_id("antigravity"),
        Some(DriverKind::Antigravity)
    );
    assert_eq!(
        first_class_driver_for_registry_id("opencode-v2"),
        Some(DriverKind::OpenCode)
    );
    assert_eq!(
        first_class_driver_for_registry_id("codebuddy-code"),
        Some(DriverKind::CodeBuddy)
    );
    // Not a fuzzy substring match: an unrelated id that merely contains "codex" stays.
    assert_eq!(first_class_driver_for_registry_id("codex-helper"), None);
}

#[test]
fn declares_forms_and_flags_platform_mismatch() {
    let host = platform_key();
    let other = [
        "windows-x86_64",
        "linux-x86_64",
        "darwin-aarch64",
        "darwin-x86_64",
        "linux-aarch64",
        "windows-aarch64",
    ]
    .into_iter()
    .find(|candidate| *candidate != host)
    .expect("a non-host platform exists");
    let json = format!(
        r#"{{"agents":[
          {{"id":"runner","name":"Runner","version":"1.0.0","description":"d",
            "distribution":{{"npx":{{"package":"pkg@1.0.0"}},"uvx":{{"package":"py==1.0.0"}}}}}},
          {{"id":"binmatch","name":"BinMatch","version":"1.0.0","description":"d",
            "distribution":{{"binary":{{"{host}":{{"archive":"https://x/a.tgz","cmd":"./a"}}}}}}}},
          {{"id":"binmiss","name":"BinMiss","version":"1.0.0","description":"d",
            "distribution":{{"binary":{{"{other}":{{"archive":"https://x/b.tgz","cmd":"./b"}}}}}}}}
        ]}}"#
    );
    let catalog = synthesize(
        snapshot(&json),
        AcpMarketSourceState::Remote,
        now(),
        None,
        &HashMap::new(),
    );

    let runner = catalog
        .entries
        .iter()
        .find(|entry| entry.id == "runner")
        .expect("runner");
    let kinds: Vec<RuntimeForm> = runner.distributions.iter().map(|form| form.kind).collect();
    assert_eq!(kinds, vec![RuntimeForm::Npx, RuntimeForm::Uvx]);
    assert_eq!(
        runner.distributions[0].package.as_deref(),
        Some("pkg@1.0.0")
    );

    let matched = catalog
        .entries
        .iter()
        .find(|entry| entry.id == "binmatch")
        .expect("binmatch");
    assert_eq!(matched.distributions.len(), 1);
    assert_eq!(matched.distributions[0].kind, RuntimeForm::BinaryArchive);
    assert!(matched.distributions[0].platform_matched);
    assert_eq!(matched.distributions[0].command.as_deref(), Some("./a"));

    let missed = catalog
        .entries
        .iter()
        .find(|entry| entry.id == "binmiss")
        .expect("binmiss");
    assert!(!missed.distributions[0].platform_matched);
    assert!(missed.distributions[0].archive.is_none());
    assert_eq!(
        missed.distributions[0].available_platforms,
        vec![other.to_string()]
    );
}

#[test]
fn installed_entries_report_four_state_updates() {
    let installed = installed_map(&[
        (DriverKind::Custom("gemini".to_string()), "0.71.0"),
        (DriverKind::Custom("kiro".to_string()), "3.6.2"),
        (DriverKind::OpenCode, "9.0.0"),
    ]);

    let live = synthesize(
        snapshot(&registry_fixture()),
        AcpMarketSourceState::Remote,
        now(),
        None,
        &installed,
    );
    let find = |id: &str| {
        live.entries
            .iter()
            .find(|entry| entry.id == id)
            .expect("entry")
    };
    assert!(matches!(
        find("gemini").update,
        Some(UpdateStatus::UpdateAvailable { .. })
    ));
    assert_eq!(find("kiro").update, Some(UpdateStatus::UpToDate));
    assert!(matches!(
        find("opencode").update,
        Some(UpdateStatus::AheadOfRemote { .. })
    ));
    assert!(find("gemini").installed && find("gemini").managed);
    assert_eq!(find("gemini").local_version.as_deref(), Some("0.71.0"));
    // Not installed → no verdict.
    assert!(find("github-copilot-cli").update.is_none());

    let cached_at = now();
    let offline = synthesize(
        snapshot(&registry_fixture()),
        AcpMarketSourceState::CachedOffline,
        now(),
        Some(cached_at),
        &installed,
    );
    for entry in offline.entries.iter().filter(|entry| entry.installed) {
        assert!(matches!(entry.update, Some(UpdateStatus::Offline { .. })));
    }
}

#[test]
fn curates_a_non_empty_builtin_snapshot() {
    let (snapshot, state, cached_at) = builtin_snapshot();
    assert_eq!(state, AcpMarketSourceState::BuiltinFallback);
    assert!(cached_at.is_none());
    assert!(!snapshot.agents.is_empty());
}

// ---- integration: fetch / 304 / offline fallback --------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn first_fetch_caches_then_revalidates_with_etag() {
    let ts = TestService::new().await;
    let body = registry_fixture();
    let server = MockRegistryServer::start(move |request| {
        if request.path == "/registry.json" && request.if_none_match.as_deref() == Some("\"v1\"") {
            MockRegistryReply::NotModified
        } else {
            MockRegistryReply::document(body.clone(), "\"v1\"")
        }
    })
    .await;
    let url = server.url("registry.json");

    let first = ts
        .service
        .acp_market_catalog(&url)
        .await
        .expect("first fetch");
    assert_eq!(first.source, AcpMarketSourceState::Remote);
    assert!(!first.entries.iter().any(|entry| entry.id == "codex-acp"));
    assert!(first.entries.iter().any(|entry| entry.id == "gemini"));

    let cache_document = ts
        .paths
        .home_dir
        .join("cache")
        .join("plugin-registry")
        .join(plugin_manager::scoped_namespace(ACP_MARKET_NAMESPACE, &url))
        .join("document.bin");
    assert!(
        cache_document.is_file(),
        "snapshot written to its own namespace"
    );

    let second = ts
        .service
        .acp_market_catalog(&url)
        .await
        .expect("revalidated");
    assert_eq!(second.source, AcpMarketSourceState::Revalidated);
    assert_eq!(second.entries, first.entries);
    assert_eq!(server.request_count(), 2);
    assert!(server.requests()[1].is_conditional());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn offline_reuses_valid_disk_cache() {
    let ts = TestService::new().await;
    let body = registry_fixture();
    let server = MockRegistryServer::start(move |_request| {
        MockRegistryReply::document(body.clone(), "\"v1\"")
    })
    .await;
    let url = server.url("registry.json");

    let warm = ts
        .service
        .acp_market_catalog(&url)
        .await
        .expect("warm cache");
    assert_eq!(warm.source, AcpMarketSourceState::Remote);

    // Same source, now unreachable: the scoped disk cache is still valid.
    drop(server);
    let offline = ts
        .service
        .acp_market_catalog(&url)
        .await
        .expect("offline cache");
    assert_eq!(offline.source, AcpMarketSourceState::CachedOffline);
    assert!(offline.cached_at.is_some());
    assert!(!offline.is_empty());
    assert_eq!(offline.entries.len(), warm.entries.len());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn offline_without_cache_falls_back_to_builtin() {
    let ts = TestService::new().await;
    let catalog = ts
        .service
        .acp_market_catalog(&unreachable_registry_url().await)
        .await
        .expect("builtin fallback");
    assert_eq!(catalog.source, AcpMarketSourceState::BuiltinFallback);
    assert!(!catalog.is_empty(), "catalog is never empty");
    assert!(!catalog.entries.iter().any(|entry| entry.id == "codex-acp"));
    assert!(catalog.entries.iter().any(|entry| entry.id == "gemini"));
}

/// Writes a registry document that is deliberately unparsable into a local
/// developer-source directory and returns its path as a source string.
fn corrupt_local_source(base: &std::path::Path) -> String {
    let dir = base.join("corrupt-registry");
    std::fs::create_dir_all(&dir).expect("corrupt dir");
    std::fs::write(dir.join("index.json"), b"{ not valid json").expect("corrupt doc");
    dir.to_string_lossy().into_owned()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn corrupt_snapshot_prefers_valid_disk_cache_over_builtin() {
    let ts = TestService::new().await;
    let body = registry_fixture();
    let calls = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let handler_calls = std::sync::Arc::clone(&calls);
    let server = MockRegistryServer::start(move |_request| {
        // First response is a valid document; every later one is unparsable so
        // the same source degrades to its still-valid scoped disk cache.
        if handler_calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 0 {
            MockRegistryReply::document(body.clone(), "\"v1\"")
        } else {
            MockRegistryReply::document(b"{ not valid json".to_vec(), "\"v2\"")
        }
    })
    .await;
    let url = server.url("registry.json");
    let warm = ts
        .service
        .acp_market_catalog(&url)
        .await
        .expect("warm cache");
    assert_eq!(warm.source, AcpMarketSourceState::Remote);

    // A downloadable but unparsable response must reuse the still-valid disk
    // cache for the *same* source instead of dropping to the curated snapshot.
    let catalog = ts
        .service
        .acp_market_catalog(&url)
        .await
        .expect("offline cache fallback");
    assert_eq!(catalog.source, AcpMarketSourceState::CachedOffline);
    assert!(catalog.cached_at.is_some());
    assert_eq!(catalog.entries.len(), warm.entries.len());
    assert!(!catalog.is_empty());
    let notice = catalog.notice.as_deref().expect("parse-failure notice");
    assert!(notice.contains("unparsable"), "notice: {notice}");
    assert!(notice.contains("disk cache"), "notice: {notice}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn corrupt_snapshot_without_cache_falls_back_to_builtin_with_reason() {
    let ts = TestService::new().await;
    let corrupt = corrupt_local_source(ts.dir.path());
    let catalog = ts
        .service
        .acp_market_catalog(&corrupt)
        .await
        .expect("builtin fallback");
    assert_eq!(catalog.source, AcpMarketSourceState::BuiltinFallback);
    assert!(!catalog.is_empty());
    let notice = catalog.notice.as_deref().expect("builtin fallback notice");
    assert!(notice.contains("unparsable"), "notice: {notice}");
    assert!(notice.contains("builtin"), "notice: {notice}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn catalog_offline_reads_disk_cache_or_returns_not_found() {
    let ts = TestService::new().await;
    let missing = ts
        .service
        .acp_market_catalog_offline(&unreachable_registry_url().await)
        .await;
    assert!(matches!(
        missing,
        Err(crate::ProviderServiceError::NotFound {
            entity: "acp market cache",
            ..
        })
    ));

    let body = registry_fixture();
    let server = MockRegistryServer::start(move |_request| {
        MockRegistryReply::document(body.clone(), "\"v1\"")
    })
    .await;
    let warm = ts
        .service
        .acp_market_catalog(&server.url("registry.json"))
        .await
        .expect("warm cache");
    assert_eq!(warm.source, AcpMarketSourceState::Remote);

    let offline = ts
        .service
        .acp_market_catalog_offline(&server.url("registry.json"))
        .await
        .expect("offline cache hit");
    assert_eq!(offline.source, AcpMarketSourceState::CachedOffline);
    assert!(offline.cached_at.is_some());
    assert_eq!(offline.entries.len(), warm.entries.len());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn catalog_passive_falls_back_to_builtin_before_first_fetch_then_reuses_cache() {
    let ts = TestService::new().await;
    let cold = ts
        .service
        .acp_market_catalog_passive(ACP_REGISTRY_SOURCE)
        .await
        .expect("passive cold start uses builtin");
    assert_eq!(cold.source, AcpMarketSourceState::BuiltinFallback);
    assert!(cold.cached_at.is_none());
    assert!(!cold.is_empty());

    let body = registry_fixture();
    let server = MockRegistryServer::start(move |_request| {
        MockRegistryReply::document(body.clone(), "\"v1\"")
    })
    .await;
    ts.service
        .acp_market_catalog(&server.url("registry.json"))
        .await
        .expect("warm cache");

    let warm = ts
        .service
        .acp_market_catalog_passive(&server.url("registry.json"))
        .await
        .expect("passive warm cache");
    assert_eq!(warm.source, AcpMarketSourceState::CachedOffline);
    assert!(warm.cached_at.is_some());
    assert_eq!(
        warm.entries
            .iter()
            .map(|e| e.id.as_str())
            .collect::<Vec<_>>(),
        vec![
            "codex",
            "claude",
            "antigravity",
            "opencode",
            "codebuddy",
            "gemini",
            "github-copilot-cli",
            "kiro",
        ]
    );
}

#[test]
fn effective_runtime_driver_maps_generic_acp_agent_and_custom_command() {
    let instance_id = agent_contracts::ProviderInstanceId::parse("custom-my-acp").expect("id");
    let mut custom_cmd =
        agent_contracts::ProviderInstanceConfig::new(instance_id, DriverKind::GenericAcp);
    custom_cmd.driver_config = Some(serde_json::json!({ "command": "/bin/my-acp" }));
    assert_eq!(
        effective_runtime_driver(&custom_cmd),
        DriverKind::Custom("custom-my-acp".to_string())
    );

    let market_id = agent_contracts::ProviderInstanceId::parse("kiro-work").expect("id");
    let mut market_agent =
        agent_contracts::ProviderInstanceConfig::new(market_id, DriverKind::GenericAcp);
    market_agent.driver_config = Some(serde_json::json!({ "agent": "kiro" }));
    assert_eq!(
        effective_runtime_driver(&market_agent),
        DriverKind::Custom("kiro".to_string())
    );
}

// ---- registry source resolution + validation ------------------------------

#[test]
fn registry_source_precedence_is_explicit_env_database_default() {
    let resolve = AcpRegistrySource::resolve;
    let explicit = resolve(
        Some("https://explicit.example/registry.json"),
        Some("https://env.example/registry.json"),
        Some("https://db.example/registry.json"),
    );
    assert_eq!(explicit.origin, AcpRegistrySourceOrigin::Explicit);
    assert_eq!(explicit.source, "https://explicit.example/registry.json");

    let env = resolve(
        None,
        Some(" https://env.example/registry.json "),
        Some("https://db.example/registry.json"),
    );
    assert_eq!(env.origin, AcpRegistrySourceOrigin::Environment);
    assert_eq!(env.source, "https://env.example/registry.json");

    let database = resolve(None, Some("   "), Some("https://db.example/registry.json"));
    assert_eq!(database.origin, AcpRegistrySourceOrigin::Database);

    let default = resolve(None, None, Some(""));
    assert_eq!(default.origin, AcpRegistrySourceOrigin::Default);
    assert_eq!(default.source, ACP_REGISTRY_SOURCE);
}

#[tokio::test]
async fn load_from_reads_the_persisted_setting_after_env_is_absent() {
    let ts = TestService::new().await;
    let repository = ts.service.repository();

    let cold = AcpRegistrySource::load_from(repository, None, None)
        .await
        .expect("cold resolve");
    assert_eq!(cold.origin, AcpRegistrySourceOrigin::Default);

    repository
        .put_setting(
            ACP_REGISTRY_SOURCE_SETTING_KEY,
            "https://mirror.example/registry.json",
        )
        .await
        .expect("persist");

    let stored = AcpRegistrySource::load_from(repository, None, None)
        .await
        .expect("resolve stored");
    assert_eq!(stored.origin, AcpRegistrySourceOrigin::Database);
    assert_eq!(stored.source, "https://mirror.example/registry.json");

    let explicit = AcpRegistrySource::load_from(
        repository,
        Some("https://explicit.example/registry.json"),
        None,
    )
    .await
    .expect("resolve explicit");
    assert_eq!(explicit.origin, AcpRegistrySourceOrigin::Explicit);
}

#[test]
fn validate_registry_source_accepts_https_and_existing_absolute_paths() {
    assert_eq!(
        validate_registry_source("  https://mirror.example/acp/registry.json  ").expect("https"),
        "https://mirror.example/acp/registry.json"
    );

    let dir = tempfile::tempdir().expect("temp dir");
    let local = dir.path().to_string_lossy().into_owned();
    assert_eq!(validate_registry_source(&local).expect("local path"), local);

    for (raw, reason) in [
        ("", "empty"),
        ("   ", "blank"),
        ("http://mirror.example/registry.json", "plain http"),
        ("ftp://mirror.example/registry.json", "other scheme"),
        ("https:///registry.json", "no host"),
        ("https://user@mirror.example/registry.json", "userinfo"),
        ("relative/registry.json", "relative path"),
        ("/definitely/not/here/registry.json", "missing path"),
        ("https://mirror.example/reg istry.json", "embedded space"),
    ] {
        assert!(
            validate_registry_source(raw).is_err(),
            "{reason} must be rejected: {raw}"
        );
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn switching_source_never_reuses_another_sources_cache() {
    let ts = TestService::new().await;
    let body_a = r#"{"agents":[{"id":"alpha-agent","name":"Alpha","version":"1.0.0",
      "description":"a","distribution":{"npx":{"package":"alpha@1.0.0"}}}]}"#;
    let body_b = r#"{"agents":[{"id":"beta-agent","name":"Beta","version":"1.0.0",
      "description":"b","distribution":{"npx":{"package":"beta@1.0.0"}}}]}"#;

    let server_a = MockRegistryServer::start(move |_request| {
        MockRegistryReply::document(body_a.to_string(), "\"a\"")
    })
    .await;
    // The second CDN honours *any* matching validator, which is exactly how an
    // unscoped cache would silently keep serving source A's document.
    let body_b_owned = body_b.to_string();
    let server_b = MockRegistryServer::start(move |request| {
        if request.if_none_match.as_deref() == Some("\"a\"") {
            MockRegistryReply::NotModified
        } else {
            MockRegistryReply::document(body_b_owned.clone(), "\"b\"")
        }
    })
    .await;

    let url_a = server_a.url("registry.json");
    let url_b = server_b.url("registry.json");

    let from_a = ts
        .service
        .acp_market_catalog(&url_a)
        .await
        .expect("source a");
    assert_eq!(from_a.source, AcpMarketSourceState::Remote);
    assert!(from_a.entries.iter().any(|entry| entry.id == "alpha-agent"));

    let from_b = ts
        .service
        .acp_market_catalog(&url_b)
        .await
        .expect("source b");
    assert_eq!(
        from_b.source,
        AcpMarketSourceState::Remote,
        "a new source must be fetched, never revalidated against another source's ETag"
    );
    assert!(from_b.entries.iter().any(|entry| entry.id == "beta-agent"));
    assert!(!from_b.entries.iter().any(|entry| entry.id == "alpha-agent"));
    assert!(
        !server_b.requests()[0].is_conditional(),
        "the first request to a new source must not send a foreign validator"
    );

    // Passive/offline reads are source-aware too: switching to a source that has
    // never been fetched must not surface source A's cached catalog.
    let passive = ts
        .service
        .acp_market_catalog_passive(&server_b.url("other.json"))
        .await
        .expect("passive for unseen source");
    assert_eq!(passive.source, AcpMarketSourceState::BuiltinFallback);
    assert!(!passive
        .entries
        .iter()
        .any(|entry| entry.id == "alpha-agent"));

    let offline = ts
        .service
        .acp_market_catalog_offline(&server_b.url("other.json"))
        .await;
    assert!(
        offline.is_err(),
        "offline read for an unfetched source has no cache"
    );
}

/// Real-host verification: hits the official CDN through the production
/// registry client and reports the catalog size, icon coverage and latency.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "network: fetches the live official ACP registry"]
async fn real_cdn_registry_parses_the_full_catalog() {
    let ts = TestService::new().await;
    let started = std::time::Instant::now();
    let catalog = ts
        .service
        .acp_market_catalog(ACP_REGISTRY_SOURCE)
        .await
        .expect("live CDN catalog");
    let elapsed = started.elapsed();
    let registry_entries = catalog
        .entries
        .iter()
        .filter(|entry| entry.catalog_tier == AcpCatalogTier::Registry)
        .count();
    let icons = catalog
        .entries
        .iter()
        .filter(|entry| entry.catalog_tier == AcpCatalogTier::Registry && entry.icon_url.is_some())
        .count();
    println!(
        "acp-market live: source={:?} entries={} icons={} elapsed={:?}",
        catalog.source,
        catalog.entries.len(),
        icons,
        elapsed
    );
    assert_eq!(catalog.source, AcpMarketSourceState::Remote);
    assert!(catalog.entries.len() >= 20, "long tail is present");
    assert_eq!(
        icons, registry_entries,
        "every registry entry keeps its icon"
    );
    assert_eq!(
        catalog
            .entries
            .iter()
            .filter(|entry| entry.id == "opencode")
            .count(),
        1,
        "opencode-v2 folds into the single OpenCode card"
    );
    assert!(!catalog
        .entries
        .iter()
        .any(|entry| entry.id == "codex-acp" || entry.id == "claude-acp"));
    for id in CORE_ENGINE_IDS {
        assert!(
            catalog.entries.iter().any(|entry| entry.id == id),
            "{id} core engine is always present"
        );
    }
}

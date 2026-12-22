use agent_contracts::DriverKind;

use crate::test_support::TestService;

#[tokio::test]
async fn seeds_one_default_instance_per_builtin_driver() {
    let harness = TestService::new().await;

    let created = harness
        .service
        .ensure_builtin_provider_instances()
        .await
        .expect("first boot seeds defaults");
    assert_eq!(created.len(), 3, "first boot seeds three default instances");

    let instances = harness
        .service
        .list_instances()
        .await
        .expect("list instances");
    assert_eq!(instances.len(), 3);

    let drivers: Vec<DriverKind> = instances
        .iter()
        .map(|record| record.driver().clone())
        .collect();
    for driver in [
        DriverKind::Claude,
        DriverKind::Codex,
        DriverKind::Antigravity,
    ] {
        assert!(
            drivers.contains(&driver),
            "missing seeded default for {driver}"
        );
    }

    let claude = instances
        .iter()
        .find(|record| record.driver() == &DriverKind::Claude)
        .expect("Claude default present");
    assert!(claude.config.enabled, "default instance is enabled");
    assert_eq!(
        claude.config.display_name.as_deref(),
        Some("Claude"),
        "default carries a human display name"
    );
}

#[tokio::test]
async fn seeding_is_idempotent_across_repeated_boots() {
    let harness = TestService::new().await;

    harness
        .service
        .ensure_builtin_provider_instances()
        .await
        .expect("seed once");
    let second = harness
        .service
        .ensure_builtin_provider_instances()
        .await
        .expect("seed twice");

    assert!(second.is_empty(), "second boot creates nothing new");
    assert_eq!(
        harness.service.list_instances().await.expect("list").len(),
        3,
        "still exactly three instances after repeated seeding"
    );
}

#[tokio::test]
async fn seeding_skips_a_driver_that_already_has_a_user_instance() {
    let harness = TestService::new().await;

    // The user already configured a custom Claude instance before first boot ran.
    let mut custom = harness.instance_config("my-claude", DriverKind::Claude);
    custom.display_name = Some("Work Claude".to_string());
    harness
        .service
        .create_instance(custom, None)
        .await
        .expect("user instance created");

    harness
        .service
        .ensure_builtin_provider_instances()
        .await
        .expect("seed remaining drivers");

    let instances = harness.service.list_instances().await.expect("list");
    assert_eq!(instances.len(), 3, "one Claude + Codex + Antigravity");

    let claude_instances: Vec<_> = instances
        .into_iter()
        .filter(|record| record.driver() == &DriverKind::Claude)
        .collect();
    assert_eq!(claude_instances.len(), 1, "no duplicate Claude default");
    assert_eq!(
        claude_instances[0].config.display_name.as_deref(),
        Some("Work Claude"),
        "the user's Claude instance is never overwritten"
    );
}

#[tokio::test]
async fn default_instances_reuse_the_native_host_home() {
    let harness = TestService::new().await;
    harness
        .service
        .ensure_builtin_provider_instances()
        .await
        .expect("seed defaults");

    for record in harness.service.list_instances().await.expect("list") {
        assert_eq!(
            record.config.storage_layout,
            agent_contracts::StorageLayout::NativePrimary,
            "default instance for {} must reuse the real host home",
            record.driver()
        );
        assert!(record.config.isolated_dir.is_none());
        assert!(record.config.shared_home_dir.is_none());
    }
}

#[tokio::test]
async fn local_opencode_instance_is_seeded_only_after_the_runtime_is_discovered() {
    let harness = TestService::new().await;

    let before = harness
        .service
        .ensure_local_opencode_instance()
        .await
        .expect("no runtime yet");
    assert!(before.is_empty(), "nothing to seed without a ledger row");

    let driver = DriverKind::OpenCode;
    harness
        .service
        .repository()
        .upsert_runtime(&crate::domain::ProviderRuntimeRecord {
            driver: driver.clone(),
            source: crate::domain::RuntimeSource::SystemPath,
            form: None,
            binary_path: Some("/opt/homebrew/bin/opencode".to_string()),
            managed_dir: None,
            version: None,
            launch_args: crate::runtime::default_launch_args(&driver),
            env: Default::default(),
            updated_at: chrono::Utc::now(),
        })
        .await
        .expect("record runtime");

    let created = harness
        .service
        .ensure_local_opencode_instance()
        .await
        .expect("seed opencode");
    assert_eq!(created.len(), 1, "one OpenCode instance");

    let again = harness
        .service
        .ensure_local_opencode_instance()
        .await
        .expect("idempotent");
    assert!(again.is_empty(), "second call creates nothing");

    let instance = harness
        .service
        .get_instance(&created[0])
        .await
        .expect("instance exists");
    assert_eq!(instance.config.driver, DriverKind::OpenCode);
    assert_eq!(
        instance.config.storage_layout,
        agent_contracts::StorageLayout::NativePrimary
    );
    assert_eq!(
        instance
            .config
            .driver_config
            .as_ref()
            .and_then(|config| config.get("agent"))
            .and_then(|agent| agent.as_str()),
        Some(crate::runtime::OPENCODE_AGENT_ID)
    );
}

#[tokio::test]
async fn local_codebuddy_instance_is_seeded_even_when_imported_overlays_exist() {
    let harness = TestService::new().await;

    let before = harness
        .service
        .ensure_local_codebuddy_instance()
        .await
        .expect("no runtime yet");
    assert!(before.is_empty());

    let mut imported = harness.instance_config("cn-cb-imported", DriverKind::CodeBuddy);
    imported.storage_layout = agent_contracts::StorageLayout::AuthOverlay;
    harness
        .service
        .create_instance(imported, None)
        .await
        .expect("seed imported overlay");

    let driver = DriverKind::CodeBuddy;
    harness
        .service
        .repository()
        .upsert_runtime(&crate::domain::ProviderRuntimeRecord {
            driver: driver.clone(),
            source: crate::domain::RuntimeSource::SystemPath,
            form: None,
            binary_path: Some("/opt/homebrew/bin/codebuddy".to_string()),
            managed_dir: None,
            version: None,
            launch_args: crate::runtime::default_launch_args(&driver),
            env: Default::default(),
            updated_at: chrono::Utc::now(),
        })
        .await
        .expect("record runtime");

    let created = harness
        .service
        .ensure_local_codebuddy_instance()
        .await
        .expect("seed codebuddy");
    assert_eq!(created.len(), 1);
    assert_eq!(created[0].as_str(), "codebuddy");

    let again = harness
        .service
        .ensure_local_codebuddy_instance()
        .await
        .expect("idempotent");
    assert!(again.is_empty());

    let instance = harness
        .service
        .get_instance(&created[0])
        .await
        .expect("instance exists");
    assert_eq!(instance.config.driver, DriverKind::CodeBuddy);
    assert_eq!(
        instance.config.storage_layout,
        agent_contracts::StorageLayout::NativePrimary
    );
}

#[test]
fn local_runtime_drivers_derives_from_the_builtin_list() {
    let drivers = super::local_runtime_drivers();
    for driver in super::BUILTIN_PROVIDER_DRIVERS {
        assert!(
            drivers.contains(&driver),
            "PATH discovery must cover the built-in driver {driver:?}"
        );
    }
    assert!(drivers.contains(&DriverKind::OpenCode));
    assert!(drivers.contains(&DriverKind::CodeBuddy));
    assert_eq!(
        drivers.len(),
        super::BUILTIN_PROVIDER_DRIVERS.len() + 2,
        "only OpenCode and CodeBuddy are added on top of the built-in drivers"
    );
}

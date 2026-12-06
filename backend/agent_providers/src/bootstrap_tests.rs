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

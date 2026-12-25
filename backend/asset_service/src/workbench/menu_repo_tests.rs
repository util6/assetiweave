use super::*;
use uuid::Uuid;

#[tokio::test]
async fn sqlx_navigation_model_round_trips_updates_and_localized_labels() {
    let db_path = std::env::temp_dir().join(format!(
        "assetiweave-navigation-sqlx-{}.sqlite",
        Uuid::new_v4()
    ));
    let database = asset_core::db::Database::open_async(&db_path)
        .await
        .expect("open database");
    let mut model = crate::workbench::default_navigation_model();
    model.active_rail_id = "settings".to_string();
    model.rail_items[0].labels = Some(LocalizedNavigationLabels {
        zh: Some("  资产  ".to_string()),
        en: Some("Assets".to_string()),
    });

    save_navigation_model_sqlx(database.pool(), &model)
        .await
        .expect("save model");
    let mut loaded = load_navigation_model_sqlx(database.pool())
        .await
        .expect("load model");
    loaded.active_sub_nav_id = "updated-sub-nav".to_string();
    save_navigation_model_sqlx(database.pool(), &loaded)
        .await
        .expect("save updated model");
    let loaded = load_navigation_model_sqlx(database.pool())
        .await
        .expect("load updated model");

    assert_eq!(loaded.active_rail_id, "settings");
    assert_eq!(loaded.active_sub_nav_id, "updated-sub-nav");
    assert_eq!(loaded.rail_items.len(), model.rail_items.len());
    assert_eq!(loaded.header_tabs.len(), model.header_tabs.len());
    assert_eq!(loaded.sub_nav_items.len(), model.sub_nav_items.len());
    let labels = loaded.rail_items[0]
        .labels
        .as_ref()
        .expect("localized labels");
    assert_eq!(labels.zh.as_deref(), Some("资产"));
    assert_eq!(labels.en.as_deref(), Some("Assets"));

    drop(database);
    let _ = std::fs::remove_file(&db_path);
    let _ = std::fs::remove_file(db_path.with_extension("sqlite-wal"));
    let _ = std::fs::remove_file(db_path.with_extension("sqlite-shm"));
}

#[tokio::test]
async fn existing_navigation_gains_memory_without_overwriting_custom_labels() {
    let db_path = std::env::temp_dir().join(format!(
        "assetiweave-navigation-memory-upgrade-{}.sqlite",
        Uuid::new_v4()
    ));
    let database = asset_core::db::Database::open_async(&db_path)
        .await
        .expect("open database");
    let defaults = crate::workbench::default_navigation_model();
    let mut legacy = defaults.clone();
    legacy.header_tabs.retain(|tab| tab.id != "memory");
    legacy.sub_nav_items.remove("memory");
    legacy.header_tabs[0].label = "My Skills".to_string();
    legacy.header_tabs[0].labels = Some(LocalizedNavigationLabels {
        zh: Some("我的技能".to_string()),
        en: Some("My Skills".to_string()),
    });

    save_navigation_model_sqlx(database.pool(), &legacy)
        .await
        .expect("save legacy navigation");
    ensure_navigation_model_items_sqlx(database.pool(), &defaults)
        .await
        .expect("ensure navigation model items");
    let loaded = load_navigation_model_sqlx(database.pool())
        .await
        .expect("load upgraded navigation");

    let skills = loaded
        .header_tabs
        .iter()
        .find(|tab| tab.id == "skills")
        .expect("skills header tab");
    assert_eq!(skills.label, "My Skills");
    assert_eq!(
        skills
            .labels
            .as_ref()
            .and_then(|labels| labels.zh.as_deref()),
        Some("我的技能")
    );
    assert!(loaded.header_tabs.iter().any(|tab| tab.id == "memory"));
    assert_eq!(loaded.sub_nav_items["memory"].len(), 2);

    drop(database);
    let _ = std::fs::remove_file(&db_path);
    let _ = std::fs::remove_file(db_path.with_extension("sqlite-wal"));
    let _ = std::fs::remove_file(db_path.with_extension("sqlite-shm"));
}

#[tokio::test]
async fn existing_navigation_gains_skill_invocations_sub_nav() {
    let db_path = std::env::temp_dir().join(format!(
        "assetiweave-navigation-skill-invocations-{}.sqlite",
        Uuid::new_v4()
    ));
    let database = asset_core::db::Database::open_async(&db_path)
        .await
        .expect("open database");
    let defaults = crate::workbench::default_navigation_model();
    let mut legacy = defaults.clone();
    legacy
        .sub_nav_items
        .get_mut("conversations")
        .expect("conversations sub nav")
        .retain(|item| item.id != "skill-invocations");

    save_navigation_model_sqlx(database.pool(), &legacy)
        .await
        .expect("save legacy navigation");
    ensure_navigation_model_items_sqlx(database.pool(), &defaults)
        .await
        .expect("ensure navigation model items");
    let loaded = load_navigation_model_sqlx(database.pool())
        .await
        .expect("load upgraded navigation");

    assert!(loaded.sub_nav_items["conversations"]
        .iter()
        .any(|item| item.id == "skill-invocations"
            && item.route_key == "conversations.skill-invocations"));

    drop(database);
    let _ = std::fs::remove_file(&db_path);
    let _ = std::fs::remove_file(db_path.with_extension("sqlite-wal"));
    let _ = std::fs::remove_file(db_path.with_extension("sqlite-shm"));
}

#[tokio::test]
async fn existing_memory_navigation_is_replaced_by_the_two_public_workspaces() {
    let db_path = std::env::temp_dir().join(format!(
        "assetiweave-navigation-memory-cutover-{}.sqlite",
        Uuid::new_v4()
    ));
    let database = asset_core::db::Database::open_async(&db_path)
        .await
        .expect("open database");
    let defaults = crate::workbench::default_navigation_model();
    let mut legacy = defaults.clone();
    legacy.active_header_tab_id = "memory".to_string();
    legacy.active_sub_nav_id = "overview".to_string();
    let memory_items = legacy
        .sub_nav_items
        .get_mut("memory")
        .expect("default memory navigation");
    let mut overview = memory_items[0].clone();
    overview.id = "overview".to_string();
    overview.label = "Overview".to_string();
    overview.route_key = "memory.overview".to_string();
    let mut dreams = memory_items[0].clone();
    dreams.id = "dreams".to_string();
    dreams.label = "Dreams".to_string();
    dreams.route_key = "memory.dreams".to_string();
    let mut library = memory_items[0].clone();
    library.id = "library".to_string();
    library.label = "Library".to_string();
    library.route_key = "memory.library".to_string();
    *memory_items = vec![overview, dreams, memory_items[1].clone(), library];

    save_navigation_model_sqlx(database.pool(), &legacy)
        .await
        .expect("save legacy navigation");
    ensure_navigation_model_items_sqlx(database.pool(), &defaults)
        .await
        .expect("ensure defaults");
    let loaded = load_navigation_model_sqlx(database.pool())
        .await
        .expect("load cutover navigation");

    assert_eq!(
        loaded.sub_nav_items["memory"]
            .iter()
            .map(|item| (item.id.as_str(), item.route_key.as_str()))
            .collect::<Vec<_>>(),
        vec![("recent", "memory.recent"), ("recall", "memory.recall")]
    );
    assert_eq!(loaded.active_sub_nav_id, "recent");

    drop(database);
    let _ = std::fs::remove_file(&db_path);
    let _ = std::fs::remove_file(db_path.with_extension("sqlite-wal"));
    let _ = std::fs::remove_file(db_path.with_extension("sqlite-shm"));
}

#[test]
fn memory_is_an_independent_default_navigation_module() {
    let navigation = crate::workbench::default_navigation_model();
    let memory = navigation
        .header_tabs
        .iter()
        .find(|tab| tab.id == "memory")
        .expect("memory header tab");

    assert_eq!(memory.asset_kind, None);
    assert_eq!(
        navigation.sub_nav_items["memory"]
            .iter()
            .map(|item| item.route_key.as_str())
            .collect::<Vec<_>>(),
        vec!["memory.recent", "memory.recall"]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn navigation_model_updates_through_sqlx_path() {
    use crate::AppService;
    use std::fs;
    let root = std::env::temp_dir().join(format!("assetiweave-sqlx-navigation-{}", Uuid::new_v4()));
    fs::create_dir_all(&root).expect("create test root");
    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open application service");
    let mut model = service
        .navigation_model()
        .await
        .expect("load navigation model");
    model.active_sub_nav_id = "sqlx-updated-sub-nav".to_string();
    model.rail_items[0].label = "SQLx Rail".to_string();

    let updated = service
        .update_navigation_model(model)
        .await
        .expect("update navigation model");

    assert_eq!(updated.active_sub_nav_id, "sqlx-updated-sub-nav");
    assert_eq!(updated.rail_items[0].label, "SQLx Rail");
    drop(service);
    fs::remove_dir_all(root).ok();
}

#[tokio::test]
async fn legacy_runtime_accounts_agent_tabs_migrate_to_m2n_idempotently() {
    let cases = [
        ("runtime", "installed", "ai-providers", "acp"),
        ("runtime", "market", "ai-providers", "acp"),
        ("runtime", "bindings", "ai-capabilities", "bindings"),
        ("accounts", "agent", "ai-providers", "accounts"),
        ("accounts", "web", "conversations", "web-records"),
        ("agent", "workspace", "ai-capabilities", "chat"),
        ("team", "overview", "ai-capabilities", "team"),
    ];

    for (old_tab, old_sub, expected_tab, expected_sub) in cases {
        let db_path = std::env::temp_dir().join(format!(
            "assetiweave-navigation-m2n-{old_tab}-{old_sub}-{}.sqlite",
            Uuid::new_v4()
        ));
        let database = asset_core::db::Database::open_async(&db_path)
            .await
            .expect("open database");
        let defaults = crate::workbench::default_navigation_model();
        let mut legacy = defaults.clone();
        legacy
            .header_tabs
            .retain(|tab| tab.id != "ai-providers" && tab.id != "ai-capabilities");
        legacy.sub_nav_items.remove("ai-providers");
        legacy.sub_nav_items.remove("ai-capabilities");
        legacy.header_tabs[0].label = "我的技能".to_string();
        legacy.header_tabs.push(HeaderTabItem {
            id: "accounts".to_string(),
            label: "账号".to_string(),
            labels: None,
            asset_kind: None,
            enabled: true,
        });
        legacy.header_tabs.push(HeaderTabItem {
            id: "agent".to_string(),
            label: "智能体工作台".to_string(),
            labels: None,
            asset_kind: None,
            enabled: true,
        });
        legacy.header_tabs.push(HeaderTabItem {
            id: "runtime".to_string(),
            label: "运行时管理".to_string(),
            labels: None,
            asset_kind: None,
            enabled: true,
        });
        legacy.header_tabs.push(HeaderTabItem {
            id: "team".to_string(),
            label: "Team".to_string(),
            labels: None,
            asset_kind: None,
            enabled: false,
        });
        legacy.sub_nav_items.insert(
            "accounts".to_string(),
            vec![
                SubNavItem {
                    id: "agent".to_string(),
                    label: "Agent".to_string(),
                    labels: None,
                    route_key: "accounts.agent".to_string(),
                    enabled: true,
                },
                SubNavItem {
                    id: "web".to_string(),
                    label: "Web".to_string(),
                    labels: None,
                    route_key: "accounts.web".to_string(),
                    enabled: true,
                },
            ],
        );
        legacy.sub_nav_items.insert(
            "agent".to_string(),
            vec![SubNavItem {
                id: "workspace".to_string(),
                label: "Workspace".to_string(),
                labels: None,
                route_key: "agent.workspace".to_string(),
                enabled: true,
            }],
        );
        legacy.sub_nav_items.insert(
            "runtime".to_string(),
            vec![
                SubNavItem {
                    id: "installed".to_string(),
                    label: "Installed".to_string(),
                    labels: None,
                    route_key: "runtime.installed".to_string(),
                    enabled: true,
                },
                SubNavItem {
                    id: "market".to_string(),
                    label: "Market".to_string(),
                    labels: None,
                    route_key: "runtime.market".to_string(),
                    enabled: true,
                },
                SubNavItem {
                    id: "bindings".to_string(),
                    label: "Bindings".to_string(),
                    labels: None,
                    route_key: "runtime.bindings".to_string(),
                    enabled: true,
                },
            ],
        );
        legacy.sub_nav_items.insert(
            "team".to_string(),
            vec![SubNavItem {
                id: "overview".to_string(),
                label: "团队与花名册".to_string(),
                labels: None,
                route_key: "team.overview".to_string(),
                enabled: true,
            }],
        );
        legacy.active_header_tab_id = old_tab.to_string();
        legacy.active_sub_nav_id = old_sub.to_string();

        save_navigation_model_sqlx(database.pool(), &legacy)
            .await
            .expect("save legacy");
        ensure_navigation_model_items_sqlx(database.pool(), &defaults)
            .await
            .expect("migrate once");
        let after_first = load_navigation_model_sqlx(database.pool())
            .await
            .expect("load after first");

        assert_eq!(after_first.active_header_tab_id, expected_tab);
        assert_eq!(after_first.active_sub_nav_id, expected_sub);
        assert_eq!(after_first.header_tabs[0].label, "我的技能");
        for retired in ["accounts", "agent", "runtime", "team"] {
            assert!(!after_first.header_tabs.iter().any(|tab| tab.id == retired));
            assert!(!after_first.sub_nav_items.contains_key(retired));
        }
        assert_eq!(
            after_first.sub_nav_items["ai-providers"]
                .iter()
                .map(|item| item.route_key.as_str())
                .collect::<Vec<_>>(),
            vec![
                "ai-providers.acp",
                "ai-providers.api",
                "ai-providers.accounts"
            ]
        );
        assert_eq!(
            after_first.sub_nav_items["ai-capabilities"]
                .iter()
                .map(|item| item.route_key.as_str())
                .collect::<Vec<_>>(),
            vec![
                "ai-capabilities.bindings",
                "ai-capabilities.chat",
                "ai-capabilities.team"
            ]
        );

        // Verify idempotency on second run.
        ensure_navigation_model_items_sqlx(database.pool(), &defaults)
            .await
            .expect("migrate twice");
        let after_second = load_navigation_model_sqlx(database.pool())
            .await
            .expect("load after second");
        assert_eq!(after_first, after_second);

        drop(database);
        let _ = std::fs::remove_file(&db_path);
        let _ = std::fs::remove_file(db_path.with_extension("sqlite-wal"));
        let _ = std::fs::remove_file(db_path.with_extension("sqlite-shm"));
    }
}

#[tokio::test]
async fn retired_rules_profiles_and_prompt_stubs_are_removed_idempotently() {
    let cases = [
        ("rules", "overview", "skills", "overview"),
        ("rules", "policies", "skills", "overview"),
        ("profiles", "plans", "skills", "overview"),
        ("prompts", "templates", "prompts", "overview"),
        ("prompts", "targets", "prompts", "overview"),
    ];

    for (old_tab, old_sub, expected_tab, expected_sub) in cases {
        let db_path = std::env::temp_dir().join(format!(
            "assetiweave-navigation-retire-{old_tab}-{old_sub}-{}.sqlite",
            Uuid::new_v4()
        ));
        let database = asset_core::db::Database::open_async(&db_path)
            .await
            .expect("open database");
        let defaults = crate::workbench::default_navigation_model();
        let mut legacy = defaults.clone();
        legacy.header_tabs.push(HeaderTabItem {
            id: "rules".to_string(),
            label: "Rules".to_string(),
            labels: None,
            asset_kind: Some("rule".to_string()),
            enabled: true,
        });
        legacy.header_tabs.push(HeaderTabItem {
            id: "profiles".to_string(),
            label: "Profiles".to_string(),
            labels: None,
            asset_kind: Some("profile".to_string()),
            enabled: true,
        });
        legacy.sub_nav_items.insert(
            "rules".to_string(),
            vec![
                SubNavItem {
                    id: "overview".to_string(),
                    label: "Rule Overview".to_string(),
                    labels: None,
                    route_key: "rules.overview".to_string(),
                    enabled: true,
                },
                SubNavItem {
                    id: "policies".to_string(),
                    label: "Policies".to_string(),
                    labels: None,
                    route_key: "rules.policies".to_string(),
                    enabled: true,
                },
            ],
        );
        legacy.sub_nav_items.insert(
            "profiles".to_string(),
            vec![SubNavItem {
                id: "plans".to_string(),
                label: "Deployment Plans".to_string(),
                labels: None,
                route_key: "profiles.plans".to_string(),
                enabled: true,
            }],
        );
        legacy
            .sub_nav_items
            .entry("prompts".to_string())
            .or_default()
            .extend([
                SubNavItem {
                    id: "templates".to_string(),
                    label: "Templates".to_string(),
                    labels: None,
                    route_key: "prompts.templates".to_string(),
                    enabled: true,
                },
                SubNavItem {
                    id: "targets".to_string(),
                    label: "Target Apps".to_string(),
                    labels: None,
                    route_key: "prompts.targets".to_string(),
                    enabled: true,
                },
            ]);
        legacy.active_header_tab_id = old_tab.to_string();
        legacy.active_sub_nav_id = old_sub.to_string();

        save_navigation_model_sqlx(database.pool(), &legacy)
            .await
            .expect("save legacy");
        ensure_navigation_model_items_sqlx(database.pool(), &defaults)
            .await
            .expect("migrate once");
        let after_first = load_navigation_model_sqlx(database.pool())
            .await
            .expect("load after first");

        assert_eq!(after_first.active_header_tab_id, expected_tab);
        assert_eq!(after_first.active_sub_nav_id, expected_sub);
        assert!(!after_first.header_tabs.iter().any(|tab| tab.id == "rules"));
        assert!(
            !after_first
                .header_tabs
                .iter()
                .any(|tab| tab.id == "profiles")
        );
        assert!(!after_first.sub_nav_items.contains_key("rules"));
        assert!(!after_first.sub_nav_items.contains_key("profiles"));
        assert!(after_first.header_tabs.iter().any(|tab| tab.id == "mcp"));
        assert_eq!(after_first.sub_nav_items["mcp"].len(), 3);
        assert_eq!(
            after_first.sub_nav_items["prompts"]
                .iter()
                .map(|item| item.route_key.as_str())
                .collect::<Vec<_>>(),
            vec!["prompts.overview"]
        );

        ensure_navigation_model_items_sqlx(database.pool(), &defaults)
            .await
            .expect("migrate twice");
        let after_second = load_navigation_model_sqlx(database.pool())
            .await
            .expect("load after second");
        assert_eq!(after_first, after_second);

        drop(database);
        let _ = std::fs::remove_file(&db_path);
        let _ = std::fs::remove_file(db_path.with_extension("sqlite-wal"));
        let _ = std::fs::remove_file(db_path.with_extension("sqlite-shm"));
    }
}

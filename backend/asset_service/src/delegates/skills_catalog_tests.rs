use crate::AppService;

#[tokio::test(flavor = "multi_thread")]
async fn legacy_shortcut_migration_runs_once_and_preserves_custom_svg_and_color() {
    use crate::brand_icons::{
        migrate_legacy_shortcut_icons_once, BrandIconSource, LegacyShortcutIconRow,
    };
    use asset_core::contracts::{AppShortcutIconPath, AppShortcutIconSvg};
    use std::fs;

    let root = std::env::temp_dir().join(format!(
        "assetiweave-service-brand-icons-legacy-migration-{}",
        uuid::Uuid::new_v4()
    ));
    std::fs::create_dir_all(&root).expect("create temp dir");
    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open service");
    let pool = service.db.pool();

    // Simulate a database that has not migrated yet and has customized shortcut appearance.
    sqlx::query("DELETE FROM brand_icon_migrations WHERE id = 'default'")
        .execute(pool)
        .await
        .expect("clear migration marker");

    let mut shortcuts = service
        .list_app_shortcut_settings()
        .await
        .expect("load shortcuts");
    let codex_shortcut = shortcuts
        .iter_mut()
        .find(|item| item.profile_id == "codex")
        .expect("codex shortcut");
    codex_shortcut.accent_color = "#123456".to_string();
    codex_shortcut.icon_svg = Some(AppShortcutIconSvg {
        paths: vec![AppShortcutIconPath {
            d: "M2 2h20v20H2z".to_string(),
            fill_rule: None,
            clip_rule: None,
        }],
        view_box: Some("0 0 24 24".to_string()),
    });
    crate::skills::save_app_shortcuts_sqlx(pool, &shortcuts)
        .await
        .expect("save custom shortcut");

    let legacy_rows = shortcuts
        .iter()
        .map(|shortcut| LegacyShortcutIconRow {
            profile_id: shortcut.profile_id.clone(),
            display_icon: shortcut.display_icon.clone(),
            accent_color: shortcut.accent_color.clone(),
            icon_svg: shortcut.icon_svg.clone(),
        })
        .collect::<Vec<_>>();
    migrate_legacy_shortcut_icons_once(pool, &legacy_rows)
        .await
        .expect("run legacy migration");

    let view = service
        .list_brand_icons()
        .await
        .expect("list after migration");
    let codex = view
        .icons
        .iter()
        .find(|entry| entry.brand_key == "codex")
        .expect("codex");
    assert_eq!(codex.source, BrandIconSource::User);
    assert!(codex.customized);
    assert_eq!(codex.accent_color.as_deref(), Some("#123456"));
    assert!(codex.svg_content.contains("M2 2h20v20H2z"));

    // Resetting the override must NOT be resurrected on subsequent startup migration calls.
    service
        .reset_brand_icon_override("codex")
        .await
        .expect("reset codex");
    migrate_legacy_shortcut_icons_once(pool, &legacy_rows)
        .await
        .expect("re-run startup migration");
    let after_rebootstrap = service.list_brand_icons().await.expect("list after reboot");
    let codex_after = after_rebootstrap
        .icons
        .iter()
        .find(|entry| entry.brand_key == "codex")
        .expect("codex");
    assert_eq!(codex_after.source, BrandIconSource::Builtin);
    assert!(!codex_after.customized);

    drop(service);
    fs::remove_dir_all(root).ok();
}

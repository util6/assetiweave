use crate::AppService;
use asset_core::tasks::{stages, TaskAdmission, TaskKind, TaskOutput, TaskSpec, TaskState};

#[tokio::test]
async fn test_execute_task_direct_admission_fast_path() {
    let db_path = std::env::temp_dir().join(format!(
        "assetiweave-service-direct-test-{}.sqlite",
        uuid::Uuid::new_v4()
    ));
    let service = AppService::open_with_db_path(db_path.clone())
        .await
        .expect("open service");

    let spec = TaskSpec::new(TaskKind::Other, None).with_admission(TaskAdmission::Direct);

    let handle = service
        .execute_task(spec, |cx| async move {
            // 验证业务代码内的埋点在 Direct 模式下天然穿透 (No-Op)
            let stage = cx.enter_stage(stages::DISCOVER);
            stage.progress(1, Some(10), Some("测试进度".to_string()));
            cx.check_cancellation()
                .map_err(asset_core::contracts::InfraError::external)?;
            Ok(TaskOutput::new(42usize))
        })
        .await
        .expect("execute direct task");

    // Fast-path 验证：已完成，携带业务数据
    assert!(handle.is_completed());
    assert_eq!(*handle.completed_data().expect("completed data"), 42usize);

    let snapshot = handle
        .wait_until_finished(service.runtime.task_runtime())
        .await
        .expect("finished snapshot");
    assert_eq!(snapshot.state, TaskState::Succeeded);

    drop(service);
    let _ = std::fs::remove_file(db_path);
}

#[tokio::test]
async fn test_execute_task_shadow_admission_is_not_user_visible() {
    let db_path = std::env::temp_dir().join(format!(
        "assetiweave-service-shadow-test-{}.sqlite",
        uuid::Uuid::new_v4()
    ));
    let service = AppService::open_with_db_path(db_path.clone())
        .await
        .expect("open service");

    let spec =
        TaskSpec::new(TaskKind::ModelPricingSync, None).with_admission(TaskAdmission::Shadow);

    let handle = service
        .execute_task(spec, |_cx| async move {
            Ok(TaskOutput::new("shadow_result".to_string()))
        })
        .await
        .expect("execute shadow task");

    let snapshot = handle
        .wait_until_finished(service.runtime.task_runtime())
        .await
        .expect("finished snapshot");

    assert_eq!(snapshot.state, TaskState::Succeeded);
    // 验证 Shadow 模式下 user_visible 被强制设置为 false
    assert!(!snapshot.user_visible);

    drop(service);
    let _ = std::fs::remove_file(db_path);
}

#[tokio::test]
async fn test_execute_task_managed_admission() {
    let db_path = std::env::temp_dir().join(format!(
        "assetiweave-service-managed-test-{}.sqlite",
        uuid::Uuid::new_v4()
    ));
    let service = AppService::open_with_db_path(db_path.clone())
        .await
        .expect("open service");

    let spec = TaskSpec::new(TaskKind::Scan, None).with_admission(TaskAdmission::Managed);

    let handle = service
        .execute_task(spec, |_cx| async move {
            Ok(TaskOutput::new("managed_result".to_string()))
        })
        .await
        .expect("execute managed task");

    let snapshot = handle
        .wait_until_finished(service.runtime.task_runtime())
        .await
        .expect("finished snapshot");

    assert_eq!(snapshot.state, TaskState::Succeeded);
    assert!(snapshot.user_visible);

    drop(service);
    let _ = std::fs::remove_file(db_path);
}

#[cfg(feature = "desktop-slices")]
#[tokio::test(flavor = "multi_thread")]
async fn brand_icon_service_is_wired_through_app_service() {
    let root = std::env::temp_dir().join(format!(
        "assetiweave-service-brand-icons-{}",
        uuid::Uuid::new_v4()
    ));
    std::fs::create_dir_all(&root).expect("create temp dir");
    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open service");
    let view = service
        .brand_icons()
        .list_brand_icons()
        .await
        .expect("list brand icons");
    assert!(view.icons.iter().any(|entry| entry.brand_key == "opencode"));
    drop(service);
    let _ = std::fs::remove_dir_all(root);
}

#[cfg(feature = "desktop-slices")]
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

    sqlx::query("DELETE FROM brand_icon_migrations WHERE id = 'default'")
        .execute(pool)
        .await
        .expect("clear migration marker");

    let mut shortcuts = service
        .skills()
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
        .brand_icons()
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

    service
        .brand_icons()
        .reset_brand_icon_override("codex")
        .await
        .expect("reset codex");
    migrate_legacy_shortcut_icons_once(pool, &legacy_rows)
        .await
        .expect("re-run startup migration");
    let after_rebootstrap = service
        .brand_icons()
        .list_brand_icons()
        .await
        .expect("list after reboot");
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

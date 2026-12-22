use super::*;
use crate::test_support::AppService;
use asset_core::domain::{AppShortcutIconPath, StateDomain};
use crate::domain::BrandIconSource;
use asset_core::store;
use std::fs;
use uuid::Uuid;

async fn open_service(label: &str) -> (AppService, std::path::PathBuf) {
    let root = std::env::temp_dir().join(format!(
        "assetiweave-brand-icons-{label}-{}",
        Uuid::new_v4()
    ));
    fs::create_dir_all(&root).expect("create temp dir");
    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open service");
    (service, root)
}

#[tokio::test(flavor = "multi_thread")]
async fn startup_seeds_builtin_brands_with_required_aliases_and_independent_workbuddy() {
    let (service, root) = open_service("builtin-seed").await;
    let view = service.list_brand_icons().await.expect("list brand icons");

    let opencode = view
        .icons
        .iter()
        .find(|entry| entry.brand_key == "opencode")
        .expect("opencode entry");
    assert_eq!(opencode.source, BrandIconSource::Builtin);
    assert!(opencode.aliases.iter().any(|a| a == "opencode-v2"));

    let codebuddy = view
        .icons
        .iter()
        .find(|entry| entry.brand_key == "codebuddy")
        .expect("codebuddy entry");
    assert!(codebuddy.aliases.iter().any(|a| a == "codebuddy-code"));
    assert!(!codebuddy.aliases.iter().any(|a| a == "workbuddy"));

    let qwen = view
        .icons
        .iter()
        .find(|entry| entry.brand_key == "qwen")
        .expect("qwen entry");
    assert!(qwen.aliases.iter().any(|a| a == "qwen-code"));

    let workbuddy = view
        .icons
        .iter()
        .find(|entry| entry.brand_key == "workbuddy")
        .expect("workbuddy must stay independent");
    assert_eq!(workbuddy.source, BrandIconSource::Builtin);

    drop(service);
    fs::remove_dir_all(root).ok();
}

#[tokio::test(flavor = "multi_thread")]
async fn set_and_reset_override_enforce_sanitization_priority_and_settings_revisions() {
    let (service, root) = open_service("override-lifecycle").await;
    let baseline = service.state_revisions().await.expect("baseline revisions");

    // Reject dangerous SVG without mutating DB or bumping Settings.
    let err = service
        .set_brand_icon_override(SetBrandIconOverrideParams {
            brand_key: "claude".to_string(),
            svg_content: Some("<svg viewBox=\"0 0 24 24\"><script>alert(1)</script></svg>".into()),
            display_icon: None,
            accent_color: None,
        })
        .await
        .expect_err("script SVG must be rejected");
    assert!(matches!(err, AppError::Validation(_)));
    let after_err = service.state_revisions().await.expect("after err");
    assert_eq!(
        after_err.revision(StateDomain::Settings),
        baseline.revision(StateDomain::Settings)
    );

    // Valid multi-primitive + stroke SVG with float viewBox succeeds and bumps Settings once.
    let complex_svg = "<svg viewBox=\"0 0 24.5 24.5\"><rect x=\"2\" y=\"2\" width=\"20\" height=\"20\" stroke=\"#ff0000\" fill=\"none\"/><circle cx=\"12\" cy=\"12\" r=\"4\" fill=\"#00ff00\"/></svg>";
    let updated = service
        .set_brand_icon_override(SetBrandIconOverrideParams {
            brand_key: "Claude".to_string(),
            svg_content: Some(complex_svg.to_string()),
            display_icon: None,
            accent_color: Some("#112233".to_string()),
        })
        .await
        .expect("set valid override");
    let claude = updated
        .icons
        .iter()
        .find(|entry| entry.brand_key == "claude")
        .expect("claude");
    assert_eq!(claude.source, BrandIconSource::User);
    assert!(claude.customized);
    assert_eq!(claude.accent_color.as_deref(), Some("#112233"));
    assert!(claude.svg_content.contains("currentColor"));
    assert!(!claude.svg_content.contains("#ff0000"));
    assert!(!claude.svg_content.contains("#00ff00"));

    let rev1 = service.state_revisions().await.expect("rev1");
    assert_eq!(
        rev1.revision(StateDomain::Settings),
        baseline.revision(StateDomain::Settings) + 1
    );

    // Partial update (omitting svgContent) preserves existing custom SVG.
    let partial = service
        .set_brand_icon_override(SetBrandIconOverrideParams {
            brand_key: "claude".to_string(),
            svg_content: None,
            display_icon: Some("CL".to_string()),
            accent_color: None,
        })
        .await
        .expect("partial update");
    let claude_after_partial = partial
        .icons
        .iter()
        .find(|entry| entry.brand_key == "claude")
        .expect("claude");
    assert_eq!(claude_after_partial.legacy_icon, "CL");
    assert_eq!(claude_after_partial.svg_content, claude.svg_content);
    assert_eq!(
        claude_after_partial.accent_color.as_deref(),
        Some("#112233")
    );

    let rev2 = service.state_revisions().await.expect("rev2");
    assert_eq!(
        rev2.revision(StateDomain::Settings),
        rev1.revision(StateDomain::Settings) + 1
    );

    // Reset falls back to builtin and bumps Settings once; repeating reset is a no-op.
    let reset_view = service
        .reset_brand_icon_override("claude")
        .await
        .expect("reset override");
    let claude_reset = reset_view
        .icons
        .iter()
        .find(|entry| entry.brand_key == "claude")
        .expect("claude reset");
    assert_eq!(claude_reset.source, BrandIconSource::Builtin);
    assert!(!claude_reset.customized);
    let rev3 = service.state_revisions().await.expect("rev3");
    assert_eq!(
        rev3.revision(StateDomain::Settings),
        rev2.revision(StateDomain::Settings) + 1
    );

    service
        .reset_brand_icon_override("claude")
        .await
        .expect("idempotent second reset");
    let rev4 = service.state_revisions().await.expect("rev4");
    assert_eq!(
        rev4.revision(StateDomain::Settings),
        rev3.revision(StateDomain::Settings)
    );

    drop(service);
    fs::remove_dir_all(root).ok();
}

#[tokio::test(flavor = "multi_thread")]
async fn legacy_shortcut_migration_runs_once_and_preserves_custom_svg_and_color() {
    let (service, root) = open_service("legacy-migration").await;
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
    store::save_app_shortcuts_sqlx(pool, &shortcuts)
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
